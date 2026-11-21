//! Offline MAINNET-context tests: no mining, listeners, broadcasts or seed access.
use super::*;

struct Fixture {
    settings: Settings,
    chain: ChainState,
    directory: PathBuf,
    _serial: MutexGuard<'static, ()>,
}

impl Fixture {
    fn new() -> Self {
        static SERIAL: Mutex<()> = Mutex::new(());
        let serial = SERIAL.lock().unwrap();
        let (mut settings, chain) = crate::hf134_tests::fixture();
        let directory = std::env::temp_dir().join(format!(
            "qub-hf135-mining-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        fs::create_dir_all(&directory).unwrap();
        settings.node.data_dir = directory.to_string_lossy().into_owned();
        Self {
            settings,
            chain,
            directory,
            _serial: serial,
        }
    }

    fn put(&self, index: usize) -> PendingBlockRelay {
        let pending =
            new_pending_block_relay(&self.settings, &self.chain.blocks[index], index as u32);
        let _lock = hf135_pending_relay_lock(&self.settings).unwrap();
        write_pending_block_relay_unlocked(&self.settings, &pending).unwrap();
        pending
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        unregister_live_chain(&self.settings);
        let _ = fs::remove_dir_all(&self.directory);
    }
}

#[test]
fn hf135_local_identity_needs_checkpoint_and_exact_parent() {
    let a = Hash256::from_hex(&"11".repeat(32)).unwrap();
    let b = Hash256::from_hex(&"22".repeat(32)).unwrap();
    let floor = MAINNET_FORK_SAFETY_CHECKPOINT_HEIGHT;
    assert!(hf135_check_mining_identity(true, floor - 1, a, floor - 1, a).is_err());
    assert!(hf135_check_mining_identity(true, floor, a, floor, a).is_ok());
    assert!(hf135_check_mining_identity(true, floor + 20, a, floor + 20, a).is_ok());
    assert!(hf135_check_mining_identity(true, floor + 1, a, floor, a).is_err());
    assert!(hf135_check_mining_identity(true, floor, b, floor, a).is_err());
}

#[test]
fn hf135_automatic_fork_choice_keeps_ties_and_requires_more_work() {
    let local = num_bigint::BigUint::from(100u32);
    assert!(!hf135_strictly_better_work(
        &num_bigint::BigUint::from(99u32),
        &local
    ));
    assert!(!hf135_strictly_better_work(&local, &local));
    assert!(hf135_strictly_better_work(
        &num_bigint::BigUint::from(101u32),
        &local
    ));
    let (settings, _) = crate::hf134_tests::fixture();
    assert!(
        !prefer_peer_tip_on_equal_work(&settings, "offline-fixture.invalid:19030"),
        "mainnet equal-work peer must not replace local tip"
    );
}

#[test]
fn hf135_offline_guard_rejects_incomplete_mainnet_without_peer_contact() {
    let mut fixture = Fixture::new();
    // Even with networking nominally enabled, these entry points touch only
    // the validated owner. No network service is started by this test.
    fixture.settings.p2p.enabled = true;
    let owner = Arc::new(Mutex::new(fixture.chain.clone()));
    register_live_chain(&fixture.settings, &owner);
    let error = mining_safety_check(&fixture.settings)
        .unwrap_err()
        .to_string();
    assert!(error.contains("initial mainnet sync required"));
    assert!(mining_parent_guard(
        &fixture.settings,
        fixture.chain.height(),
        fixture.chain.tip_hash()
    )
    .is_err());
    assert!(mining_parent_submit_guard(
        &fixture.settings,
        fixture.chain.height(),
        fixture.chain.tip_hash()
    )
    .is_err());
    assert!(hf113_live_tip_pause_reason(
        &fixture.settings,
        fixture.chain.height(),
        fixture.chain.tip_hash(),
        1
    )
    .is_some());
    let report = hf135_local_mining_report(&fixture.chain);
    assert_eq!(report.peers_contacted, 0);
    assert!(!report.fresh_at_tip && !report.canonical_tip_proven);
}

#[test]
fn hf135_busy_validated_owner_never_falls_back_to_ui_snapshot() {
    let fixture = Fixture::new();
    let owner = Arc::new(Mutex::new(fixture.chain.clone()));
    register_live_chain(&fixture.settings, &owner);
    let _guard = owner.lock().unwrap();
    assert!(mining_safety_check(&fixture.settings)
        .unwrap_err()
        .to_string()
        .contains("busy"));
}

#[test]
fn hf135_wrong_network_is_not_a_valid_mining_parent() {
    let fixture = Fixture::new();
    let mut wrong = fixture.chain.clone();
    wrong.network = "wrong-network".to_owned();
    assert!(hf135_validate_mining_parent(
        &fixture.settings,
        &wrong,
        wrong.height(),
        wrong.tip_hash()
    )
    .unwrap_err()
    .to_string()
    .contains("network/genesis"));
}

#[test]
fn hf135_late_success_and_failure_cannot_erase_newer_relay_target() {
    let fixture = Fixture::new();
    let old = fixture.put(1);
    let newer = fixture.put(2);
    let mut success = BlockRelayReport {
        block_hash: old.block_hash.clone(),
        ..BlockRelayReport::default()
    };
    update_block_relay_report(
        &mut success,
        BlockRelayPeerResult {
            peer: "offline-ordinary-fixture".to_owned(),
            transport: "ack".to_owned(),
            status: "accepted".to_owned(),
            ..BlockRelayPeerResult::default()
        },
    );
    assert!(success.delivered());
    hf135_record_relay_completion(&fixture.settings, &success).unwrap();
    let failure = BlockRelayReport {
        block_hash: old.block_hash,
        attempts: 24,
        ..BlockRelayReport::default()
    };
    hf135_record_relay_completion(&fixture.settings, &failure).unwrap();
    let current = load_pending_block_relay(&fixture.settings)
        .unwrap()
        .unwrap();
    assert_eq!(current.block_hash, newer.block_hash);
    assert_eq!(current.attempts, 0);
    assert_eq!(current.last_attempt_unix, 0);
    // Retrying the older attempt must not replace the new target either.
    schedule_pending_block_relay(&fixture.settings, &fixture.chain.blocks[1], 1).unwrap();
    assert_eq!(
        load_pending_block_relay(&fixture.settings)
            .unwrap()
            .unwrap()
            .block_hash,
        newer.block_hash
    );
}

#[test]
fn hf135_completion_updates_only_its_own_record() {
    let fixture = Fixture::new();
    let pending = fixture.put(1);
    let failure = BlockRelayReport {
        block_hash: pending.block_hash.clone(),
        attempts: 3,
        ..BlockRelayReport::default()
    };
    hf135_record_relay_completion(&fixture.settings, &failure).unwrap();
    assert_eq!(
        load_pending_block_relay(&fixture.settings)
            .unwrap()
            .unwrap()
            .attempts,
        3
    );
    assert!(clear_pending_block_relay_if_hash(&fixture.settings, &pending.block_hash).unwrap());
    assert!(load_pending_block_relay(&fixture.settings)
        .unwrap()
        .is_none());
}

#[test]
fn hf135_relay_claim_is_hash_scoped_and_backed_off() {
    let fixture = Fixture::new();
    let pending = fixture.put(1);
    assert!(!hf135_claim_pending_attempt(&fixture.settings, "different-hash").unwrap());
    assert!(hf135_claim_pending_attempt(&fixture.settings, &pending.block_hash).unwrap());
    assert!(!hf135_claim_pending_attempt(&fixture.settings, &pending.block_hash).unwrap());
    assert!(hf135_retry_due(0, 0));
    assert!(!hf135_retry_due(100, 99));
    assert!(!hf135_retry_due(
        100,
        100 + HF125_BLOCK_RELAY_RETRY_SECS - 1
    ));
    assert!(hf135_retry_due(100, 100 + HF125_BLOCK_RELAY_RETRY_SECS));
}

#[test]
fn hf135_outbox_failure_does_not_enter_mining_eligibility() {
    let fixture = Fixture::new();
    fs::write(pending_block_relay_path(&fixture.settings), b"corrupt").unwrap();
    assert!(load_pending_block_relay(&fixture.settings).is_err());
    let hash = fixture.chain.tip_hash();
    assert!(hf135_check_mining_identity(
        true,
        MAINNET_FORK_SAFETY_CHECKPOINT_HEIGHT,
        hash,
        MAINNET_FORK_SAFETY_CHECKPOINT_HEIGHT,
        hash
    )
    .is_ok());
    assert!(
        pending_block_relay_path(&fixture.settings).exists(),
        "retain corrupt evidence"
    );
}

#[test]
fn hf135_outbox_lock_coordinates_processes_and_releases_on_exit() {
    const CHILD: &str = "QUB_HF135_LOCK_CHILD_PATH";
    if let Some(path) = std::env::var_os(CHILD) {
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .unwrap();
        assert!(matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock)));
        return;
    }
    let fixture = Fixture::new();
    let lock = hf135_pending_relay_lock(&fixture.settings).unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "p2p::hf135_mining_tests::hf135_outbox_lock_coordinates_processes_and_releases_on_exit",
            "--nocapture",
        ])
        .env(CHILD, fixture.directory.join("pending-block-relay.lock"))
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stdout)
    );
    drop(lock);
    let _next = hf135_pending_relay_lock(&fixture.settings).unwrap();
}

#[test]
fn hf135_worker_attempts_are_bounded_and_stop_when_idle_or_failed() {
    let mut attempts = 0;
    hf135_run_relay_passes(|| {
        attempts += 1;
        Ok(Some(BlockRelayReport::default()))
    });
    assert_eq!(attempts, HF135_RELAY_PASSES_PER_WORKER);
    attempts = 0;
    hf135_run_relay_passes(|| {
        attempts += 1;
        Ok(None)
    });
    assert_eq!(attempts, 1);
    attempts = 0;
    hf135_run_relay_passes(|| {
        attempts += 1;
        Err(anyhow::anyhow!("offline injected failure"))
    });
    assert_eq!(attempts, 1);
}

#[test]
fn hf135_standalone_cache_reuses_only_exact_validated_revision() {
    let fixture = Fixture::new();
    let prefix =
        ChainState::from_blocks(fixture.chain.blocks[..2].to_vec(), &fixture.settings).unwrap();
    save_chain(&fixture.settings, &prefix).unwrap();
    hf135_forget_standalone_mining_snapshot().unwrap();
    let first = load_validated_mining_chain(&fixture.settings).unwrap();
    let second = load_validated_mining_chain(&fixture.settings).unwrap();
    assert!(Arc::ptr_eq(&first.blocks, &second.blocks));
    assert!(Arc::ptr_eq(&first.utxos, &second.utxos));
    assert_eq!(first.utxos, prefix.utxos);

    let mut advanced = first.clone();
    connect_block_persist_atomic(
        &fixture.settings,
        &mut advanced,
        fixture.chain.blocks[2].clone(),
    )
    .unwrap();
    // A previous validated snapshot is stale, even though it remains valid history.
    assert!(remember_validated_mining_snapshot(&fixture.settings, &first).is_err());
    let third = load_validated_mining_chain(&fixture.settings).unwrap();
    assert_eq!(third.height(), 2);
    assert_eq!(third.utxos, advanced.utxos);
    assert!(!Arc::ptr_eq(&first.blocks, &third.blocks));
    assert!(!Arc::ptr_eq(&first.utxos, &third.utxos));

    // The accepted caller can seed the cache without a second chain replay.
    remember_validated_mining_snapshot(&fixture.settings, &advanced).unwrap();
    let remembered = load_validated_mining_chain(&fixture.settings).unwrap();
    assert!(Arc::ptr_eq(&remembered.blocks, &advanced.blocks));
    assert!(Arc::ptr_eq(&remembered.utxos, &advanced.utxos));
    hf135_forget_standalone_mining_snapshot().unwrap();
}

#[test]
fn hf135_cache_key_includes_settings_network_and_directory() {
    let fixture = Fixture::new();
    let baseline = hf135_mining_cache_key(&fixture.settings).unwrap();
    let mut changed = fixture.settings.clone();
    changed.consensus.coinbase_maturity += 1;
    assert_ne!(baseline, hf135_mining_cache_key(&changed).unwrap());
    changed = fixture.settings.clone();
    changed.network.magic.push('x');
    assert_ne!(baseline, hf135_mining_cache_key(&changed).unwrap());
    changed = fixture.settings.clone();
    changed.node.data_dir = fixture
        .directory
        .join("other")
        .to_string_lossy()
        .into_owned();
    fs::create_dir_all(&changed.node.data_dir).unwrap();
    assert_ne!(baseline, hf135_mining_cache_key(&changed).unwrap());
}

#[test]
fn hf135_live_owner_replaces_and_drops_standalone_cached_arcs() {
    let fixture = Fixture::new();
    save_chain(&fixture.settings, &fixture.chain).unwrap();
    remember_validated_mining_snapshot(&fixture.settings, &fixture.chain).unwrap();
    let cached = load_validated_mining_chain(&fixture.settings).unwrap();
    let owner = Arc::new(Mutex::new(fixture.chain.clone()));
    register_live_chain(&fixture.settings, &owner);
    let _locked = owner.lock().unwrap();
    assert!(load_validated_mining_chain(&fixture.settings)
        .unwrap_err()
        .to_string()
        .contains("busy"));
    assert!(hf135_validated_mining_cache().lock().unwrap().is_none());
    drop(cached);
}

#[test]
fn hf135_cold_mining_cache_misses_are_single_flight() {
    let fixture = Fixture::new();
    save_chain(&fixture.settings, &fixture.chain).unwrap();
    hf135_forget_standalone_mining_snapshot().unwrap();
    let _active = hf135_mining_replay_lock().lock().unwrap();
    assert!(load_validated_mining_chain(&fixture.settings)
        .unwrap_err()
        .to_string()
        .contains("replay is busy"));
}

#[test]
fn hf135_recovered_previous_snapshot_is_never_cached_as_current() {
    let fixture = Fixture::new();
    let paths = NodePaths::from_settings(&fixture.settings);
    let mut local = ChainState::new_with_genesis(&fixture.settings).unwrap();
    crate::fast_storage::initialize_new_chain(&fixture.settings, &paths, &local).unwrap();
    for block in fixture.chain.blocks.iter().skip(1).take(2) {
        local
            .connect_block(block.clone(), &fixture.settings)
            .unwrap();
        crate::fast_storage::commit_chain(&fixture.settings, &paths, &local).unwrap();
    }
    let pointer_bytes = fs::read(&paths.fast_pointer_file).unwrap();
    let current: serde_json::Value = serde_json::from_slice(&pointer_bytes).unwrap();
    let state_path = paths
        .fast_storage_dir
        .join(current["state_file"].as_str().unwrap());
    let original_state = fs::read(&state_path).unwrap();
    fs::write(&state_path, b"{corrupt-current-state").unwrap();
    hf135_forget_standalone_mining_snapshot().unwrap();

    let recovered = load_validated_mining_chain(&fixture.settings).unwrap();
    let expected =
        ChainState::from_blocks(fixture.chain.blocks[..2].to_vec(), &fixture.settings).unwrap();
    assert_eq!(recovered.height(), 1);
    assert_eq!(recovered.utxos, expected.utxos);
    assert_eq!(recovered.tip_hash(), expected.tip_hash());
    assert!(hf135_validated_mining_cache().lock().unwrap().is_none());
    assert_eq!(fs::read(&paths.fast_pointer_file).unwrap(), pointer_bytes);
    assert_eq!(fs::read(&state_path).unwrap(), b"{corrupt-current-state");

    // Repairing the referenced state without changing the pointer must expose
    // CURRENT immediately, not retain a PREVIOUS snapshot keyed by CURRENT.
    fs::write(&state_path, original_state).unwrap();
    let repaired = load_validated_mining_chain(&fixture.settings).unwrap();
    assert_eq!(repaired.height(), 2);
    assert_eq!(repaired.tip_hash(), local.tip_hash());
    assert_eq!(repaired.utxos, local.utxos);
    hf135_forget_standalone_mining_snapshot().unwrap();
}
