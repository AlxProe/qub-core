//! Opt-in offline MAINNET evidence. No wallet loader, network, miner or service.
//! Full consensus validation always precedes use of trusted-prefix/private APIs.
use crate::*;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

struct Options {
    chain: PathBuf,
    work: PathBuf,
    label: String,
    exercise: bool,
    tail: usize,
    rounds: usize,
    min_seconds: u64,
}

fn options(args: Vec<String>) -> Result<Options> {
    let mut values = HashMap::new();
    if args.len() % 2 != 0 {
        bail!("flags require values");
    }
    for pair in args.chunks_exact(2) {
        if !matches!(
            pair[0].as_str(),
            "--chain"
                | "--work-dir"
                | "--label"
                | "--mode"
                | "--tail"
                | "--rounds"
                | "--min-seconds"
        ) || values.insert(pair[0].clone(), pair[1].clone()).is_some()
        {
            bail!("unknown or repeated flag");
        }
    }
    let chain = PathBuf::from(values.remove("--chain").context("--chain required")?);
    let work = PathBuf::from(values.remove("--work-dir").context("--work-dir required")?);
    let label = values
        .remove("--label")
        .unwrap_or_else(|| "candidate".into());
    if label.is_empty()
        || label.len() > 64
        || !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        bail!("invalid label");
    }
    let mode = values.remove("--mode").unwrap_or_else(|| "exercise".into());
    if !matches!(mode.as_str(), "replay" | "exercise") {
        bail!("invalid mode");
    }
    let tail = values
        .remove("--tail")
        .unwrap_or_else(|| "64".into())
        .parse::<usize>()?;
    let rounds = values
        .remove("--rounds")
        .unwrap_or_else(|| "64".into())
        .parse::<usize>()?;
    let min_seconds = values
        .remove("--min-seconds")
        .unwrap_or_else(|| "0".into())
        .parse::<u64>()?;
    if !(1..=4096).contains(&tail) || !(1..=100000).contains(&rounds) || min_seconds > 86400 {
        bail!("profile budget invalid");
    }
    let meta = fs::symlink_metadata(&chain)?;
    if !meta.is_file()
        || meta.file_type().is_symlink()
        || meta.len() == 0
        || meta.len() > 16 * 1024 * 1024 * 1024
    {
        bail!("invalid explicit chain export");
    }
    if work.exists() || fs::symlink_metadata(&work).is_ok() {
        bail!("work directory must not exist");
    }
    Ok(Options {
        chain,
        work,
        label,
        exercise: mode == "exercise",
        tail,
        rounds,
        min_seconds,
    })
}

struct HashReader<R> {
    inner: R,
    hash: Sha256,
}
impl<R: Read> Read for HashReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.hash.update(&buf[..n]);
        Ok(n)
    }
}
struct HashWriter(Sha256);
impl Write for HashWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.update(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn utxo_hash(chain: &ChainState) -> Result<String> {
    let mut rows: Vec<_> = chain.utxos.iter().collect();
    rows.sort_unstable_by(|(a, _), (b, _)| a.txid.0.cmp(&b.txid.0).then(a.vout.cmp(&b.vout)));
    let mut hash = HashWriter(Sha256::new());
    for (outpoint, coin) in rows {
        serde_json::to_writer(&mut hash, &(outpoint, coin))?;
        hash.write_all(b"\n")?;
    }
    Ok(hex::encode(hash.0.finalize()))
}

fn rss() -> Value {
    #[cfg(target_os = "linux")]
    {
        if let Ok(text) = fs::read_to_string("/proc/self/status") {
            let mut values = serde_json::Map::new();
            for line in text.lines() {
                let key = if line.starts_with("VmRSS:") {
                    "rss_bytes"
                } else if line.starts_with("VmHWM:") {
                    "peak_rss_bytes"
                } else {
                    continue;
                };
                if let Some(kib) = line
                    .split_whitespace()
                    .nth(1)
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    values.insert(key.into(), json!(kib * 1024));
                }
            }
            return Value::Object(values);
        }
    }
    json!({"rss_source":"external_process_sampler_required"})
}

#[derive(Clone)]
struct Observer {
    started: Instant,
    phase: Arc<StdMutex<String>>,
    events: Arc<StdMutex<File>>,
    metrics: fn() -> Value,
    data_dir: String,
}
impl Observer {
    fn emit(&self, kind: &str, detail: Value) -> Result<()> {
        let event = json!({"event":kind,"elapsed_ms":self.started.elapsed().as_millis(),
            "phase":self.phase.lock().unwrap().clone(),"process_memory":rss(),
            "allocator":(self.metrics)(),"replay":validation_progress::snapshot(&self.data_dir),"detail":detail});
        let mut out = self.events.lock().unwrap();
        serde_json::to_writer(&mut *out, &event)?;
        out.write_all(b"\n")?;
        out.flush()?;
        Ok(())
    }
    fn phase(&self, phase: &str) -> Result<()> {
        *self.phase.lock().unwrap() = phase.into();
        self.emit("phase", json!({}))?;
        println!("HF135_PHASE {phase}");
        std::io::stdout().flush()?;
        Ok(())
    }
}

fn sale_evidence(settings: &Settings, chain: &ChainState) -> Result<Value> {
    let batches = jin_swap_sale_batch_count(settings)?;
    let reserved_start = batches
        .checked_sub(QUB_JIN_RESERVED_SALE_BATCHES)
        .context("sale count")?;
    if batches != 85 || reserved_start != 43 {
        bail!("unexpected mainnet batch schedule");
    }
    let lock_height = qub_jin_sale_reserve_lock_height(settings);
    let mut reserved_purchases = 0u64;
    let mut sale_markers = 0u64;
    let mut sold = 0u128;
    for (height, block) in chain.blocks.iter().enumerate().skip(1) {
        for tx in block.transactions.iter().skip(1) {
            for (_, purchase, _) in jin_sale_purchases_in_tx(tx, settings) {
                sale_markers += 1;
                sold = sold
                    .checked_add(purchase.amount_units)
                    .context("sold overflow")?;
                if height as u32 >= lock_height && purchase.listing_id >= reserved_start {
                    reserved_purchases += 1;
                }
            }
        }
    }
    if reserved_purchases != 0 {
        bail!("reserved purchase after lock");
    }
    for id in reserved_start..batches {
        if jin_swap_sale_listing_total_units_at_height(
            settings,
            id,
            chain.height().saturating_add(1),
        )? != 0
        {
            bail!("reserved batch capacity");
        }
    }
    let infusion = qub_jin_infusion_state(settings, chain)?;
    if !infusion.active || infusion.lifetime_infused_jin_units < qub_jin_bootstrap_units(settings) {
        bail!("bootstrap accounting");
    }
    let ledger = jin_ledger_from_blocks(settings, &chain.blocks)?;
    let governance =
        verified_governance_state_from_blocks_without_jin_lock_feedback(settings, &chain.blocks)?;
    let locks = verified_governance_active_locks_from_state(&governance, chain.height());
    let locked = locks.values().try_fold(0u128, |sum, v| {
        sum.checked_add(*v).context("locked overflow")
    })?;
    let spendable = ledger.values().try_fold(0u128, |sum, v| {
        sum.checked_add(*v).context("ledger overflow")
    })?;
    if spendable.checked_add(locked) != Some(JIN_TOTAL_SUPPLY_UNITS) {
        bail!("JIN supply conservation");
    }
    let vault = ledger.get(QUB_JIN_INFUSION_VAULT).copied().unwrap_or(0);
    if vault != infusion.active_infused_jin_units || vault > infusion.lifetime_infused_jin_units {
        bail!("active infusion accounting");
    }
    Ok(
        json!({"reserved_listing_ids_inclusive":[reserved_start,batches-1],"reserved_batches":QUB_JIN_RESERVED_SALE_BATCHES,
        "reserve_lock_height":lock_height,"reserved_purchases_at_or_after_lock":reserved_purchases,
        "reserved_current_capacity_units":"0","confirmed_sale_markers":sale_markers,"confirmed_sold_units":sold.to_string(),
        "bootstrap_units":infusion.bootstrap_units.to_string(),"lifetime_infused_units":infusion.lifetime_infused_jin_units.to_string(),
        "active_infusion_vault_units":vault.to_string(),"melted_qub_atoms":infusion.melted_qub_atoms,
        "governance_locked_units":locked.to_string(),"total_supply_units":JIN_TOTAL_SUPPLY_UNITS.to_string(),"supply_conserved":true}),
    )
}

fn same_state(a: &ChainState, b: &ChainState) -> Result<()> {
    if a.network != b.network
        || a.blocks != b.blocks
        || a.utxos != b.utxos
        || a.mempool != b.mempool
        || a.total_work_hex()? != b.total_work_hex()?
    {
        bail!("chain state mismatch");
    }
    Ok(())
}

fn exercise(
    options: &Options,
    settings: &Settings,
    baseline: &ChainState,
    observer: &Observer,
) -> Result<Value> {
    observer.phase("validated_prefix_rollback_restore")?;
    for removed in [1usize, 2, 12] {
        let len = baseline.blocks.len().saturating_sub(removed).max(1);
        let prefix = ChainState::hf134_from_validated_prefix(
            baseline,
            baseline.blocks[..len].to_vec(),
            settings,
        )?;
        let restored =
            ChainState::hf134_from_validated_prefix(&prefix, baseline.blocks.to_vec(), settings)?;
        same_state(&restored, baseline)?;
    }
    let mut corrupt = baseline.blocks.to_vec();
    let last = corrupt.last_mut().context("missing tip")?;
    let output = last
        .transactions
        .first_mut()
        .and_then(|tx| tx.outputs.first_mut())
        .context("tip coinbase output")?;
    output.value = Amount::from_atoms(output.value.atoms() ^ 1)?;
    if ChainState::hf134_from_validated_prefix(baseline, corrupt, settings).is_ok() {
        bail!("same-header body corruption accepted");
    }
    let keep = baseline.blocks.len().saturating_sub(options.tail).max(1);
    let mut active = ChainState::hf134_from_validated_prefix(
        baseline,
        baseline.blocks[..keep].to_vec(),
        settings,
    )?;
    let reader = active.clone();
    let reader_hash = utxo_hash(&reader)?;
    let reader_tip = reader.tip_hash();
    observer.phase("initialize_isolated_committed_prefix")?;
    let paths = NodePaths::from_settings(settings);
    paths.ensure_dirs()?;
    // The private initializer is used only AFTER full input replay and exact
    // validated-prefix reconstruction. It never grants trust to input UTXOs.
    fast_storage::initialize_new_chain(settings, &paths, &active)?;
    observer.phase("committed_tail_append_with_retained_reader")?;
    let started = Instant::now();
    for block in baseline.blocks.iter().skip(keep) {
        connect_block_persist_atomic(settings, &mut active, block.clone())?;
        let (status, _) = load_fast_chain_status(settings)?;
        let (pending, identity) = load_committed_mempool_with_identity(settings)?;
        let id = identity.context("committed identity missing")?;
        if status.height != active.height()
            || status.tip_hash != active.tip_hash()
            || id.tip_hash != active.tip_hash()
            || !pending.is_empty()
        {
            bail!("committed metadata mismatch");
        }
        observer.emit("append", json!({"height":active.height()}))?;
    }
    same_state(&active, baseline)?;
    if reader.tip_hash() != reader_tip || utxo_hash(&reader)? != reader_hash {
        bail!("retained reader mutated");
    }
    drop(reader);
    observer.phase("repeated_commit_status_mempool_reads")?;
    let mut rounds = 0usize;
    while rounds < options.rounds || started.elapsed().as_secs() < options.min_seconds {
        save_chain(settings, &active)?;
        for _ in 0..4 {
            let (status, _) = load_fast_chain_status(settings)?;
            let (pending, id) = load_committed_mempool_with_identity(settings)?;
            if status.tip_hash != baseline.tip_hash()
                || id.context("identity missing")?.tip_hash != baseline.tip_hash()
                || !pending.is_empty()
            {
                bail!("metadata polling mismatch");
            }
        }
        rounds += 1;
        observer.emit(
            "commit_poll_round",
            json!({"round":rounds,"height":active.height()}),
        )?;
    }
    observer.phase("committed_storage_exact_reopen")?;
    let reopened = load_committed_chain(settings, false)?;
    same_state(&reopened, baseline)?;
    Ok(
        json!({"validated_prefix_rollback_depths":[1,2,12],"same_header_corrupted_body_rejected":true,
        "retained_reader_unchanged":true,"committed_append_blocks":baseline.blocks.len()-keep,
        "repeat_commit_poll_rounds":rounds,"exercise_elapsed_seconds":started.elapsed().as_secs(),
        "committed_reopen_blocks_and_utxos_match":true,"competing_valid_fork_fixture_exercised":false,
        "storage_stats":fast_storage_stats(settings)?}),
    )
}

pub fn run(args: Vec<String>, metrics: fn() -> Value) -> Result<()> {
    let options = options(args)?;
    fs::create_dir(&options.work)?;
    let data_dir = options.work.join("isolated-chain");
    let mut settings: Settings = toml::from_str(include_str!("../config/mainnet.toml"))?;
    settings.apply_network_consensus_overrides();
    settings.p2p.enabled = false;
    settings.rpc.enabled = false;
    settings.mining.enabled = false;
    settings.node.data_dir = data_dir.to_string_lossy().into_owned();
    use_inline_storage_maintenance_for_cli();
    let observer = Observer {
        started: Instant::now(),
        phase: Arc::new(StdMutex::new("starting".into())),
        events: Arc::new(StdMutex::new(
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(options.work.join("events.jsonl"))?,
        )),
        metrics,
        data_dir: settings.node.data_dir.clone(),
    };
    let stop = Arc::new(AtomicBool::new(false));
    let done = stop.clone();
    let progress = observer.clone();
    let worker = std::thread::spawn(move || {
        while !done.load(Ordering::Relaxed) {
            let _ = progress.emit("sample", json!({}));
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    let result = (|| -> Result<Value> {
        observer.phase("read_explicit_mainnet_export")?;
        // Buffer outside the hash wrapper so serde's byte-sized reads do not
        // perform one SHA update per byte. de.end() still consumes to EOF.
        let mut reader = BufReader::with_capacity(
            1024 * 1024,
            HashReader {
                inner: File::open(&options.chain)?,
                hash: Sha256::new(),
            },
        );
        let mut de = serde_json::Deserializer::from_reader(&mut reader);
        let mut persisted = PersistedChainState::deserialize(&mut de)?;
        de.end()?;
        drop(de);
        let input_hash = hex::encode(reader.into_inner().hash.finalize());
        if persisted.network != "mainnet" || persisted.blocks.len() <= 100000 {
            bail!("post-HF133 mainnet export required");
        }
        let input_mempool_count = persisted.mempool.len();
        persisted.mempool.clear();
        let mut coinbase_only = 0u64;
        let mut shares_only = 0u64;
        let mut spending = 0u64;
        for block in persisted.blocks.iter().skip(1) {
            if block.transactions.len() == 1 {
                coinbase_only += 1;
            } else if block
                .transactions
                .iter()
                .skip(1)
                .all(is_pool_share_transaction)
            {
                shares_only += 1;
            } else {
                spending += 1;
            }
        }
        observer.phase("full_consensus_replay_and_exported_utxo_verification")?;
        let started = Instant::now();
        let chain = ChainState::from_persisted(persisted, &settings)?;
        let full_replay_ms = started.elapsed().as_millis();
        observer.emit(
            "full_replay_complete",
            json!({"height":chain.height(),"full_replay_ms":full_replay_ms}),
        )?;
        observer.phase("validated_local_mining_parent_without_peer_registry")?;
        p2p::hf135_validate_mining_parent(&settings, &chain, chain.height(), chain.tip_hash())?;
        if p2p::hf135_validate_mining_parent(
            &settings,
            &chain,
            chain.height().saturating_sub(1),
            chain.tip_hash(),
        )
        .is_ok()
        {
            bail!("stale mining parent height accepted");
        }
        let mut stale_hash = chain.tip_hash();
        stale_hash.0[0] ^= 1;
        if p2p::hf135_validate_mining_parent(&settings, &chain, chain.height(), stale_hash).is_ok()
        {
            bail!("stale mining parent hash accepted");
        }
        observer.phase("validated_sale_and_infusion_accounting")?;
        let sale = sale_evidence(&settings, &chain)?;
        let state_hash = utxo_hash(&chain)?;
        let workload = if options.exercise {
            exercise(&options, &settings, &chain, &observer)?
        } else {
            json!({"skipped":true})
        };
        observer.phase("complete")?;
        Ok(
            json!({"schema":"QUB-HF135-OFFLINE-EVIDENCE-1","status":"OFFLINE_MAINNET_VALIDATION_PASS",
            "label":options.label,"harness_version":env!("CARGO_PKG_VERSION"),"network":"mainnet",
            "input_sha256":input_hash,"height":chain.height(),"tip_hash":chain.tip_hash().to_string(),
            "utxo_count":chain.utxos.len(),"utxo_sha256":state_hash,"work_hex":chain.total_work_hex()?,
            "full_replay_ms":full_replay_ms,"total_elapsed_ms":observer.started.elapsed().as_millis(),
            "input_pending_transactions_ignored":input_mempool_count,"sale":sale,"exercise":workload,
            "mining_parent":{"valid_local_parent_without_peer_registry":true,"stale_height_rejected":true,"stale_hash_rejected":true,"live_network_mining_exercised":false},
            "block_workload":{"coinbase_only":coinbase_only,"coinbase_and_shares_only":shares_only,"other_noncoinbase":spending},
            "allocator":metrics(),"process_memory":rss(),"wallets_opened":false,"network_started":false,"production_modified":false,
            "memory_bound_proven":false,"scope":"Explicit public export; consensus replay, isolated storage and historical tail only. Compare same input/workload/build profile across versions; this report alone does not prove a live RSS bound."}),
        )
    })();
    stop.store(true, Ordering::Relaxed);
    let _ = worker.join();
    let report = match &result {
        Ok(value) => value.clone(),
        Err(_) => {
            json!({"schema":"QUB-HF135-OFFLINE-EVIDENCE-1","status":"STOPPED","phase":observer.phase.lock().unwrap().clone(),"error":"VALIDATION_OR_IO_FAILURE","wallets_opened":false,"network_started":false,"production_modified":false})
        }
    };
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(options.work.join("report.json"))?;
    serde_json::to_writer_pretty(&mut out, &report)?;
    out.write_all(b"\n")?;
    out.sync_all()?;
    println!(
        "HF135_RESULT {}",
        report["status"].as_str().unwrap_or("STOPPED")
    );
    result.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "qub-hf135-evidence-test-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn arguments(&self, work: &Path) -> Vec<String> {
            vec![
                "--chain".into(),
                self.0.join("public-chain.json").display().to_string(),
                "--work-dir".into(),
                work.display().to_string(),
                "--mode".into(),
                "replay".into(),
            ]
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn empty_metrics() -> Value {
        json!({})
    }

    #[test]
    fn hf135_evidence_existing_work_directory_is_never_reused_or_changed() {
        let scratch = Scratch::new();
        fs::write(scratch.0.join("public-chain.json"), b"{}").unwrap();
        let existing = scratch.0.join("existing");
        fs::create_dir(&existing).unwrap();
        fs::write(existing.join("keep.txt"), b"preserved").unwrap();
        assert!(run(scratch.arguments(&existing), empty_metrics).is_err());
        assert_eq!(fs::read(existing.join("keep.txt")).unwrap(), b"preserved");
        assert_eq!(fs::read_dir(&existing).unwrap().count(), 1);
    }

    #[test]
    fn hf135_evidence_bad_input_stops_without_echoing_content_or_modifying_input() {
        let scratch = Scratch::new();
        let path = scratch.0.join("public-chain.json");
        let input = b"PRIVATE_FIXTURE_DO_NOT_SHARE";
        fs::write(&path, input).unwrap();
        let work = scratch.0.join("fresh");
        assert!(run(scratch.arguments(&work), empty_metrics).is_err());
        let report = fs::read_to_string(work.join("report.json")).unwrap();
        let value: Value = serde_json::from_str(&report).unwrap();
        assert_eq!(value["status"], "STOPPED");
        assert_eq!(value["phase"], "read_explicit_mainnet_export");
        assert!(!report.contains("PRIVATE_FIXTURE"));
        assert!(!work.join("isolated-chain").exists());
        assert_eq!(fs::read(&path).unwrap(), input);
    }

    #[test]
    fn hf135_evidence_unknown_duplicate_flags_and_excessive_budgets_stop_before_work() {
        let scratch = Scratch::new();
        fs::write(scratch.0.join("public-chain.json"), b"{}").unwrap();
        for extra in [
            vec!["--mode", "replay"],
            vec!["--config", "wallet.toml"],
            vec!["--tail", "0"],
            vec!["--rounds", "100001"],
            vec!["--min-seconds", "86401"],
            vec!["--label", "bad\nlabel"],
        ] {
            let work = scratch.0.join("fresh");
            let mut args = scratch.arguments(&work);
            args.extend(extra.into_iter().map(String::from));
            assert!(run(args, empty_metrics).is_err());
            assert!(!work.exists());
        }
    }

    #[test]
    fn hf135_evidence_buffered_hash_includes_every_input_byte() {
        let bytes = b" {\"public\": [1,2,3]} \n\t  ";
        for capacity in [1, 8, 4096] {
            let mut reader = BufReader::with_capacity(
                capacity,
                HashReader {
                    inner: std::io::Cursor::new(bytes),
                    hash: Sha256::new(),
                },
            );
            let mut de = serde_json::Deserializer::from_reader(&mut reader);
            let _: Value = Value::deserialize(&mut de).unwrap();
            de.end().unwrap();
            drop(de);
            assert_eq!(
                hex::encode(reader.into_inner().hash.finalize()),
                hex::encode(Sha256::digest(bytes))
            );
        }
    }
}
