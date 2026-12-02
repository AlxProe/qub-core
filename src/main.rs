#![recursion_limit = "512"]

use anyhow::{bail, Context, Result};
use qubd::*;
use std::collections::HashMap;
use std::env;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args: Vec<String> = env::args().skip(1).collect();
    let config_path =
        take_flag(&mut args, "--config").unwrap_or_else(|| "config/regtest.toml".to_string());
    let settings = Settings::load_from_path(&config_path)?;
    if args.is_empty() || args[0] == "help" || args[0] == "--help" {
        help(&config_path);
        return Ok(());
    }
    let unlock = args.iter().any(|a| a == "--unlock-wallet");
    args.retain(|a| a != "--unlock-wallet");
    if args.is_empty() { bail!("A command is required after --unlock-wallet"); }
    if unlock {
        if matches!(args[0].as_str(), "node"|"rpc-api"|"explorer-api") {bail!("Node/API services do not accept wallet unlock; run signing commands separately");}
        let password = prompt_wallet_password("Wallet passphrase (not saved): ")?;
        let scope = if matches!(args[0].as_str(), "pool-mine"|"pool-join") {wallet_vault::Access::Mining}else{wallet_vault::Access::Full};
        unlock_wallet(&settings, &password, scope)?;
    }
    // Finite commands must not exit with detached maintenance holding a lease.
    // The GUI is a separate binary; persistent services keep background work.
    if !matches!(args[0].as_str(), "node" | "rpc-api" | "explorer-api") {
        use_inline_storage_maintenance_for_cli();
    }
    match args[0].as_str() {
        "wallet-encrypt" => cmd_wallet_security(&settings, "encrypt"),
        "wallet-change-password" => cmd_wallet_security(&settings, "change"),
        "wallet-backup" => cmd_wallet_security(&settings, "backup"),
        "wallet-security-status" => cmd_wallet_security(&settings, "status"),
        "wallet-finish-migration" => cmd_wallet_security(&settings, "finish"),
        "init" => cmd_init(&settings),
        "info" => cmd_info(&settings),
        "status-fast" => cmd_status_fast(&settings),
        "storage-stats" => cmd_storage_stats(&settings),
        "export-chain-json" => cmd_export_chain_json(&settings, args.get(1).map(String::as_str)),
        "validate" => { let chain = load_or_init_chain(&settings)?; chain.validate_all(&settings)?; println!("OK height={} bestblockhash={}", chain.height(), chain.tip_hash()); Ok(()) },
        "node" => p2p::run_node(settings.clone()),
        "sync" => cmd_sync(&settings),
        "peers" => cmd_peers(&settings),
        "peers-raw" => cmd_peers_raw(&settings),
        "preflight" => cmd_preflight(&settings),
        "wallet-new" => cmd_wallet_new(&settings),
        "wallet-address" => { let w = load_or_init_wallet(&settings)?; println!("{}", w.default_address().unwrap_or("wallet empty; run wallet-new")); Ok(()) },
        "wallet-list" => cmd_wallet_list(&settings),
        "balance" => cmd_balance(&settings),
        "jin-balance" => cmd_jin_balance(&settings, args.get(1).map(String::as_str)),
        "jin-sale-list" => cmd_jin_sale_list(&settings),
        "buy-jin" => cmd_buy_jin(&settings, args.get(1).context("usage: buy-jin <listing-id> <amount_jin> [fee]")?, args.get(2).context("usage: buy-jin <listing-id> <amount_jin> [fee]")?, args.get(3).map(String::as_str).unwrap_or("0.00001")),
        "qub-jin-infusion" => cmd_qub_jin_infusion(&settings),
        "infuse-jin-qub" => cmd_infuse_jin_qub(&settings, args.get(1).context("usage: infuse-jin-qub <amount_jin> [fee]")?, args.get(2).map(String::as_str).unwrap_or("0.00001")),
        "melt-qub-jin" => cmd_melt_qub_jin(&settings, args.get(1).context("usage: melt-qub-jin <amount_qub> [fee] [min_jin]")?, args.get(2).map(String::as_str).unwrap_or("0.00001"), args.get(3).map(String::as_str)),
        "mempool" => cmd_mempool(&settings),
        "relay-mempool" => cmd_relay_mempool(&settings),
        "block-relay-status" => cmd_block_relay_status(&settings),
        "relay-pending-block" => cmd_relay_pending_block(&settings),
        "tx-delivery-status" => cmd_tx_delivery_status(&settings, args.get(1).map(String::as_str)),
        "relay-pending-txs" => cmd_relay_pending_txs(&settings),
        "send" => cmd_send(&settings, args.get(1).context("usage: send <address-or-name.qub> <amount> [fee]")?, args.get(2).context("usage: send <address-or-name.qub> <amount> [fee]")?, args.get(3).map(String::as_str).unwrap_or("0.00001")),
        "send-jin" => cmd_send_jin(&settings, args.get(1).context("usage: send-jin <address-or-name.qub> <amount_jin> [fee] [fee_asset=JIN|QUB]")?, args.get(2).context("usage: send-jin <address-or-name.qub> <amount_jin> [fee] [fee_asset=JIN|QUB]")?, args.get(3).map(String::as_str).unwrap_or("0.001"), args.get(4).map(String::as_str).unwrap_or("JIN")),
        "send-multi" => cmd_send_multi(&settings, args.get(1).context("usage: send-multi <asset=QUB|JIN> <entries addr:amount,...> [fee] [fee_asset=JIN|QUB]")?, args.get(2).context("usage: send-multi <asset=QUB|JIN> <entries addr:amount,...> [fee] [fee_asset=JIN|QUB]")?, args.get(3).map(String::as_str).unwrap_or("0.00001"), args.get(4).map(String::as_str).unwrap_or("QUB")),
        "blast-create" => cmd_blast_create(&settings, args.get(1).context("usage: blast-create <total_qub> <per_claim_qub> <max_claims> [private_code] [fee]")?, args.get(2).context("usage: blast-create <total_qub> <per_claim_qub> <max_claims> [private_code] [fee]")?, args.get(3).context("usage: blast-create <total_qub> <per_claim_qub> <max_claims> [private_code] [fee]")?, args.get(4).map(String::as_str), args.get(5).map(String::as_str).unwrap_or("0.00001")),
        "blast-claim" => cmd_blast_claim(&settings, args.get(1).context("usage: blast-claim <QUBBLAST1|txid|vout|code> [claimant-address]")?, args.get(2).map(String::as_str)),
        "convert-jin-token" => cmd_convert_jin_token(&settings, args.get(1).context("usage: convert-jin-token <matrix-address> <amount_jin> [fee] [fee_asset=JIN|QUB]")?, args.get(2).context("usage: convert-jin-token <matrix-address> <amount_jin> [fee] [fee_asset=JIN|QUB]")?, args.get(3).map(String::as_str).unwrap_or("0.001"), args.get(4).map(String::as_str).unwrap_or("JIN")),
        "qns-resolve" => cmd_qns_resolve(&settings, args.get(1).context("usage: qns-resolve <name.qub>")?),
        "qns-price" => cmd_qns_price(&settings, args.get(1).context("usage: qns-price <name.qub>")?),
        "qns-list" => cmd_qns_list(&settings, args.get(1).map(String::as_str)),
        "qns-register" => cmd_qns_register(&settings, args.get(1).context("usage: qns-register <name.qub> [target-address] [fee]")?, args.get(2).map(String::as_str), args.get(3).map(String::as_str).unwrap_or("0.00001")),
        "library-list" => cmd_library_list(&settings),
        "library-read" => cmd_library_read(&settings, args.get(1).context("usage: library-read <post-id>")?),
        "library-create" => cmd_library_create(&settings, args.get(1).context("usage: library-create <title> <category> <body> [fee]")?, args.get(2).context("usage: library-create <title> <category> <body> [fee]")?, args.get(3).context("usage: library-create <title> <category> <body> [fee]")?, args.get(4).map(String::as_str).unwrap_or("0.00001")),
        "library-comment" => cmd_library_comment(&settings, args.get(1).context("usage: library-comment <post-id> <body> [parent-comment-id|-] [fee]")?, args.get(2).context("usage: library-comment <post-id> <body> [parent-comment-id|-] [fee]")?, args.get(3).map(String::as_str), args.get(4).map(String::as_str).unwrap_or("0.00001")),
        "library-vote" => cmd_library_vote(&settings, args.get(1).context("usage: library-vote <post|comment> <target-id> <up|down> [fee]")?, args.get(2).context("usage: library-vote <post|comment> <target-id> <up|down> [fee]")?, args.get(3).context("usage: library-vote <post|comment> <target-id> <up|down> [fee]")?, args.get(4).map(String::as_str).unwrap_or("0.00001")),
        "library-edit" => cmd_library_edit(&settings, args.get(1).context("usage: library-edit <post|comment> <target-id> <title> <category> <body> [fee]")?, args.get(2).context("usage: library-edit <post|comment> <target-id> <title> <category> <body> [fee]")?, args.get(3).context("usage: library-edit <post|comment> <target-id> <title> <category> <body> [fee]")?, args.get(4).context("usage: library-edit <post|comment> <target-id> <title> <category> <body> [fee]")?, args.get(5).context("usage: library-edit <post|comment> <target-id> <title> <category> <body> [fee]")?, args.get(6).map(String::as_str).unwrap_or("0.00001")),
        "library-delete" => cmd_library_delete(&settings, args.get(1).context("usage: library-delete <post|comment> <target-id> [fee]")?, args.get(2).context("usage: library-delete <post|comment> <target-id> [fee]")?, args.get(3).map(String::as_str).unwrap_or("0.00001")),
        "pool-list" => cmd_pool_list(&settings),
        "pool-info" => cmd_pool_info(&settings, args.get(1).context("usage: pool-info <pool-id>")?),
        "pool-create" => cmd_pool_create(&settings, args.get(1).context("usage: pool-create <name> [commission_bps] [capacity_slots] [manager-address] [fee]")?, args.get(2).map(String::as_str).unwrap_or("0"), args.get(3).map(String::as_str).unwrap_or("8"), args.get(4).map(String::as_str), args.get(5).map(String::as_str).unwrap_or("0.00001")),
        "pool-top-up" => cmd_pool_top_up(&settings, args.get(1).context("usage: pool-top-up <pool-id> <extra_capacity_slots> [fee]")?, args.get(2).context("usage: pool-top-up <pool-id> <extra_capacity_slots> [fee]")?, args.get(3).map(String::as_str).unwrap_or("0.00001")),
        "pool-set-commission" => cmd_pool_set_commission(&settings, args.get(1).context("usage: pool-set-commission <pool-id> <new_commission_bps> [fee]")?, args.get(2).context("usage: pool-set-commission <pool-id> <new_commission_bps> [fee]")?, args.get(3).map(String::as_str).unwrap_or("0.00001")),
        "pool-rename" => cmd_pool_rename(&settings, args.get(1).context("usage: pool-rename <pool-id> <new-name> [fee]")?, args.get(2).context("usage: pool-rename <pool-id> <new-name> [fee]")?, args.get(3).map(String::as_str).unwrap_or("0.00001")),
        "pool-join" => cmd_pool_join(&settings, args.get(1).context("usage: pool-join <pool-id> [miner-address]")?, args.get(2).map(String::as_str)),
        "pool-mine" => cmd_pool_mine(&settings, args.get(1).context("usage: pool-mine <pool-id> [blocks] [miner-address]")?, args.get(2).map(String::as_str).unwrap_or("1").parse()?, args.get(3).map(String::as_str)),
        "mine" => cmd_mine(&settings, args.get(1).map(String::as_str).unwrap_or("1").parse()?, args.get(2).map(String::as_str)),
        "explorer-api" => cmd_explorer_api(&settings, args.get(1).map(String::as_str).unwrap_or("127.0.0.1:18765")),
        "rpc-api" => cmd_rpc_api(&settings, args.get(1).map(String::as_str).unwrap_or(settings.rpc.bind.as_str())),
        other => bail!("unknown command {other}"),
    }
}

fn cmd_init(settings: &Settings) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    println!("initialized {}", settings.network.name);
    println!("height: {}", chain.height());
    println!("bestblockhash: {}", chain.tip_hash());
    println!("wallet_keys: {}", wallet.keys.len());
    println!("{}", v1_feature_notice(settings));
    Ok(())
}

fn cmd_status_fast(settings: &Settings) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string_pretty(&status_fast_json(settings, true)?)?
    );
    Ok(())
}


fn cmd_block_relay_status(settings: &Settings) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string_pretty(&p2p::block_relay_status(settings)?)?
    );
    Ok(())
}

fn cmd_relay_pending_block(settings: &Settings) -> Result<()> {
    let value = match p2p::relay_pending_block_now(settings)? {
        Some(report) => serde_json::to_value(report)?,
        None => serde_json::json!({
            "ok": true,
            "pending": false,
            "detail": "no pending local block relay",
        }),
    };
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

fn cmd_tx_delivery_status(settings: &Settings, txid: Option<&str>) -> Result<()> {
    let txid = txid.map(Hash256::from_hex).transpose()?;
    println!(
        "{}",
        serde_json::to_string_pretty(&p2p::tx_delivery_status(settings, txid)?)?
    );
    Ok(())
}

fn cmd_relay_pending_txs(settings: &Settings) -> Result<()> {
    let reports = p2p::relay_pending_txs_now(settings)?;
    let attempted = reports.len();
    let delivered = reports.iter().filter(|report| report.delivered()).count();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "ok": true,
            "network": settings.network.name,
            "attempted": attempted,
            "delivered": delivered,
            "reports": reports,
            "hf127_reliable_transaction_delivery": true,
        }))?
    );
    Ok(())
}

fn hf127_cli_pre_tx_gate(settings: &Settings) -> Result<()> {
    if settings.p2p.enabled {
        p2p::hf127_transaction_parent_guard(settings, 60_000)
            .context("transaction parent/synchronization guard failed")?;
    }
    Ok(())
}

fn status_fast_json(settings: &Settings, include_local_paths: bool) -> Result<serde_json::Value> {
    let paths = NodePaths::from_settings(settings);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let chain_state_exists = paths.fast_storage_exists() || paths.chain_file.exists();
    if !chain_state_exists {
        let mut value = serde_json::json!({
            "ok": false,
            "mode": "status-fast",
            "version": env!("CARGO_PKG_VERSION"),
            "network": settings.network.name,
            "chain_file_exists": false,
            "fast_storage_exists": false,
            "storage_engine": "uninitialized",
            "hf123_fast_chain_engine": true,
            "hf125_reliable_block_delivery": true,
            "hf125_fork_safe_publication": true,
            "hf126_equal_height_recovery": true,
            "hf126_equal_height_ties_mineable": true,
            "hf127_reliable_transaction_delivery": true,
            "hf127_tx_submit_reserve_lane": true,
            "hf127_low_latency_propagation": true,
            "hf127_full_power_mining_controls": true,
            "hf128_live_mining_power_application": true,
            "hf128_pool_liveness_compatibility": true,
            "hf128_bounded_chain_sync": true,
            "hf128_seed_identity_dedupe": true,
            "hf128_self_alias_quarantine": true,
            "hf128_atomic_explorer_snapshot": true,
            "hf128_updater_recovery": true,
            "hf129_post_commit_live_first": true,
            "hf129_detached_legacy_export": true,
            "hf129_priority_sync_writer": true,
            "hf129_typed_sync_outcomes": true,
            "hf129_stale_http_tip_rejected": true,
            "hf129_monotonic_gui_snapshots": true,
            "hf129_typed_mining_resume": true,
            "hf129_explorer_latest_wins": true,
            "hf129_fce_only_snapshot_publisher": true,
            "protocol_epoch_2_activation_height": protocol_epoch_2_activation_height(settings),
            "post_activation_block_version": PROTOCOL_EPOCH_2_BLOCK_VERSION,
            "hf133_asert_mtp": settings.network.name == "mainnet",
            "daa_v3_activation_height": if settings.network.name == "mainnet" { Some(MAINNET_DAA_V3_ACTIVATION_HEIGHT) } else { None },
            "daa_v3_half_life_secs": DAA_V3_HALF_LIFE_SECS,
            "protocol_epoch_3_block_version": PROTOCOL_EPOCH_3_BLOCK_VERSION,
            "hf121_status_fast": true,
            "hf121_r2_bounded_memory": true,
            "hf123_single_canonical_owner": live_chain_arc(settings).is_some(),
            "generated_at_unix": now,
            "note": "chain file not found; node may not be initialized yet"
        });
        if include_local_paths {
            if let Some(obj) = value.as_object_mut() {
                obj.insert(
                    "data_dir".to_string(),
                    serde_json::Value::String(paths.data_dir.display().to_string()),
                );
                obj.insert(
                    "chain_file".to_string(),
                    serde_json::Value::String(paths.chain_file.display().to_string()),
                );
                obj.insert(
                    "chain_status_file".to_string(),
                    serde_json::Value::String(paths.chain_status_file.display().to_string()),
                );
                obj.insert(
                    "fast_storage_dir".to_string(),
                    serde_json::Value::String(paths.fast_storage_dir.display().to_string()),
                );
                obj.insert(
                    "fast_pointer_file".to_string(),
                    serde_json::Value::String(paths.fast_pointer_file.display().to_string()),
                );
            }
        }
        return Ok(value);
    }

    let (status, source) = load_fast_chain_status(settings)?;
    let source_name = match source {
        FastChainStatusSource::FastStorageMetadata => "fast-chain-engine-metadata",
        FastChainStatusSource::Metadata => "chain-status-metadata",
        FastChainStatusSource::StreamScan => "bounded-memory-stream-scan",
    };
    let next_height = status.height.saturating_add(1);
    let epoch_height = protocol_epoch_2_activation_height(settings);
    let tip_age_secs = now.saturating_sub(status.tip_block_time as u64);

    let mut value = serde_json::json!({
        "ok": true,
        "mode": "status-fast",
        "version": env!("CARGO_PKG_VERSION"),
        "status_source": source_name,
        "network": status.network,
        "storage_engine": status.storage_engine,
        "storage_generation": status.storage_generation,
        "state_revision": status.state_revision,
        "primary_state_bytes": status.primary_state_bytes,
        "journal_bytes": status.journal_bytes,
        "mempool_tx_count": status.mempool_tx_count,
        "mempool_digest": status.mempool_digest.to_string(),
        "recent_blocks": status.recent_blocks,
        "chain_file_exists": paths.chain_file.exists(),
        "fast_storage_exists": paths.fast_storage_exists(),
        "chain_file_bytes": status.chain_file_bytes,
        "height": status.height,
        "tip_hash": status.tip_hash.to_string(),
        "tip_block_version": status.tip_block_version,
        "tip_block_time": status.tip_block_time,
        "tip_age_secs": tip_age_secs,
        "tip_tx_count": status.tip_tx_count,
        "next_height": next_height,
        "next_block_expected_version": expected_block_version(settings, next_height),
        "daa_v3_active_next_block": daa_v3_active(settings, next_height),
        "protocol_epoch_2_activation_height": epoch_height,
        "protocol_epoch_2_active_next_block": protocol_epoch_2_active(settings, next_height),
        "post_activation_block_version": PROTOCOL_EPOCH_2_BLOCK_VERSION,
            "hf133_asert_mtp": settings.network.name == "mainnet",
            "daa_v3_activation_height": if settings.network.name == "mainnet" { Some(MAINNET_DAA_V3_ACTIVATION_HEIGHT) } else { None },
            "daa_v3_half_life_secs": DAA_V3_HALF_LIFE_SECS,
            "protocol_epoch_3_block_version": PROTOCOL_EPOCH_3_BLOCK_VERSION,
        "hf120_protocol_epoch_2_unchanged": epoch_height == MAINNET_PROTOCOL_EPOCH_2_ACTIVATION_HEIGHT || settings.network.name != "mainnet",
        "hf121_status_fast": true,
        "hf121_r2_bounded_memory": true,
        "hf123_fast_chain_engine": true,
        "hf123_single_canonical_owner": live_chain_arc(settings).is_some(),
        "hf125_reliable_block_delivery": true,
        "hf125_fork_safe_publication": true,
        "hf126_equal_height_recovery": true,
        "hf126_equal_height_ties_mineable": true,
        "hf127_reliable_transaction_delivery": true,
        "hf127_tx_submit_reserve_lane": true,
        "hf127_low_latency_propagation": true,
        "hf127_full_power_mining_controls": true,
        "hf128_live_mining_power_application": true,
        "hf128_pool_liveness_compatibility": true,
        "hf128_bounded_chain_sync": true,
        "hf128_seed_identity_dedupe": true,
        "hf128_self_alias_quarantine": true,
        "hf128_atomic_explorer_snapshot": true,
        "hf128_updater_recovery": true,
        "hf129_post_commit_live_first": true,
        "hf129_detached_legacy_export": true,
        "hf129_priority_sync_writer": true,
        "hf129_typed_sync_outcomes": true,
        "hf129_stale_http_tip_rejected": true,
        "hf129_monotonic_gui_snapshots": true,
        "hf129_typed_mining_resume": true,
        "hf129_explorer_latest_wins": true,
        "hf129_fce_only_snapshot_publisher": true,
        "generated_at_unix": now,
        "status_generated_at_unix": status.generated_at_unix,
        "warning": "status-fast is an operational liveness view, not full consensus replay validation; use validate/preflight outside hot deploy paths"
    });

    if include_local_paths {
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "data_dir".to_string(),
                serde_json::Value::String(paths.data_dir.display().to_string()),
            );
            obj.insert(
                "chain_file".to_string(),
                serde_json::Value::String(paths.chain_file.display().to_string()),
            );
            obj.insert(
                "chain_status_file".to_string(),
                serde_json::Value::String(paths.chain_status_file.display().to_string()),
            );
            obj.insert(
                "fast_storage_dir".to_string(),
                serde_json::Value::String(paths.fast_storage_dir.display().to_string()),
            );
            obj.insert(
                "fast_pointer_file".to_string(),
                serde_json::Value::String(paths.fast_pointer_file.display().to_string()),
            );
        }
    }

    Ok(value)
}

fn cmd_storage_stats(settings: &Settings) -> Result<()> {
    let stats = fast_storage_stats(settings)?;
    println!("{}", serde_json::to_string_pretty(&stats)?);
    Ok(())
}

fn cmd_export_chain_json(settings: &Settings, output: Option<&str>) -> Result<()> {
    let paths = NodePaths::from_settings(settings);
    let target = output
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| paths.data_dir.join("chain-export.json"));
    let report = export_chain_json_report(settings, &target)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "ok": true,
            "network": settings.network.name,
            "height": report.height,
            "tip_hash": report.tip_hash.to_string(),
            "bytes": report.bytes,
            "output": target.display().to_string(),
            "source": report.source,
            "storage_engine": report.storage_engine,
            "generation": report.generation,
            "state_revision": report.state_revision,
            "committed_at_unix": report.committed_at_unix,
            "recovered_from_previous": report.recovered_from_previous,
        }))?
    );
    Ok(())
}

fn cmd_info(settings: &Settings) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let spendable = wallet.balance_atoms(&chain, settings, false)?;
    let total = wallet.balance_atoms(&chain, settings, true)?;
    let wallet_total_jin = wallet.jin_balance_units(&chain, settings).unwrap_or(0);
    let qub_jin_state = qub_jin_infusion_state(settings, &chain).ok();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "chain": settings.network.name,
            "height": chain.height(),
            "bestblockhash": chain.tip_hash().to_string(),
            "mempooltx": chain.mempool.len(),
            "wallet_spendable_qub": Amount::from_atoms(spendable)?.to_string(),
            "wallet_immature_qub": Amount::from_atoms(total.saturating_sub(spendable))?.to_string(),
            "wallet_total_qub": Amount::from_atoms(total)?.to_string(),
            "wallet_total_jin": format_jin_amount(wallet_total_jin),
            "jin_enabled": settings.jin.enabled && settings.features.jin_native_coin_enabled,
            "jin_activation_height": settings.jin.activation_height,
            "jin_conversion_activation_height": settings.jin.conversion_activation_height,
            "jin_protocol_address": settings.jin.protocol_address,
            "qub_jin_infusion_activation_height": qub_jin_infusion_activation_height(settings),
            "qub_jin_sale_reserve_lock_height": qub_jin_sale_reserve_lock_height(settings),
            "protocol_epoch_2_activation_height": protocol_epoch_2_activation_height(settings),
            "protocol_epoch_2_active_next_block": protocol_epoch_2_active(settings, chain.height() + 1),
            "next_block_expected_version": expected_block_version(settings, chain.height() + 1),
            "qub_jin_infusion_active": qub_jin_infusion_active(settings, chain.height() + 1),
            "qub_jin_infusion": qub_jin_state.as_ref().map(|st| serde_json::json!({
                "melted_qub": Amount::from_atoms(st.melted_qub_atoms).map(|a| a.to_string()).unwrap_or_else(|_| st.melted_qub_atoms.to_string()),
                "true_max_qub": Amount::from_atoms(st.true_max_qub_atoms).map(|a| a.to_string()).unwrap_or_else(|_| st.true_max_qub_atoms.to_string()),
                "lifetime_infused_jin": format_jin_amount(st.lifetime_infused_jin_units),
                "active_infused_jin": format_jin_amount(st.active_infused_jin_units),
                "jin_per_qub": format_jin_amount(st.units_per_qub_atom.saturating_mul(ATOMS_PER_QUB as u128)),
                "units_per_qub_atom": st.units_per_qub_atom.to_string(),
            })),
            "feature_notice": v1_feature_notice(settings),
            "qns_enabled": settings.qns.enabled,
            "qns_activation_height": settings.qns.activation_height,
            "qns_miner_split_activation_height": settings.qns.miner_split_activation_height,
            "qns_protocol_name": settings.qns.protocol_name,
            "qns_protocol_address": settings.qns.protocol_address,
            "pools_enabled": settings.features.pooled_mining_enabled && settings.pools.enabled,
            "pools_activation_height": settings.pools.activation_height,
            "pools_protocol_name": settings.pools.protocol_name,
            "pools_protocol_address": settings.pools.protocol_address,
            "pools_count": pools_registry_from_blocks(settings, &chain.blocks).map(|m| m.len()).unwrap_or(0),
            "library_enabled": settings.library.enabled,
            "library_activation_height": library_activation_height(settings),
            "library_posts_count": library_state_from_blocks(settings, &chain.blocks).map(|s| s.posts.iter().filter(|p| !p.deleted).count()).unwrap_or(0),
            "verified_governance_enabled": settings.verified_governance.enabled,
            "verified_governance_activation_height": settings.verified_governance.activation_height,
            "verified_governance_active": verified_governance_active(settings, chain.height() + 1),
            "verified_wallets_count": verified_governance_state_from_blocks(settings, &chain.blocks).map(|s| s.wallets.len()).unwrap_or(0),
            "verified_pools_count": verified_governance_state_from_blocks(settings, &chain.blocks).map(|s| s.pools.len()).unwrap_or(0),
            "report_cases_count": verified_governance_state_from_blocks(settings, &chain.blocks).map(|s| s.reports.len()).unwrap_or(0),
            "moderators_count": verified_governance_state_from_blocks(settings, &chain.blocks).map(|s| s.moderators.values().filter(|m| m.status == VerifiedStatus::Active).count()).unwrap_or(0)
        }))?
    );
    Ok(())
}
fn cmd_wallet_new(settings: &Settings) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    let mut wallet = load_or_init_wallet(settings)?;
    let key = wallet.create_key(settings, "default", chain.height())?;
    save_wallet(settings, &wallet)?;
    println!("address: {}", key.address);
    println!("public_key: {}", key.public_key_hex);
    eprintln!("Private key stored locally; it is never printed. Create a fresh encrypted wallet backup.");
    Ok(())
}
fn cmd_wallet_list(settings: &Settings) -> Result<()> {
    let wallet = load_or_init_wallet(settings)?;
    for (idx, key) in wallet.keys.iter().enumerate() {
        let mark = if Some(idx) == wallet.default_index {
            "*"
        } else {
            " "
        };
        println!(
            "{mark} {} label={} created_height={}",
            key.address, key.label, key.created_height
        );
    }
    if wallet.keys.is_empty() {
        println!("wallet empty; run wallet-new");
    }
    Ok(())
}
fn cmd_balance(settings: &Settings) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let spendable = wallet.balance_atoms(&chain, settings, false)?;
    let total = wallet.balance_atoms(&chain, settings, true)?;
    println!("spendable: {} QUB", Amount::from_atoms(spendable)?);
    println!(
        "immature:  {} QUB",
        Amount::from_atoms(total.saturating_sub(spendable))?
    );
    println!("total:     {} QUB", Amount::from_atoms(total)?);
    if let Some(addr) = wallet.default_address() {
        println!(
            "jin:       {} JIN",
            format_jin_amount(jin_balance_units_for_address(settings, &chain, addr)?)
        );
    }
    Ok(())
}

fn cmd_jin_sale_list(settings: &Settings) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    let listings = jin_sale_listings(settings, &chain)?;
    let offered_units = listings.iter().map(|l| l.total_units).sum::<u128>();
    let remaining_units = listings.iter().map(|l| l.remaining_units).sum::<u128>();
    let reserved_batches = jin_swap_sale_batch_count(settings)?.saturating_sub(listings.len() as u32);
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "active": jin_swap_active(settings, chain.height() + 1),
            "activation_height": jin_swap_activation_height(settings),
            "height": chain.height(),
            "purchase_height": chain.height().saturating_add(1),
            "offered_jin": format_jin_amount(offered_units),
            "remaining_jin": format_jin_amount(remaining_units),
            "reserved_batches": reserved_batches,
            "reserved_jin": format_jin_amount(jin_swap_sale_total_units(settings)?.saturating_sub(offered_units)),
            "listings": listings.into_iter().map(|l| serde_json::json!({
                "listing_id": l.listing_id,
                "price_qub_per_jin": Amount::from_atoms(l.price_atoms_per_jin).map(|a| a.to_string()).unwrap_or_else(|_| l.price_atoms_per_jin.to_string()),
                "total_jin": format_jin_amount(l.total_units),
                "sold_jin": format_jin_amount(l.sold_units),
                "remaining_jin": format_jin_amount(l.remaining_units),
            })).collect::<Vec<_>>()
        }))?
    );
    Ok(())
}

fn cmd_buy_jin(settings: &Settings, listing_id_s: &str, amount: &str, fee: &str) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let listing_id = listing_id_s.trim().parse::<u32>()?;
    let units = parse_jin_amount(amount.trim())?;
    let tx = wallet.create_jin_public_sale_buy_transaction(
        &chain,
        settings,
        listing_id,
        units,
        Amount::from_str(fee.trim())?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed = hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-buy-jin")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "txid": txid.to_string(),
            "listing_id": listing_id,
            "amount_jin": format_jin_amount(units),
            "acknowledged_by_peers": relayed,
            "relayed_to_peers": relayed,
            "local_mempooltx": chain.mempool.len()
        }))?
    );
    Ok(())
}

fn cmd_qub_jin_infusion(settings: &Settings) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    let st = qub_jin_infusion_state(settings, &chain)?;
    let per_qub_units = st.units_per_qub_atom.saturating_mul(ATOMS_PER_QUB as u128);
    let min_step_units = qub_jin_infusion_minimum_step_units(settings, &chain)
        .unwrap_or(st.true_max_qub_atoms as u128);
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "height": chain.height(),
            "activation_height": qub_jin_infusion_activation_height(settings),
            "sale_reserve_lock_height": qub_jin_sale_reserve_lock_height(settings),
            "active_next_block": qub_jin_infusion_active(settings, chain.height() + 1),
            "bootstrap_jin": format_jin_amount(st.bootstrap_units),
            "reserved_sale_batches": QUB_JIN_RESERVED_SALE_BATCHES,
            "melted_qub_atoms": st.melted_qub_atoms,
            "melted_qub": Amount::from_atoms(st.melted_qub_atoms)?.to_string(),
            "true_max_qub_atoms": st.true_max_qub_atoms,
            "true_max_qub": Amount::from_atoms(st.true_max_qub_atoms)?.to_string(),
            "lifetime_infused_jin_units": st.lifetime_infused_jin_units.to_string(),
            "lifetime_infused_jin": format_jin_amount(st.lifetime_infused_jin_units),
            "active_infused_jin_units": st.active_infused_jin_units.to_string(),
            "active_infused_jin": format_jin_amount(st.active_infused_jin_units),
            "units_per_qub_atom": st.units_per_qub_atom.to_string(),
            "jin_per_qub": format!("{} JIN/QUB", format_jin_amount(per_qub_units)),
            "minimum_infuse_step_jin_units": min_step_units.to_string(),
            "minimum_infuse_step_jin": format_jin_amount(min_step_units),
        }))?
    );
    Ok(())
}

fn cmd_infuse_jin_qub(settings: &Settings, amount: &str, fee: &str) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let units = parse_jin_amount(amount.trim())?;
    let tx = wallet.create_qub_jin_infuse_transaction(
        &chain,
        settings,
        units,
        Amount::from_str(fee.trim())?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed =
        hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-infuse-jin-qub")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "txid": txid.to_string(),
            "amount_jin": format_jin_amount(units),
            "acknowledged_by_peers": relayed,
            "relayed_to_peers": relayed,
            "local_mempooltx": chain.mempool.len()
        }))?
    );
    Ok(())
}

fn cmd_melt_qub_jin(
    settings: &Settings,
    amount: &str,
    fee: &str,
    min_jin: Option<&str>,
) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let qub_amount = Amount::from_str(amount.trim())?;
    let expected = qub_jin_melt_payout_units_for_atoms(settings, &chain, qub_amount.atoms())?;
    let min_units = match min_jin {
        Some(v) => parse_jin_amount(v.trim())?,
        None => expected,
    };
    let tx = wallet.create_qub_melt_for_jin_transaction(
        &chain,
        settings,
        qub_amount,
        Amount::from_str(fee.trim())?,
        min_units,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed = hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-melt-qub-jin")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "txid": txid.to_string(),
            "melt_qub": qub_amount.to_string(),
            "expected_jin": format_jin_amount(expected),
            "min_jin": format_jin_amount(min_units),
            "acknowledged_by_peers": relayed,
            "relayed_to_peers": relayed,
            "local_mempooltx": chain.mempool.len()
        }))?
    );
    Ok(())
}

fn cmd_jin_balance(settings: &Settings, address: Option<&str>) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let addr = address
        .map(str::to_string)
        .or_else(|| wallet.default_address().map(str::to_string))
        .context("usage: jin-balance [address]")?;
    Address::parse_with_prefix(&addr, &settings.network.address_prefix)?;
    let units = jin_balance_units_for_address(settings, &chain, &addr)?;
    println!("address: {addr}");
    println!("jin_units: {units}");
    println!("jin: {} JIN", format_jin_amount(units));
    Ok(())
}

fn cmd_mempool(settings: &Settings) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    println!("mempooltx: {}", chain.mempool.len());
    for tx in chain.mempool.iter() {
        println!("{}", tx.txid());
    }
    Ok(())
}
fn cmd_relay_mempool(settings: &Settings) -> Result<()> {
    let mut chain = load_or_init_chain(settings)?;
    if let Ok(report) = reconcile_pending_txs(settings, &mut chain) {
        if report.reaccepted > 0 {
            save_chain(settings, &chain)?;
        }
    }
    let txs = chain.mempool.len();
    // HF127/v1.8.3: ordinary wallet/protocol transactions use explicit
    // acknowledgement-based delivery. Keep one legacy fair-batch fanout for
    // pool shares and older peers, but report it as socket-write compatibility
    // traffic rather than peer acceptance.
    let reliable_reports = p2p::relay_pending_txs_now(settings)?;
    let reliable_attempted = reliable_reports.len();
    let reliable_delivered = reliable_reports
        .iter()
        .filter(|report| report.delivered())
        .count();
    let acknowledged = reliable_reports
        .iter()
        .map(|report| report.acknowledged())
        .sum::<usize>();
    let legacy_batch_writes = p2p::rebroadcast_local_mempool(settings, 512)?;
    println!("mempooltx: {txs}");
    println!("reliable_pending_attempted: {reliable_attempted}");
    println!("reliable_pending_delivered: {reliable_delivered}");
    println!("acknowledged_by_peers: {acknowledged}");
    println!("legacy_batch_tx_peer_writes: {legacy_batch_writes}");
    if txs > 0 && reliable_delivered == 0 && legacy_batch_writes == 0 {
        eprintln!("WARNING: no acknowledgement or compatibility relay write succeeded; the durable HF127 delivery worker will keep retrying ordinary transactions.");
    }
    Ok(())
}

fn hf117_remember_and_relay_cli_tx(
    settings: &Settings,
    chain: &ChainState,
    tx: &Transaction,
    _txid: Hash256,
    label: &str,
) -> Result<usize> {
    // HF127/v1.8.3: remember the exact raw transaction before any network
    // attempt, then report only explicit accepted/already-known/confirmed
    // acknowledgements. Legacy socket writes remain compatibility attempts but
    // are never presented as confirmed network delivery.
    if is_pool_share_transaction(tx) {
        return Ok(p2p::broadcast_tx_limited(settings, tx, 8, 850).unwrap_or(0));
    }
    // Do not claim reliable delivery unless the exact raw transaction is first
    // durable in the wallet outbox. A corrupt/unwritable outbox is a hard error,
    // not a warning that may silently strand the payment after process exit.
    remember_pending_tx(settings, chain, tx, label)
        .context("could not persist the reliable transaction outbox")?;
    match p2p::broadcast_tx_confirmed(settings, tx) {
        Ok(report) => {
            if report.delivered() {
                eprintln!("HF127 transaction delivery acknowledged: {}", report.summary());
            } else {
                eprintln!("HF127 transaction delivery pending automatic retry: {}", report.summary());
            }
            Ok(report.acknowledged())
        }
        Err(err) => {
            eprintln!("HF127 transaction delivery attempt failed; durable retry remains active: {err:#}");
            Ok(0)
        }
    }
}

fn cmd_send(settings: &Settings, to: &str, amount: &str, fee: &str) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let to = resolve_address_or_qns(settings, &chain, to)?;
    let tx = wallet.create_signed_transaction(
        &chain,
        settings,
        &to,
        Amount::from_str(amount)?,
        Amount::from_str(fee)?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed = hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-send-qub")?;
    save_chain(settings, &chain)?;
    println!("txid: {txid}");
    println!("local_mempooltx: {}", chain.mempool.len());
    println!("acknowledged_by_peers: {relayed}");
    println!("relayed_to_peers: {relayed}");
    if relayed == 0 {
        eprintln!("WARNING: no explicit peer acknowledgement yet; the durable HF127 delivery worker will retry automatically.");
    }
    Ok(())
}
fn cmd_send_jin(
    settings: &Settings,
    to: &str,
    amount: &str,
    fee: &str,
    fee_asset: &str,
) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let to = resolve_address_or_qns(settings, &chain, to)?;
    let fee_asset = fee_asset.trim().to_ascii_uppercase();
    let amount_units = parse_jin_amount(amount)?;
    let (qub_fee, jin_fee_units) = if fee_asset == "QUB" {
        (Amount::from_str(fee)?, 0u128)
    } else {
        (Amount::from_atoms(0)?, parse_jin_amount(fee)?)
    };
    let tx = wallet.create_jin_transfer_transaction(
        &chain,
        settings,
        &to,
        amount_units,
        qub_fee,
        jin_fee_units,
        &fee_asset,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed = hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-send-jin")?;
    save_chain(settings, &chain)?;
    println!("txid: {txid}");
    println!("asset: JIN");
    println!("amount_jin: {}", format_jin_amount(amount_units));
    println!("fee_asset: {fee_asset}");
    println!("local_mempooltx: {}", chain.mempool.len());
    println!("acknowledged_by_peers: {relayed}");
    println!("relayed_to_peers: {relayed}");
    Ok(())
}

fn parse_multi_entries(
    settings: &Settings,
    chain: &ChainState,
    entries: &str,
    asset: &str,
) -> Result<Vec<(Address, String)>> {
    let mut out = Vec::new();
    for raw in entries.split(',') {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let Some((to, amount)) = raw.split_once(':') else {
            bail!("multi-send entry must be address_or_qns:amount");
        };
        let addr = resolve_address_or_qns(settings, chain, to.trim())?;
        out.push((addr, amount.trim().to_string()));
    }
    if out.is_empty() {
        bail!("multi-send needs at least one entry");
    }
    if out.len() > MAX_SEND_ENTRIES_PER_TX {
        bail!(
            "multi-send supports at most {} entries",
            MAX_SEND_ENTRIES_PER_TX
        );
    }
    if asset != "QUB" && asset != "JIN" {
        bail!("asset must be QUB or JIN");
    }
    Ok(out)
}

fn cmd_send_multi(
    settings: &Settings,
    asset: &str,
    entries: &str,
    fee: &str,
    fee_asset: &str,
) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let asset = asset.trim().to_ascii_uppercase();
    let parsed = parse_multi_entries(settings, &chain, entries, &asset)?;
    let tx = if asset == "JIN" {
        let payments = parsed
            .iter()
            .map(|(a, amt)| parse_jin_amount(amt).map(|u| (a.clone(), u)))
            .collect::<Result<Vec<_>>>()?;
        let fee_asset = fee_asset.trim().to_ascii_uppercase();
        let (qub_fee, jin_fee_units) = if fee_asset == "QUB" {
            (Amount::from_str(fee)?, 0u128)
        } else {
            (Amount::from_atoms(0)?, parse_jin_amount(fee)?)
        };
        wallet.create_jin_multi_transfer_transaction(
            &chain,
            settings,
            &payments,
            qub_fee,
            jin_fee_units,
            &fee_asset,
        )?
    } else {
        let payments = parsed
            .iter()
            .map(|(a, amt)| Amount::from_str(amt).map(|q| (a.clone(), q)))
            .collect::<Result<Vec<_>>>()?;
        wallet.create_multi_signed_transaction(
            &chain,
            settings,
            &payments,
            Amount::from_str(fee)?,
        )?
    };
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let label = if asset == "JIN" {
        "cli-multi-send-jin"
    } else {
        "cli-multi-send-qub"
    };
    let relayed = hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, label)?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "txid": txid.to_string(),
            "asset": asset,
            "entries": parsed.len(),
            "acknowledged_by_peers": relayed,
            "relayed_to_peers": relayed,
            "local_mempooltx": chain.mempool.len()
        }))?
    );
    Ok(())
}

fn generate_blast_code() -> String {
    let secret = generate_secret_key();
    format!("b{}", secret_key_to_hex(&secret))
}

fn cmd_blast_create(
    settings: &Settings,
    total: &str,
    per_claim: &str,
    max_claims_s: &str,
    code_opt: Option<&str>,
    fee: &str,
) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let code = code_opt
        .map(str::to_string)
        .unwrap_or_else(generate_blast_code);
    let max_claims = max_claims_s.parse::<u32>()?;
    let tx = wallet.create_blast_create_transaction_qub(
        &chain,
        settings,
        Amount::from_str(total)?,
        Amount::from_str(per_claim)?,
        max_claims,
        &code,
        Amount::from_str(fee)?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed =
        hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-blast-create-qub")?;
    save_chain(settings, &chain)?;
    let claim_code = make_blast_code_payload(txid, 0, &code)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "txid": txid.to_string(),
            "blast_vault_outpoint": format!("{}:0", txid),
            "private_code": code,
            "claim_code": claim_code,
            "qr_payload": claim_code,
            "asset": "QUB",
            "total_qub": total,
            "per_claim_qub": per_claim,
            "max_claims": max_claims,
            "warning": "Blast code is private until first on-chain claim. For public campaigns, generate separate one-time codes; a single public code can be copied after first claim.",
            "acknowledged_by_peers": relayed,
            "relayed_to_peers": relayed,
            "local_mempooltx": chain.mempool.len()
        }))?
    );
    Ok(())
}

fn cmd_blast_claim(settings: &Settings, claim_code: &str, claimant: Option<&str>) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let claimant = match claimant {
        Some(s) => Some(resolve_address_or_qns(settings, &chain, s)?),
        None => None,
    };
    let tx = wallet.create_blast_claim_transaction_qub(
        &chain,
        settings,
        claim_code,
        claimant.as_ref(),
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed =
        hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-blast-claim-qub")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "txid": txid.to_string(),
            "asset": "QUB",
            "acknowledged_by_peers": relayed,
            "relayed_to_peers": relayed,
            "local_mempooltx": chain.mempool.len()
        }))?
    );
    Ok(())
}

fn cmd_library_list(settings: &Settings) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    let state = library_state_from_blocks(settings, &chain.blocks)?;
    let posts = state
        .posts
        .into_iter()
        .filter(|p| !p.deleted)
        .collect::<Vec<_>>();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "activation_height": library_activation_height(settings),
            "active": library_active(settings, chain.height() + 1),
            "posts": posts
        }))?
    );
    Ok(())
}

fn cmd_library_read(settings: &Settings, post_id: &str) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    let state = library_state_from_blocks(settings, &chain.blocks)?;
    let post = state
        .posts
        .iter()
        .find(|p| p.id == post_id && !p.deleted)
        .context("post not found")?;
    let comments = state
        .comments
        .iter()
        .filter(|c| c.post_id == post.id && !c.deleted)
        .cloned()
        .collect::<Vec<_>>();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({"post": post, "comments": comments}))?
    );
    Ok(())
}

fn cmd_library_create(
    settings: &Settings,
    title: &str,
    category: &str,
    body: &str,
    fee: &str,
) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let price_atoms = library_post_price_atoms(settings, title, category, body)?;
    let tx = wallet.create_library_post_transaction(
        &chain,
        settings,
        title,
        category,
        body,
        Amount::from_str(fee)?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed =
        hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-library-create")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"txid": txid.to_string(), "post_id": txid.to_string(), "protocol_fee_to_miner_atoms": price_atoms, "protocol_fee_to_miner_qub": Amount::from_atoms(price_atoms)?.to_string(), "acknowledged_by_peers": relayed, "relayed_to_peers": relayed, "local_mempooltx": chain.mempool.len()})
        )?
    );
    Ok(())
}

fn cmd_library_comment(
    settings: &Settings,
    post_id: &str,
    body: &str,
    parent: Option<&str>,
    fee: &str,
) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let parent = parent.and_then(|p| {
        if p.trim().is_empty() || p.trim() == "-" {
            None
        } else {
            Some(p.trim())
        }
    });
    let tx = wallet.create_library_comment_transaction(
        &chain,
        settings,
        post_id,
        parent,
        body,
        Amount::from_str(fee)?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed =
        hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-library-comment")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"txid": txid.to_string(), "comment_id": txid.to_string(), "acknowledged_by_peers": relayed, "relayed_to_peers": relayed, "local_mempooltx": chain.mempool.len()})
        )?
    );
    Ok(())
}

fn cmd_library_vote(
    settings: &Settings,
    kind: &str,
    target_id: &str,
    vote: &str,
    fee: &str,
) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let vote = vote.trim().eq_ignore_ascii_case("up") || vote.trim() == "+";
    let tx = wallet.create_library_vote_transaction(
        &chain,
        settings,
        kind,
        target_id,
        vote,
        Amount::from_str(fee)?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed =
        hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-library-action")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"txid": txid.to_string(), "acknowledged_by_peers": relayed, "relayed_to_peers": relayed, "local_mempooltx": chain.mempool.len()})
        )?
    );
    Ok(())
}

fn cmd_library_edit(
    settings: &Settings,
    kind: &str,
    target_id: &str,
    title: &str,
    category: &str,
    body: &str,
    fee: &str,
) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let tx = wallet.create_library_edit_transaction(
        &chain,
        settings,
        kind,
        target_id,
        title,
        category,
        body,
        Amount::from_str(fee)?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed = hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-library-edit")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"txid": txid.to_string(), "acknowledged_by_peers": relayed, "relayed_to_peers": relayed, "local_mempooltx": chain.mempool.len()})
        )?
    );
    Ok(())
}

fn cmd_library_delete(settings: &Settings, kind: &str, target_id: &str, fee: &str) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let tx = wallet.create_library_delete_transaction(
        &chain,
        settings,
        kind,
        target_id,
        Amount::from_str(fee)?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed =
        hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-library-delete")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"txid": txid.to_string(), "acknowledged_by_peers": relayed, "relayed_to_peers": relayed, "local_mempooltx": chain.mempool.len(), "note": "Library delete is a consensus tombstone; historical chain bytes remain immutable."})
        )?
    );
    Ok(())
}

fn cmd_convert_jin_token(
    settings: &Settings,
    matrix_address: &str,
    amount: &str,
    fee: &str,
    fee_asset: &str,
) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let fee_asset = fee_asset.trim().to_ascii_uppercase();
    let amount_units = parse_jin_amount(amount)?;
    let (qub_fee, jin_fee_units) = if fee_asset == "QUB" {
        (Amount::from_str(fee)?, 0u128)
    } else {
        (Amount::from_atoms(0)?, parse_jin_amount(fee)?)
    };
    let tx = wallet.create_jin_token_conversion_transaction(
        &chain,
        settings,
        matrix_address,
        amount_units,
        qub_fee,
        jin_fee_units,
        &fee_asset,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed =
        hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-convert-jin-token")?;
    save_chain(settings, &chain)?;
    println!("txid: {txid}");
    println!("type: JIN Coin -> JIN Token conversion");
    println!("matrix_address: {matrix_address}");
    println!("amount_jin: {}", format_jin_amount(amount_units));
    println!("fee_asset: {fee_asset}");
    println!("local_mempooltx: {}", chain.mempool.len());
    println!("acknowledged_by_peers: {relayed}");
    println!("relayed_to_peers: {relayed}");
    Ok(())
}

fn resolve_address_or_qns(settings: &Settings, chain: &ChainState, input: &str) -> Result<Address> {
    let trimmed = input.trim();
    if trimmed.to_ascii_lowercase().ends_with(".qub") {
        let rec = qns_resolve(settings, chain, trimmed)?
            .with_context(|| format!("QNS name not found: {trimmed}"))?;
        return Address::parse_with_prefix(&rec.address, &settings.network.address_prefix);
    }
    Address::parse_with_prefix(trimmed, &settings.network.address_prefix)
}

fn cmd_qns_resolve(settings: &Settings, name: &str) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    match qns_resolve(settings, &chain, name)? {
        Some(rec) => println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({"found": true, "name": rec.name, "address": rec.address, "height": rec.height, "txid": rec.txid.to_string(), "price_qub": Amount::from_atoms(rec.price_atoms)?.to_string()})
            )?
        ),
        None => println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({"found": false, "name": normalize_qns_name(name, settings.qns.max_label_chars)?})
            )?
        ),
    }
    Ok(())
}

fn cmd_qns_price(settings: &Settings, name: &str) -> Result<()> {
    let name = normalize_qns_name(name, settings.qns.max_label_chars)?;
    let atoms = qns_registration_price_atoms(settings, &name)?;
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"name": name, "price_atoms": atoms, "price_qub": Amount::from_atoms(atoms)?.to_string(), "marker_atoms": settings.qns.marker_output_atoms, "activation_height": settings.qns.activation_height, "protocol_name": settings.qns.protocol_name, "protocol_address": settings.qns.protocol_address})
        )?
    );
    Ok(())
}

fn cmd_qns_list(settings: &Settings, address: Option<&str>) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    let mut rows = qns_registry_from_blocks(settings, &chain.blocks)?
        .into_values()
        .collect::<Vec<_>>();
    if let Some(addr) = address {
        Address::parse_with_prefix(addr, &settings.network.address_prefix)?;
        rows.retain(|r| r.address == addr);
    }
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"network": settings.network.name, "height": chain.height(), "count": rows.len(), "names": rows.iter().map(|r| serde_json::json!({"name": r.name, "address": r.address, "height": r.height, "txid": r.txid.to_string(), "price_qub": Amount::from_atoms(r.price_atoms).map(|a| a.to_string()).unwrap_or_else(|_| r.price_atoms.to_string()) })).collect::<Vec<_>>() })
        )?
    );
    Ok(())
}

fn cmd_qns_register(
    settings: &Settings,
    name: &str,
    target_address: Option<&str>,
    fee: &str,
) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let target = match target_address {
        Some(addr) => Address::parse_with_prefix(addr, &settings.network.address_prefix)?,
        None => Address::parse_with_prefix(
            wallet
                .default_address()
                .context("wallet empty; pass target-address or create a wallet key")?,
            &settings.network.address_prefix,
        )?,
    };
    let normalized = normalize_qns_name(name, settings.qns.max_label_chars)?;
    let price = qns_registration_price_atoms(settings, &normalized)?;
    let tx = wallet.create_qns_registration_transaction(
        &chain,
        settings,
        &normalized,
        &target,
        Amount::from_str(fee)?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed = hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-qns-register")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"txid": txid.to_string(), "name": normalized, "target_address": target.to_string(), "price_qub": Amount::from_atoms(price)?.to_string(), "acknowledged_by_peers": relayed, "relayed_to_peers": relayed, "local_mempooltx": chain.mempool.len()})
        )?
    );
    Ok(())
}

fn cmd_pool_list(settings: &Settings) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    let mut rows = pools_registry_from_blocks(settings, &chain.blocks)?
        .into_values()
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| {
        a.created_height
            .cmp(&b.created_height)
            .then(a.pool_id.to_string().cmp(&b.pool_id.to_string()))
    });
    let pools = rows
        .iter()
        .map(|p| pool_create_summary_json(settings, &chain, p))
        .collect::<Vec<_>>();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "network": settings.network.name,
            "height": chain.height(),
            "pooled_mining_enabled": settings.features.pooled_mining_enabled && settings.pools.enabled,
            "activation_height": settings.pools.activation_height,
            "protocol_name": settings.pools.protocol_name,
            "protocol_address": settings.pools.protocol_address,
            "share_window_blocks": settings.pools.share_window_blocks,
            "share_target_bits": pool_share_target_as_hex(settings).unwrap_or_else(|_| settings.pools.share_target_bits.clone()),
            "count": pools.len(),
            "pools": pools,
        }))?
    );
    Ok(())
}

fn cmd_pool_info(settings: &Settings, pool_id_s: &str) -> Result<()> {
    let chain = load_or_init_chain(settings)?;
    let pool_id = Hash256::from_hex(pool_id_s)?;
    let registry = pools_registry_from_blocks(settings, &chain.blocks)?;
    let pool = registry.get(&pool_id).context("pool not found")?;
    let scores =
        pool_share_scores_from_blocks(settings, &chain.blocks, chain.height() + 1, pool_id);
    let score_rows = {
        let mut rows = scores.into_iter().collect::<Vec<_>>();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        rows.into_iter()
            .map(|(address, score)| serde_json::json!({"address": address, "shares": score}))
            .collect::<Vec<_>>()
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "network": settings.network.name,
            "height": chain.height(),
            "pool": pool_create_summary_json(settings, &chain, pool),
            "scores": score_rows,
            "pplns_window_blocks": settings.pools.share_window_blocks,
            "share_target_bits": pool_share_target_as_hex(settings).unwrap_or_else(|_| settings.pools.share_target_bits.clone()),
        }))?
    );
    Ok(())
}

fn cmd_pool_create(
    settings: &Settings,
    name: &str,
    commission_bps_s: &str,
    capacity_slots_s: &str,
    manager_address: Option<&str>,
    fee: &str,
) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let commission_bps = commission_bps_s.parse::<u16>()?;
    let capacity_slots = capacity_slots_s.parse::<u32>()?;
    let manager = match manager_address {
        Some(addr) => Address::parse_with_prefix(addr, &settings.network.address_prefix)?,
        None => Address::parse_with_prefix(
            wallet
                .default_address()
                .context("wallet empty; pass manager-address or create a wallet key")?,
            &settings.network.address_prefix,
        )?,
    };
    let normalized = normalize_pool_name(
        name,
        settings.pools.max_name_chars,
        settings.pools.max_name_bytes,
    )?;
    let price = pool_create_price_atoms(settings, capacity_slots)?;
    let tx = wallet.create_pool_create_transaction(
        &chain,
        settings,
        &normalized,
        &manager,
        commission_bps,
        capacity_slots,
        Amount::from_str(fee)?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed = hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-pool-create")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "txid": txid.to_string(),
            "pool_id": txid.to_string(),
            "name": normalized,
            "manager_address": manager.to_string(),
            "commission_bps": commission_bps,
            "capacity_slots": capacity_slots,
            "price_atoms": price,
            "price_qub": Amount::from_atoms(price)?.to_string(),
            "protocol_atoms": pool_protocol_share_atoms(price),
            "miner_split_atoms": pool_miner_share_atoms(price),
            "acknowledged_by_peers": relayed,
            "relayed_to_peers": relayed,
            "local_mempooltx": chain.mempool.len(),
        }))?
    );
    Ok(())
}

fn cmd_pool_top_up(
    settings: &Settings,
    pool_id_s: &str,
    extra_slots_s: &str,
    fee: &str,
) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let pool_id = Hash256::from_hex(pool_id_s)?;
    let extra_slots = extra_slots_s.parse::<u32>()?;
    let price = pool_topup_price_atoms(settings, extra_slots)?;
    let tx = wallet.create_pool_topup_transaction(
        &chain,
        settings,
        pool_id,
        extra_slots,
        Amount::from_str(fee)?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed = hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-pool-top-up")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "txid": txid.to_string(),
            "pool_id": pool_id.to_string(),
            "extra_capacity_slots": extra_slots,
            "price_atoms": price,
            "price_qub": Amount::from_atoms(price)?.to_string(),
            "protocol_atoms": pool_protocol_share_atoms(price),
            "miner_split_atoms": pool_miner_share_atoms(price),
            "acknowledged_by_peers": relayed,
            "relayed_to_peers": relayed,
            "local_mempooltx": chain.mempool.len(),
        }))?
    );
    Ok(())
}

fn cmd_pool_set_commission(
    settings: &Settings,
    pool_id_s: &str,
    new_bps_s: &str,
    fee: &str,
) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let pool_id = Hash256::from_hex(pool_id_s)?;
    let new_bps = new_bps_s.parse::<u16>()?;
    let tx = wallet.create_pool_set_commission_transaction(
        &chain,
        settings,
        pool_id,
        new_bps,
        Amount::from_str(fee)?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed =
        hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-pool-set-commission")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "txid": txid.to_string(),
            "pool_id": pool_id.to_string(),
            "new_commission_bps": new_bps,
            "acknowledged_by_peers": relayed,
            "relayed_to_peers": relayed,
            "local_mempooltx": chain.mempool.len(),
        }))?
    );
    Ok(())
}

fn cmd_pool_rename(settings: &Settings, pool_id_s: &str, new_name: &str, fee: &str) -> Result<()> {
    hf127_cli_pre_tx_gate(settings)?;
    let mut chain = load_or_init_chain(settings)?;
    let wallet = load_or_init_wallet(settings)?;
    let pool_id = Hash256::from_hex(pool_id_s)?;
    let normalized = normalize_pool_name(
        new_name,
        settings.pools.max_name_chars,
        settings.pools.max_name_bytes,
    )?;
    let tx = wallet.create_pool_rename_transaction(
        &chain,
        settings,
        pool_id,
        &normalized,
        Amount::from_str(fee)?,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let relayed = hf117_remember_and_relay_cli_tx(settings, &chain, &tx, txid, "cli-pool-rename")?;
    save_chain(settings, &chain)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "txid": txid.to_string(),
            "pool_id": pool_id.to_string(),
            "new_name": normalized,
            "acknowledged_by_peers": relayed,
            "relayed_to_peers": relayed,
            "local_mempooltx": chain.mempool.len(),
        }))?
    );
    Ok(())
}

fn wallet_key_for_pool(
    settings: &Settings,
    wallet: &WalletFile,
    address: Option<&str>,
) -> Result<WalletKey> {
    let target = match address {
        Some(addr) => {
            Address::parse_with_prefix(addr, &settings.network.address_prefix)?.to_string()
        }
        None => wallet
            .default_address()
            .context("wallet empty; create a key with wallet-new or pass miner-address")?
            .to_string(),
    };
    wallet
        .keys
        .iter()
        .find(|k| k.address == target)
        .cloned()
        .with_context(|| format!("wallet does not contain private key for {target}"))
}

fn find_pool_share_nonce(
    settings: &Settings,
    pool_id: Hash256,
    miner_address: &str,
    parent_height: u32,
    parent_hash: Hash256,
    start_nonce: u64,
) -> Result<u64> {
    let mut nonce = start_nonce;
    loop {
        if pool_share_meets_target(
            settings,
            pool_id,
            miner_address,
            parent_height,
            parent_hash,
            nonce,
        )? {
            return Ok(nonce);
        }
        nonce = nonce.wrapping_add(1);
        if nonce == start_nonce {
            bail!("pool share nonce space exhausted");
        }
    }
}

fn create_local_pool_share(
    settings: &Settings,
    chain: &mut ChainState,
    pool_id: Hash256,
    miner_key: &WalletKey,
    start_nonce: u64,
    relay_now: bool,
) -> Result<(Hash256, u64)> {
    let registry = pools_registry_from_blocks(settings, &chain.blocks)?;
    if !registry.contains_key(&pool_id) {
        bail!("unknown pool_id; create/confirm pool first");
    }
    let parent_height = chain.height();
    let parent_hash = chain.tip_hash();
    let nonce = find_pool_share_nonce(
        settings,
        pool_id,
        &miner_key.address,
        parent_height,
        parent_hash,
        start_nonce,
    )?;
    let tx = create_pool_share_transaction(
        settings,
        pool_id,
        miner_key,
        parent_height,
        parent_hash,
        nonce,
    )?;
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    save_chain(settings, chain)?;
    if let Err(err) = p2p::remember_validated_mining_snapshot(settings, chain) {
        eprintln!("validated mining cache refresh deferred: {err:#}");
    }
    // Continuous mining must not wait for the optional share broadcast. The
    // durable mempool and ordinary P2P heartbeat carry it independently.
    if relay_now {
        let _ = hf117_remember_and_relay_cli_tx(settings, chain, &tx, txid, "cli-pool-share")?;
    }
    Ok((txid, nonce))
}

fn cmd_pool_join(settings: &Settings, pool_id_s: &str, miner_address: Option<&str>) -> Result<()> {
    p2p::mining_safety_check(settings)?;
    let mut chain = p2p::load_validated_mining_chain(settings)?;
    let wallet = load_wallet_for_mining(settings)?;
    let pool_id = Hash256::from_hex(pool_id_s)?;
    let key = wallet_key_for_pool(settings, &wallet, miner_address)?;
    let (txid, nonce) = create_local_pool_share(settings, &mut chain, pool_id, &key, 0, true)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "joined_by_share": true,
            "pool_id": pool_id.to_string(),
            "miner_address": key.address.clone(),
            "share_txid": txid.to_string(),
            "share_nonce": nonce,
            "parent_height": chain.height(),
            "note": "First accepted share makes this miner active after the share tx is confirmed in a block.",
            "local_mempooltx": chain.mempool.len(),
        }))?
    );
    Ok(())
}

fn cmd_pool_mine(
    settings: &Settings,
    pool_id_s: &str,
    blocks: u32,
    miner_address: Option<&str>,
) -> Result<()> {
    let pool_id = Hash256::from_hex(pool_id_s)?;
    let mut chain = p2p::load_validated_mining_chain(settings)?;
    let mut wallet = load_wallet_for_mining(settings)?;
    if miner_address.is_none() && wallet.default_key().is_none() {
        let key = wallet.create_key(settings, "pool-miner", chain.height())?;
        println!("created pool miner address: {}", key.address);
        save_wallet(settings, &wallet)?;
    }
    let key = wallet_key_for_pool(settings, &wallet, miner_address)?;
    let mut start_nonce = 0u64;
    for _ in 0..blocks {
        p2p::mining_safety_check(settings).with_context(|| "mining safety check failed")?;
        chain = p2p::load_validated_mining_chain(settings)?;
        match create_local_pool_share(settings, &mut chain, pool_id, &key, start_nonce, false) {
            Ok((share_txid, nonce)) => {
                start_nonce = nonce.wrapping_add(1);
                println!("pool share submitted txid={} nonce={}", share_txid, nonce);
                chain = p2p::load_validated_mining_chain(settings)?;
            }
            Err(err) => eprintln!("pool share warning: {err:#}"),
        }
        {
            p2p::mining_parent_guard(settings, chain.height(), chain.tip_hash())
                .with_context(|| "pool mining candidate parent guard failed")?;
        }
        match mine_next_pool_block(
            &chain,
            settings,
            pool_id,
            MiningOptions::from_settings(settings),
        ) {
            Ok(block) => {
                let candidate_parent_hash = block.header.prev_block_hash;
                let candidate_parent_height = chain.height();
                {
                    p2p::mining_parent_submit_guard(
                        settings,
                        candidate_parent_height,
                        candidate_parent_hash,
                    )
                    .with_context(|| "pool block submit guard failed")?;
                }
                chain = p2p::load_validated_mining_chain(settings)?;
                if chain.height() != candidate_parent_height
                    || chain.tip_hash() != candidate_parent_hash
                {
                    bail!("pool block became stale before submit: local tip is #{} {}, candidate parent was #{} {}", chain.height(), chain.tip_hash(), candidate_parent_height, candidate_parent_hash);
                }
                let relay_block = block.clone();
                let hash = connect_block_persist_atomic(settings, &mut chain, block)?;
                if let Err(err) = p2p::remember_validated_mining_snapshot(settings, &chain) {
                    eprintln!("validated mining cache refresh deferred: {err:#}");
                }
                match p2p::queue_mined_block_relay(settings, &relay_block, chain.height()) {
                    Ok(report) if report.delivered() => {
                        println!("block_delivery: {}", report.summary());
                    }
                    Ok(report) => {
                        println!(
                            "block_delivery_pending: {}; automatic retry is active",
                            report.summary()
                        );
                    }
                    Err(err) => eprintln!(
                        "block accepted locally; relay queue warning: {err:#}; inspect block-relay-status"
                    ),
                }
                println!(
                    "pooled mined height={} hash={} pool_id={}",
                    chain.height(),
                    hash,
                    pool_id
                );
            }
            Err(err) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "pool_id": pool_id.to_string(),
                        "miner_address": key.address.clone(),
                        "pool_block_not_mined": err.to_string(),
                        "note": "HF128 can bootstrap an empty PPLNS window from a valid pending share. Re-run pool-join or pool-mine to submit or refresh a current-parent share; no solo confirmation is required.",
                    }))?
                );
                break;
            }
        }
    }
    p2p::wait_for_block_relay_on_exit();
    Ok(())
}

fn cmd_mine(settings: &Settings, blocks: u32, address: Option<&str>) -> Result<()> {
    let mut chain = p2p::load_validated_mining_chain(settings)?;
    let mut wallet = load_or_init_wallet(settings)?;
    let miner = match address {
        Some(s) => Address::parse_with_prefix(s, &settings.network.address_prefix)?,
        None => {
            if wallet.default_key().is_none() {
                let key = wallet.create_key(settings, "miner", chain.height())?;
                println!("created miner address: {}", key.address);
                save_wallet(settings, &wallet)?;
            }
            Address::parse_with_prefix(
                wallet.default_address().context("wallet empty")?,
                &settings.network.address_prefix,
            )?
        }
    };
    for _ in 0..blocks {
        p2p::mining_safety_check(settings).with_context(|| "mining safety check failed")?;
        chain = p2p::load_validated_mining_chain(settings)?;
        {
            p2p::mining_parent_guard(settings, chain.height(), chain.tip_hash())
                .with_context(|| "mining candidate parent guard failed")?;
        }
        let block = mine_next_block(
            &chain,
            settings,
            &miner,
            MiningOptions::from_settings(settings),
        )?;
        let candidate_parent_hash = block.header.prev_block_hash;
        let candidate_parent_height = chain.height();
        {
            p2p::mining_parent_submit_guard(
                settings,
                candidate_parent_height,
                candidate_parent_hash,
            )
            .with_context(|| "block submit guard failed")?;
        }
        chain = p2p::load_validated_mining_chain(settings)?;
        if chain.height() != candidate_parent_height || chain.tip_hash() != candidate_parent_hash {
            bail!("block became stale before submit: local tip is #{} {}, candidate parent was #{} {}", chain.height(), chain.tip_hash(), candidate_parent_height, candidate_parent_hash);
        }
        let relay_block = block.clone();
        let hash = connect_block_persist_atomic(settings, &mut chain, block)?;
        if let Err(err) = p2p::remember_validated_mining_snapshot(settings, &chain) {
            eprintln!("validated mining cache refresh deferred: {err:#}");
        }
        match p2p::queue_mined_block_relay(settings, &relay_block, chain.height()) {
            Ok(report) if report.delivered() => {
                println!("block_delivery: {}", report.summary());
            }
            Ok(report) => {
                println!(
                    "block_delivery_pending: {}; automatic retry is active",
                    report.summary()
                );
            }
            Err(err) => eprintln!(
                "block accepted locally; relay queue warning: {err:#}; inspect block-relay-status"
            ),
        }
        println!("mined height={} hash={}", chain.height(), hash);
    }
    p2p::wait_for_block_relay_on_exit();
    Ok(())
}
fn cmd_sync(settings: &Settings) -> Result<()> {
    // HF129: one coordinated manual writer owns discovery, suffix/tail repair
    // and full official fallback. Running extra state-changing stages outside
    // that coordinator could overlap the embedded node and made the final typed
    // outcome contradict the actual work.
    let report = p2p::hf90_manual_catchup(settings, 420_000)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn cmd_peers(settings: &Settings) -> Result<()> {
    let status = p2p::peer_status(settings)?;
    let peers = status
        .peers
        .iter()
        .map(|peer| {
            let public_address = peer
                .miner_address
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("Guest");
            serde_json::json!({
                "public_address": public_address,
                "reachable": peer.reachable,
                "height": peer.height,
                "tip_hash": peer.tip_hash,
                "role": peer.role,
                "last_seen_unix": peer.last_seen_unix,
            })
        })
        .collect::<Vec<_>>();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "enabled": status.enabled,
            "known_peers": status.known_peers,
            "reachable_peers": status.reachable_peers,
            "peers": peers,
            "privacy": "peer IPs hidden; use peers-raw only for local operator debugging"
        }))?
    );
    Ok(())
}

fn cmd_peers_raw(settings: &Settings) -> Result<()> {
    let status = p2p::peer_status(settings)?;
    println!("{}", serde_json::to_string_pretty(&status)?);
    Ok(())
}

fn cmd_preflight(settings: &Settings) -> Result<()> {
    let mut ok_all = true;
    let mut checks = Vec::new();

    let chain = load_or_init_chain(settings)?;
    let genesis_hash = genesis_block(settings)?.block_hash().to_string();
    let chain_valid = chain.validate_all(settings).is_ok();
    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "chain_replay_valid",
        chain_valid,
        format!(
            "height={} bestblockhash={}",
            chain.height(),
            chain.tip_hash()
        ),
    );

    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "economics_supply_cap_21m",
        settings.consensus.max_money_atoms == 2_100_000_000_000_000,
        "max_money_atoms must be 21,000,000 QUB".to_string(),
    );
    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "economics_reward_5_qub",
        settings.consensus.initial_subsidy_atoms == 500_000_000,
        "initial subsidy must be 5 QUB".to_string(),
    );
    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "economics_target_spacing_60s",
        settings.consensus.target_spacing_secs == 60,
        "target spacing must be 60 seconds".to_string(),
    );
    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "economics_halving_btc_x10",
        settings.consensus.subsidy_halving_interval == 2_100_000,
        "halving interval must be 2,100,000 blocks".to_string(),
    );
    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "difficulty_adjustment_enabled",
        settings.consensus.difficulty_adjustment_interval > 0
            && settings.consensus.difficulty_max_adjustment_factor >= 2,
        "DAA window/factor are non-zero".to_string(),
    );
    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "qns_enabled",
        settings.qns.enabled,
        format!(
            "QNS enabled={} activation_height={}",
            settings.qns.enabled, settings.qns.activation_height
        ),
    );
    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "qns_max_label_32",
        settings.qns.max_label_chars == 32,
        "QNS max label chars should be 32 for v1.5.1".to_string(),
    );
    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "qns_protocol_name",
        normalize_qns_name(&settings.qns.protocol_name, settings.qns.max_label_chars)
            .ok()
            .as_deref()
            == Some("qns.qub"),
        "reserved first QNS name must be qns.qub".to_string(),
    );
    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "qns_protocol_address_valid",
        Address::parse_with_prefix(
            &settings.qns.protocol_address,
            &settings.network.address_prefix,
        )
        .is_ok(),
        "QNS protocol treasury address must match network prefix".to_string(),
    );
    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "p2p_enabled",
        settings.p2p.enabled,
        "p2p.enabled should be true for testnet/mainnet".to_string(),
    );
    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "p2p_limits_present",
        settings.p2p.max_inbound_peers > 0
            && settings.p2p.max_outbound_peers > 0
            && settings.p2p.max_message_bytes >= 1_048_576,
        "peer/message limits are configured".to_string(),
    );
    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "jin_native_enabled",
        settings.features.jin_native_coin_enabled && settings.jin.enabled,
        format!(
            "JIN native coin enabled at #{}",
            settings.jin.activation_height
        ),
    );
    add_preflight_check(
        &mut checks,
        &mut ok_all,
        "jin_supply_cap_105m",
        parse_jin_units_raw(&settings.jin.total_supply_units)
            .map(|v| v == JIN_TOTAL_SUPPLY_UNITS)
            .unwrap_or(false),
        "JIN supply cap must be exactly 105,000,000 JIN".to_string(),
    );

    if settings.network.name == "mainnet" {
        let seeds = p2p::release_bootnodes(settings);
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_plaintext_wallet_disabled",
            !settings.wallet.plaintext_keys_allowed,
            "mainnet local plaintext key creation must be disabled by default".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_coinbase_maturity",
            settings.consensus.coinbase_maturity >= 100,
            "mainnet coinbase maturity should be at least 100 blocks".to_string(),
        );
        add_preflight_check(&mut checks, &mut ok_all, "mainnet_epoch1_base_block_version_1", settings.consensus.version == PROTOCOL_EPOCH_1_BLOCK_VERSION, "mainnet historical/pre-HF120 block version must remain 1; HF120 upgrades only post-#24000 blocks to version 2".to_string());
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_dns_seeds_present",
            seeds.len() >= 2,
            format!("{} DNS seed domain(s) configured", seeds.len()),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_seeds_not_placeholders",
            !seeds.iter().any(|b| looks_placeholder(b)),
            "seed domains must be final official domains, not placeholders".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_seeds_are_dns_not_raw_ip",
            !seeds.iter().any(|b| bootnode_host_is_raw_ip(b)),
            "publish DNS seed names; do not ship personal/server raw IPs in the public mainnet GUI"
                .to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_seed_domains_official",
            seeds
                .iter()
                .all(|b| bootnode_host(b).ends_with("qubit-coin.io")),
            "official mainnet DNS seed domains must be under qubit-coin.io".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_seed_domains_resolve",
            seeds.iter().all(|b| bootnode_resolves(b)),
            "all mainnet DNS seed domains must resolve before building a public release"
                .to_string(),
        );
        let rpc_secret_ok =
            !settings.rpc.enabled || crate::rpc::resolve_auth_token(settings).is_ok();
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_rpc_off_or_secret",
            rpc_secret_ok,
            "if RPC is enabled, configure exactly one valid inline token or owner-only token file"
                .to_string(),
        );
        let current_height = chain.height();
        let qns_already_active = current_height >= settings.qns.activation_height;
        let qns_safely_ahead = settings.qns.activation_height >= current_height.saturating_add(500);
        let qns_activation_detail = if qns_already_active {
            format!(
                "QNS already active since #{}; current height {}",
                settings.qns.activation_height, current_height
            )
        } else {
            format!(
                "QNS activation #{} should be at least 500 blocks ahead of current height {}",
                settings.qns.activation_height, current_height
            )
        };
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_qns_activation_safe",
            qns_already_active || qns_safely_ahead,
            qns_activation_detail,
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_jin_activation_5555",
            settings.jin.activation_height == 5555,
            "JIN mainnet activation must be #5555".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_qns_miner_split_activation_8305",
            settings.qns.miner_split_activation_height == 8305,
            "QNS miner split mainnet activation must be #8305".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_jin_conversion_activation_8305",
            settings.jin.conversion_activation_height == 8305,
            "JIN conversion mainnet activation must be #8305".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_pools_activation_9999",
            settings.pools.activation_height == 9999
                && settings.features.pooled_mining_enabled
                && settings.pools.enabled,
            "Pools mainnet activation must be #9999 and enabled by consensus override".to_string(),
        );
        add_preflight_check(&mut checks, &mut ok_all, "mainnet_hf133_asert_mtp_parameters",
            MAINNET_DAA_V3_ACTIVATION_HEIGHT == 100_000 && DAA_V3_HALF_LIFE_SECS == 3_600 && DAA_V3_TARGET_SPACING_SECS == 60 && DAA_V3_POW_LIMIT_BITS == 0x1d07ffff && PROTOCOL_EPOCH_3_BLOCK_VERSION == 3,
            format!("HF133 mainnet upgrade at #{}; ASERT-MTP with 1h half-life; block version 3", MAINNET_DAA_V3_ACTIVATION_HEIGHT));
        let checkpoint_ok = chain
            .blocks
            .get(MAINNET_FORK_SAFETY_CHECKPOINT_HEIGHT as usize)
            .map(|b| b.block_hash().to_string() == MAINNET_FORK_SAFETY_CHECKPOINT_HASH)
            .unwrap_or(chain.height() < MAINNET_FORK_SAFETY_CHECKPOINT_HEIGHT);
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_fork_safety_checkpoint_10367",
            checkpoint_ok,
            format!(
                "Mainnet checkpoint #{} must be {}",
                MAINNET_FORK_SAFETY_CHECKPOINT_HEIGHT, MAINNET_FORK_SAFETY_CHECKPOINT_HASH
            ),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_daa_v2_activation_10500",
            MAINNET_DAA_V2_ACTIVATION_HEIGHT == 10500,
            "DAA v2 activates at #10500".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_blast_activation_10600",
            MAINNET_BLAST_ACTIVATION_HEIGHT == 10600,
            "Blast activates at #10600".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_library_activation_10550",
            MAINNET_LIBRARY_ACTIVATION_HEIGHT == 10550
                && settings.library.activation_height == 10550,
            "Library activates at #10550".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_jin_sale_activation_10720",
            MAINNET_JIN_SWAP_ACTIVATION_HEIGHT == 10720
                && settings.jin_swap.activation_height == 10720,
            "JIN public sale activates at #10720".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_qub_jin_infusion_activation_16777",
            MAINNET_QUB_JIN_INFUSION_ACTIVATION_HEIGHT == 16777
                && qub_jin_infusion_activation_height(settings) == 16777,
            "HF116 JIN Coin infusion into QUB activates at #16777".to_string(),
        );
        let epoch2_activation = protocol_epoch_2_activation_height(settings);
        let epoch2_notice_blocks = 1_000u32;
        let epoch2_activation_ok = epoch2_activation == MAINNET_PROTOCOL_EPOCH_2_ACTIVATION_HEIGHT;
        let epoch2_detail = if current_height < epoch2_activation {
            format!("HF120 Protocol Epoch 2 activates at #{}; current #{}; {} block(s) notice remaining; post-activation blocks must use version {}", epoch2_activation, current_height, epoch2_activation.saturating_sub(current_height), PROTOCOL_EPOCH_2_BLOCK_VERSION)
        } else {
            let last = chain
                .blocks
                .last()
                .map(|b| b.header.version)
                .unwrap_or(settings.consensus.version);
            format!("HF120 Protocol Epoch 2 already active since #{}; current #{}; tip block version {}; expected next version {}", epoch2_activation, current_height, last, expected_block_version(settings, current_height.saturating_add(1)))
        };
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_protocol_epoch_2_activation_24000",
            epoch2_activation_ok,
            epoch2_detail.clone(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_protocol_epoch_2_notice_or_active",
            current_height >= epoch2_activation
                || epoch2_activation >= current_height.saturating_add(epoch2_notice_blocks),
            epoch2_detail,
        );
        if current_height >= epoch2_activation {
            let post_epoch_versions_ok = chain
                .blocks
                .iter()
                .enumerate()
                .skip(epoch2_activation as usize)
                .all(|(h, b)| b.header.version == expected_block_version(settings, h as u32));
            add_preflight_check(
                &mut checks,
                &mut ok_all,
                "mainnet_protocol_epoch_2_blocks_versioned",
                post_epoch_versions_ok,
                format!(
                    "historical version {} starts at #{}; HF133 version {} starts at #{}",
                    PROTOCOL_EPOCH_2_BLOCK_VERSION, epoch2_activation, PROTOCOL_EPOCH_3_BLOCK_VERSION, MAINNET_DAA_V3_ACTIVATION_HEIGHT
                ),
            );
        }
        add_preflight_check(&mut checks, &mut ok_all, "mainnet_qub_jin_sale_reserve_lock_16666", MAINNET_QUB_JIN_SALE_RESERVE_LOCK_HEIGHT == 16666 && qub_jin_sale_reserve_lock_height(settings) == 16666, "HF116 locks the final 42 JIN sale batches at #16666 so the #16777 bootstrap reserve cannot be drained".to_string());
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_qub_jin_bootstrap_exact",
            qub_jin_bootstrap_units_per_atom(settings)
                .map(|v| v == 20_000_000_000u128)
                .unwrap_or(false),
            "HF116 bootstrap must be exactly 2 JIN/QUB = 20,000,000,000 JIN units per QUB atom"
                .to_string(),
        );
        let hf116_activation = qub_jin_infusion_activation_height(settings);
        let hf116_activation_detail = if current_height < hf116_activation {
            format!(
                "HF116 activation is {} block(s) ahead: current #{} -> activation #{}",
                hf116_activation.saturating_sub(current_height),
                current_height,
                hf116_activation
            )
        } else {
            format!(
                "HF116 already active or at activation: current #{} activation #{}",
                current_height, hf116_activation
            )
        };
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_qub_jin_infusion_activation_not_missed",
            current_height <= hf116_activation
                || qub_jin_infusion_state(settings, &chain)
                    .map(|st| {
                        st.active
                            && st.lifetime_infused_jin_units >= qub_jin_bootstrap_units(settings)
                    })
                    .unwrap_or(false),
            hf116_activation_detail,
        );
        let bootstrap_reserve = hf131_mainnet_bootstrap_preflight(settings, &chain);
        if !bootstrap_reserve.ok {
            ok_all = false;
        }
        checks.push(serde_json::json!({
            "name": "mainnet_qub_jin_bootstrap_protocol_reserve",
            "ok": bootstrap_reserve.ok,
            "applicable": bootstrap_reserve.applicable,
            "detail": bootstrap_reserve.detail,
        }));
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "mainnet_jin_conversion_disabled_10720",
            MAINNET_JIN_CONVERSION_DISABLE_HEIGHT == 10720,
            "JIN Coin -> Token conversion disabled from #10720 until bridge is live".to_string(),
        );
    } else if settings.network.name == "testnet" {
        let seeds = p2p::release_bootnodes(settings);
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "testnet_dns_seeds_present",
            seeds.len() >= 2,
            format!("{} DNS seed domain(s) configured", seeds.len()),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "testnet_seeds_not_placeholders",
            !seeds.iter().any(|b| looks_placeholder(b)),
            "seed domains must be final official domains, not placeholders".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "testnet_seeds_are_dns_not_raw_ip",
            !seeds.iter().any(|b| bootnode_host_is_raw_ip(b)),
            "publish DNS seed names; do not ship raw IPs in the public testnet GUI".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "testnet_seed_domains_official",
            seeds
                .iter()
                .all(|b| bootnode_host(b).ends_with("qubit-coin.io")),
            "official testnet DNS seed domains must be under qubit-coin.io".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "testnet_seed_domains_resolve",
            seeds.iter().all(|b| bootnode_resolves(b)),
            "all testnet DNS seed domains must resolve before building a public testnet release"
                .to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "testnet_qns_activation_soon",
            settings.qns.activation_height >= 1,
            format!("QNS testnet activation #{}", settings.qns.activation_height),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "testnet_jin_activation_3365",
            settings.jin.activation_height == 3365,
            "JIN testnet activation must be #3365".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "testnet_pools_activation_dynamic",
            settings.pools.activation_height >= 1
                && settings.features.pooled_mining_enabled
                && settings.pools.enabled,
            format!(
                "Pools testnet activation #{}",
                settings.pools.activation_height
            ),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "testnet_daa_v2_activation_3330",
            TESTNET_DAA_V2_ACTIVATION_HEIGHT == 3330,
            "DAA v2 testnet activation #3330".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "testnet_blast_activation_3420",
            TESTNET_BLAST_ACTIVATION_HEIGHT == 3420,
            "Blast testnet activation #3420".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "testnet_library_activation_3440",
            TESTNET_LIBRARY_ACTIVATION_HEIGHT == 3440 && settings.library.activation_height == 3440,
            "Library testnet activation #3440".to_string(),
        );
        add_preflight_check(
            &mut checks,
            &mut ok_all,
            "testnet_jin_sale_activation_3520",
            TESTNET_JIN_SWAP_ACTIVATION_HEIGHT == 3520
                && settings.jin_swap.activation_height == 3520,
            "JIN public sale testnet activation #3520".to_string(),
        );
    }

    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "network": settings.network.name,
            "ok": ok_all,
            "height": chain.height(),
            "bestblockhash": chain.tip_hash().to_string(),
            "genesis_hash": genesis_hash,
            "checks": checks
        }))?
    );

    if !ok_all {
        bail!("preflight failed; fix failed checks before public launch");
    }
    Ok(())
}

// This is a CLI diagnostic only. The ledger and infusion replay below remain
// the consensus implementations; no synthetic reserve is created at genesis.
struct Hf131BootstrapPreflight {
    ok: bool,
    applicable: bool,
    detail: String,
}

fn hf131_mainnet_bootstrap_preflight(
    settings: &Settings,
    chain: &ChainState,
) -> Hf131BootstrapPreflight {
    hf131_bootstrap_reserve_preflight(
        chain.height(),
        settings.jin.activation_height,
        qub_jin_infusion_activation_height(settings),
        qub_jin_bootstrap_units(settings),
        || {
            jin_ledger_from_blocks(settings, &chain.blocks).map(|ledger| {
                ledger.get(&settings.jin.protocol_address).copied().unwrap_or(0)
            })
        },
        || {
            qub_jin_infusion_state(settings, chain)
                .map(|state| state.lifetime_infused_jin_units)
        },
    )
}

fn hf131_bootstrap_reserve_preflight(
    current_height: u32,
    jin_activation: u32,
    bootstrap_activation: u32,
    required_units: u128,
    protocol_reserve: impl FnOnce() -> Result<u128>,
    infused_total: impl FnOnce() -> Result<u128>,
) -> Hf131BootstrapPreflight {
    if jin_activation >= bootstrap_activation || required_units == 0 {
        return Hf131BootstrapPreflight {
            ok: false,
            applicable: true,
            detail: "invalid JIN/infusion activation order or bootstrap amount".to_string(),
        };
    }
    if current_height < jin_activation {
        return Hf131BootstrapPreflight {
            ok: true,
            applicable: false,
            detail: format!(
                "not yet applicable at #{current_height}: native JIN activates at #{jin_activation}; no JIN reserve exists before activation"
            ),
        };
    }
    let (observed, requirement) = if current_height < bootstrap_activation {
        (protocol_reserve(), "protocol JIN reserve")
    } else {
        (infused_total(), "replayed lifetime JIN bootstrap/infusion")
    };
    match observed {
        Ok(units) => Hf131BootstrapPreflight {
            ok: units >= required_units,
            applicable: true,
            detail: format!(
                "{requirement} at #{current_height}: {units} JIN units; required at least {required_units} JIN units for the HF116 bootstrap"
            ),
        },
        Err(error) => Hf131BootstrapPreflight {
            ok: false,
            applicable: true,
            detail: format!("cannot verify {requirement} at #{current_height}: {error:#}"),
        },
    }
}

#[cfg(test)]
mod hf131_preflight_tests {
    use super::*;

    const REQUIRED: u128 = 42_000_000 * JIN_UNITS_PER_COIN;

    #[test]
    fn hf131_preflight_reserve_is_not_applicable_before_jin() {
        for height in [0, 5554] {
            let result = hf131_bootstrap_reserve_preflight(
                height, 5555, 16777, REQUIRED,
                || panic!("reserve must not be required before JIN activation"),
                || panic!("bootstrap must not be required before activation"),
            );
            assert!(result.ok);
            assert!(!result.applicable);
            assert!(result.detail.contains("not yet applicable"));
            assert!(result.detail.contains("#5555"));
        }
    }

    #[test]
    fn hf131_preflight_reserve_is_enforced_from_jin_activation() {
        for height in [5555, 16666, 16776] {
            for units in [0, REQUIRED - 1, REQUIRED, REQUIRED + 1] {
                let result = hf131_bootstrap_reserve_preflight(
                    height, 5555, 16777, REQUIRED, || Ok(units),
                    || panic!("reserve stage must inspect the actual protocol ledger"),
                );
                assert!(result.applicable);
                assert_eq!(result.ok, units >= REQUIRED, "height={height} units={units}");
            }
        }
    }

    #[test]
    fn hf131_preflight_bootstrap_is_enforced_from_infusion_activation() {
        for height in [16777, 70318] {
            for units in [0, REQUIRED - 1, REQUIRED, REQUIRED + 1] {
                let result = hf131_bootstrap_reserve_preflight(
                    height, 5555, 16777, REQUIRED,
                    || panic!("the reserve may already be debited after bootstrap"),
                    || Ok(units),
                );
                assert!(result.applicable);
                assert_eq!(result.ok, units >= REQUIRED, "height={height} units={units}");
            }
        }
    }

    #[test]
    fn hf131_preflight_history_errors_fail_closed() {
        for height in [5555, 16776, 16777, 70318] {
            let error = || Err(std::io::Error::other("injected history error").into());
            let result = hf131_bootstrap_reserve_preflight(
                height, 5555, 16777, REQUIRED, error, error,
            );
            assert!(!result.ok);
            assert!(result.applicable);
            assert!(result.detail.contains("injected history error"));
        }
    }

    #[test]
    fn hf131_preflight_invalid_bootstrap_parameters_fail_closed() {
        for (jin_activation, bootstrap_activation, required) in [
            (16777, 16777, REQUIRED), (16778, 16777, REQUIRED), (5555, 16777, 0),
        ] {
            let result = hf131_bootstrap_reserve_preflight(
                0, jin_activation, bootstrap_activation, required,
                || panic!("invalid schedule must fail before reading state"),
                || panic!("invalid schedule must fail before reading state"),
            );
            assert!(!result.ok);
            assert!(result.applicable);
        }
    }
}

#[cfg(test)]
mod hf131_mainnet_preflight_tests {
    use super::*;

    #[test]
    fn hf131_preflight_mainnet_genesis_retains_an_empty_jin_ledger() {
        let settings: Settings = toml::from_str(include_str!("../config/mainnet.toml")).unwrap();
        let chain = ChainState::new_with_genesis(&settings).unwrap();
        chain.validate_all(&settings).unwrap();
        assert_eq!(chain.height(), 0);
        assert_eq!(settings.jin.activation_height, 5555);
        assert_eq!(qub_jin_infusion_activation_height(&settings), 16777);
        assert_eq!(qub_jin_bootstrap_units(&settings), 42_000_000 * JIN_UNITS_PER_COIN);
        assert!(jin_ledger_from_blocks(&settings, &chain.blocks).unwrap().is_empty());

        let result = hf131_mainnet_bootstrap_preflight(&settings, &chain);
        assert!(result.ok);
        assert!(!result.applicable);
        assert!(result.detail.contains("no JIN reserve exists before activation"));
        assert!(jin_ledger_from_blocks(&settings, &chain.blocks).unwrap().is_empty());
    }
}

fn add_preflight_check(
    checks: &mut Vec<serde_json::Value>,
    ok_all: &mut bool,
    name: &str,
    ok: bool,
    detail: String,
) {
    if !ok {
        *ok_all = false;
    }
    checks.push(serde_json::json!({ "name": name, "ok": ok, "detail": detail }));
}

fn bootnode_resolves(value: &str) -> bool {
    value
        .trim()
        .trim_start_matches("tcp://")
        .to_socket_addrs()
        .map(|mut addrs| addrs.next().is_some())
        .unwrap_or(false)
}

fn bootnode_host(value: &str) -> String {
    let raw = value.trim().trim_start_matches("tcp://");
    if let Some(rest) = raw.strip_prefix('[') {
        rest.split(']').next().unwrap_or(rest).to_ascii_lowercase()
    } else {
        raw.split(':').next().unwrap_or(raw).to_ascii_lowercase()
    }
}

fn bootnode_host_is_raw_ip(value: &str) -> bool {
    bootnode_host(value).parse::<IpAddr>().is_ok()
}

fn looks_placeholder(value: &str) -> bool {
    let v = value.trim().to_ascii_uppercase();
    v.is_empty()
        || v.contains("YOUR_")
        || v.contains("SEED_")
        || v.contains("CHANGE_THIS")
        || v.contains("PASTE_")
        || v.contains("EXAMPLE")
}

const RPC_MAX_HEADER_BYTES: usize = 16 * 1024;
const RPC_READ_TIMEOUT: Duration = Duration::from_secs(5);
const RPC_WRITE_TIMEOUT: Duration = Duration::from_secs(10);

fn cmd_rpc_api(settings: &Settings, bind: &str) -> Result<()> {
    rpc::run_standalone(settings.clone(), Some(bind))
}

fn read_http_header(stream: &mut TcpStream, max_bytes: usize) -> Result<String> {
    let mut data = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    loop {
        if data.len() >= max_bytes {
            bail!("request headers exceed {max_bytes} bytes");
        }
        let remaining = max_bytes - data.len();
        let take = chunk.len().min(remaining);
        let n = stream.read(&mut chunk[..take])?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..n]);
        if data.windows(4).any(|w| w == b"\r\n\r\n") || data.windows(2).any(|w| w == b"\n\n") {
            break;
        }
    }
    if data.is_empty() {
        bail!("empty HTTP request");
    }
    String::from_utf8(data).context("HTTP request headers are not valid UTF-8")
}

const EXPLORER_MAX_ACTIVE_CONNECTIONS: usize = 32;
const EXPLORER_PRIORITY_CONNECTION_RESERVE: usize = 8;
const EXPLORER_PRIORITY_HEADER_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Clone)]
struct ExplorerChainCacheEntry {
    identity: FastStorageIdentity,
    chain: Arc<ChainState>,
}

fn explorer_chain_cache() -> &'static StdMutex<HashMap<String, ExplorerChainCacheEntry>> {
    static CACHE: OnceLock<StdMutex<HashMap<String, ExplorerChainCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| StdMutex::new(HashMap::new()))
}

fn explorer_chain_load_lock() -> &'static StdMutex<()> {
    static LOCK: OnceLock<StdMutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| StdMutex::new(()))
}

fn explorer_same_canonical_commit(
    left: &FastStorageIdentity,
    right: &FastStorageIdentity,
) -> bool {
    left.schema_version == right.schema_version
        && left.magic == right.magic
        && left.network == right.network
        && left.generation == right.generation
        && left.committed_height == right.committed_height
        && left.tip_hash == right.tip_hash
        && left.total_work_hex == right.total_work_hex
}

fn explorer_chain_snapshot(settings: &Settings) -> Result<Arc<ChainState>> {
    // Embedded mode can clone the canonical view in O(1): HF123 ChainState
    // snapshots share immutable blocks/UTXOs/mempool through copy-on-write Arcs.
    if let Some(chain) = live_chain_snapshot(settings) {
        return Ok(Arc::new(chain));
    }

    if let Some(identity) = fast_storage_identity(settings)? {
        let key = settings.node.data_dir.clone();
        if let Ok(cache) = explorer_chain_cache().lock() {
            if let Some(entry) = cache.get(&key) {
                if entry.identity == identity {
                    return Ok(Arc::clone(&entry.chain));
                }
            }
        }

        // Single-flight cache refill. Without this guard, a burst of browser
        // requests after a new block/mempool commit could make every worker
        // deserialize the complete committed chain simultaneously.
        let _load_guard = explorer_chain_load_lock()
            .lock()
            .map_err(|_| anyhow::anyhow!("explorer chain load lock poisoned"))?;

        // Another request may have completed the refill while this request
        // waited for the single-flight guard.
        let identity = fast_storage_identity(settings)?
            .context("Fast Chain Engine identity disappeared during Explorer cache refill")?;
        if let Ok(cache) = explorer_chain_cache().lock() {
            if let Some(entry) = cache.get(&key) {
                if entry.identity == identity {
                    return Ok(Arc::clone(&entry.chain));
                }
            }
        }

        // HF129: a same-tip state revision is normally mempool-only. Refresh
        // that small overlay from the exact state file and retain the immutable
        // block/UTXO snapshot instead of reloading the complete journal.
        let cached_same_tip = explorer_chain_cache()
            .lock()
            .ok()
            .and_then(|cache| cache.get(&key).cloned())
            .filter(|entry| explorer_same_canonical_commit(&entry.identity, &identity));
        if let Some(entry) = cached_same_tip {
            let (mempool, exact_identity) = load_committed_mempool_with_identity(settings)?;
            if let Some(exact_identity) = exact_identity {
                if explorer_same_canonical_commit(&entry.identity, &exact_identity) {
                    let mut overlay = entry.chain.as_ref().clone();
                    overlay.mempool = Arc::new(mempool);
                    let chain = Arc::new(overlay);
                    if let Ok(mut cache) = explorer_chain_cache().lock() {
                        cache.insert(
                            key,
                            ExplorerChainCacheEntry {
                                identity: exact_identity,
                                chain: Arc::clone(&chain),
                            },
                        );
                    }
                    return Ok(chain);
                }
            }
        }

        // Load the chain and its identity from the same immutable FCE commit.
        // Reading identity first and chain second could cache generation N+1
        // under generation N during a concurrent block commit, making API
        // readers appear stuck until another commit invalidated the cache.
        let (loaded, exact_identity) = load_committed_chain_with_identity(settings, false)?;
        let exact_identity = exact_identity
            .context("Fast Chain Engine identity disappeared during Explorer chain load")?;
        let chain = Arc::new(loaded);
        if let Ok(mut cache) = explorer_chain_cache().lock() {
            cache.insert(
                key,
                ExplorerChainCacheEntry {
                    identity: exact_identity,
                    chain: Arc::clone(&chain),
                },
            );
        }
        return Ok(chain);
    }

    // Pre-migration compatibility path. Normal HF123 operation reaches this at
    // most during first-run migration.
    Ok(Arc::new(load_or_init_chain_for_ui_fast(settings)?))
}

struct ActiveConnectionGuard {
    active: Arc<AtomicUsize>,
}

impl Drop for ActiveConnectionGuard {
    fn drop(&mut self) {
        self.active.fetch_sub(1, Ordering::AcqRel);
    }
}

fn cmd_explorer_api(settings: &Settings, bind: &str) -> Result<()> {
    let listener = TcpListener::bind(bind)
        .with_context(|| format!("failed to bind explorer API on {bind}"))?;
    println!("QUB Explorer API listening on http://{bind}");
    println!("Network={}", settings.network.name);
    println!("Read-only mode: chain-backed routes use the live canonical owner when embedded, otherwise the Fast Chain Engine snapshot.");

    let active = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                let previous = active.fetch_add(1, Ordering::AcqRel);
                if previous
                    >= EXPLORER_MAX_ACTIVE_CONNECTIONS
                        .saturating_add(EXPLORER_PRIORITY_CONNECTION_RESERVE)
                {
                    active.fetch_sub(1, Ordering::AcqRel);
                    let _ = stream.set_write_timeout(Some(RPC_WRITE_TIMEOUT));
                    let _ = write_json_value(
                        &mut stream,
                        503,
                        serde_json::json!({"error":"server_busy"}),
                    );
                    continue;
                }

                let settings = settings.clone();
                let active = Arc::clone(&active);
                let priority_only = previous >= EXPLORER_MAX_ACTIVE_CONNECTIONS;
                thread::spawn(move || {
                    let _guard = ActiveConnectionGuard { active };
                    if let Err(err) = handle_explorer_http(stream, &settings, priority_only) {
                        eprintln!("explorer api request error: {err:#}");
                    }
                });
            }
            Err(err) => eprintln!("explorer api accept error: {err}"),
        }
    }
    Ok(())
}

fn handle_explorer_http(
    mut stream: TcpStream,
    settings: &Settings,
    priority_only: bool,
) -> Result<()> {
    // Reserved status/health slots must not be held for the normal five-second
    // header window by slow clients before their route can be classified.
    stream.set_read_timeout(Some(if priority_only {
        EXPLORER_PRIORITY_HEADER_TIMEOUT
    } else {
        RPC_READ_TIMEOUT
    }))?;
    stream.set_write_timeout(Some(RPC_WRITE_TIMEOUT))?;

    let request = match read_http_header(&mut stream, RPC_MAX_HEADER_BYTES) {
        Ok(request) => request,
        Err(err) => {
            let status = if err.to_string().contains("exceed") {
                413
            } else {
                400
            };
            return write_json_value(
                &mut stream,
                status,
                serde_json::json!({"error":"bad_request"}),
            );
        }
    };
    let line = request.lines().next().unwrap_or("");
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    let protocol = parts.next().unwrap_or("");
    if !protocol.starts_with("HTTP/1.") {
        return write_json_value(
            &mut stream,
            400,
            serde_json::json!({"error":"bad_http_version"}),
        );
    }
    if method == "OPTIONS" {
        return write_http(&mut stream, 204, "application/json", "{}", true);
    }
    if method != "GET" {
        return write_json_value(
            &mut stream,
            405,
            serde_json::json!({"error":"method_not_allowed"}),
        );
    }
    let (path, query) = split_path_query(target);
    if priority_only
        && !matches!(
            path.trim_end_matches('/'),
            "/status-fast" | "/api/v1/status-fast" | "/health" | "/api/v1/health"
        )
    {
        return write_json_value(
            &mut stream,
            503,
            serde_json::json!({"error":"server_busy","priority_lane":"status-fast"}),
        );
    }
    match explorer_route(settings, &path, &query) {
        Ok(value) => write_json_value(&mut stream, 200, value),
        Err(err) => write_json_value(
            &mut stream,
            400,
            serde_json::json!({"error": err.to_string()}),
        ),
    }
}

fn explorer_route(
    settings: &Settings,
    path: &str,
    query: &HashMap<String, String>,
) -> Result<serde_json::Value> {
    let path = path.trim_end_matches('/');
    if path == "/status-fast" || path == "/api/v1/status-fast" {
        return status_fast_json(settings, false);
    }
    if path.is_empty() || path == "/" || path == "/api" || path == "/api/v1" {
        return Ok(serde_json::json!({
            "service": "QUB Explorer API",
            "version": env!("CARGO_PKG_VERSION"),
            "network": settings.network.name,
            "endpoints": [
                "/api/v1/status-fast",
                "/api/v1/summary",
                "/api/v1/blocks?limit=25&offset=0",
                "/api/v1/block/<height-or-hash>",
                "/api/v1/tx/<txid>",
                "/api/v1/address/<address>?limit=25&offset=0",
                "/api/v1/search?q=<height|hash|txid|address>",
                "/api/v1/mempool",
                "/api/v1/mining/stats?window=256",
                "/api/v1/qns?limit=25&offset=0",
                "/api/v1/qns/<name.qub>",
                "/api/v1/resolve/<name.qub>",
                "/api/v1/pools?limit=25&offset=0",
                "/api/v1/pool/<pool-id>"
            ]
        }));
    }
    if path == "/health" || path == "/api/v1/health" {
        let status = status_fast_json(settings, false)?;
        return Ok(serde_json::json!({
            "ok": status.get("ok").cloned().unwrap_or(serde_json::Value::Bool(false)),
            "network": settings.network.name,
            "height": status.get("height").cloned().unwrap_or(serde_json::Value::Null),
            "bestblockhash": status.get("tip_hash").cloned().unwrap_or(serde_json::Value::Null),
            "tip_age_secs": status.get("tip_age_secs").cloned().unwrap_or(serde_json::Value::Null),
            "status_generated_at_unix": status.get("status_generated_at_unix").cloned().unwrap_or(serde_json::Value::Null),
            "source": "status-fast",
        }));
    }
    let chain = explorer_chain_snapshot(settings)?;
    if path == "/api/v1/summary" {
        return Ok(explorer_summary(settings, &chain));
    }
    if path == "/api/v1/blocks" {
        let (limit, offset) = explorer_pagination(query, 25, 100);
        return Ok(explorer_blocks(settings, &chain, limit, offset));
    }
    if let Some(id) = path.strip_prefix("/api/v1/block/") {
        return explorer_block(settings, &chain, &url_decode(id));
    }
    if let Some(id) = path.strip_prefix("/api/v1/tx/") {
        return explorer_tx(settings, &chain, &url_decode(id));
    }
    if let Some(addr) = path.strip_prefix("/api/v1/address/") {
        let (limit, offset) = explorer_pagination(query, 25, 100);
        return explorer_address(settings, &chain, &url_decode(addr), limit, offset);
    }
    if path == "/api/v1/search" {
        let q = query.get("q").map(|s| s.trim()).unwrap_or("");
        return explorer_search(settings, &chain, q);
    }
    if path == "/api/v1/mempool" {
        return Ok(explorer_mempool(settings, &chain));
    }
    if path == "/api/v1/mining/stats" {
        let window = query
            .get("window")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(256)
            .clamp(1, 4096);
        return Ok(mining_stats_json(settings, &chain.blocks, window));
    }
    if path == "/api/v1/pools" {
        let (limit, offset) = explorer_pagination(query, 25, 100);
        return explorer_pool_list(settings, &chain, limit, offset);
    }
    if let Some(pool_id) = path.strip_prefix("/api/v1/pool/") {
        return explorer_pool_info(settings, &chain, &url_decode(pool_id));
    }
    if path == "/api/v1/qns" {
        let (limit, offset) = explorer_pagination(query, 25, 100);
        return explorer_qns_list(settings, &chain, limit, offset);
    }
    if let Some(name) = path.strip_prefix("/api/v1/qns/") {
        return explorer_qns_name(settings, &chain, &url_decode(name));
    }
    if let Some(name) = path.strip_prefix("/api/v1/resolve/") {
        return explorer_qns_name(settings, &chain, &url_decode(name));
    }
    bail!("unknown explorer endpoint")
}

fn explorer_summary(settings: &Settings, chain: &ChainState) -> serde_json::Value {
    let latest = chain
        .blocks
        .iter()
        .enumerate()
        .rev()
        .take(10)
        .map(|(height, block)| block_summary_json(settings, block, height as u32))
        .collect::<Vec<_>>();
    let tx_count: usize = chain.blocks.iter().map(|b| b.transactions.len()).sum();
    let supply_atoms: u64 = chain.utxos.values().map(|c| c.tx_out.value.atoms()).sum();
    let peers = p2p::peer_status(settings).ok();
    let qub_jin = qub_jin_infusion_state(settings, chain).ok();
    serde_json::json!({
        "network": settings.network.name,
        "height": chain.height(),
        "bestblockhash": chain.tip_hash().to_string(),
        "total_work_hex": chain.total_work_hex().unwrap_or_else(|_| "0".to_string()),
        "mempooltx": chain.mempool.len(),
        "confirmed_txs": tx_count,
        "utxo_count": chain.utxos.len(),
        "supply_atoms": supply_atoms,
        "supply_qub": amount_string(supply_atoms),
        "qub_jin_infusion": qub_jin.as_ref().map(|st| serde_json::json!({
            "activation_height": qub_jin_infusion_activation_height(settings),
            "sale_reserve_lock_height": qub_jin_sale_reserve_lock_height(settings),
            "active_next_block": qub_jin_infusion_active(settings, chain.height() + 1),
            "melted_qub_atoms": st.melted_qub_atoms,
            "melted_qub": amount_string(st.melted_qub_atoms),
            "true_max_qub_atoms": st.true_max_qub_atoms,
            "true_max_qub": amount_string(st.true_max_qub_atoms),
            "lifetime_infused_jin_units": st.lifetime_infused_jin_units.to_string(),
            "lifetime_infused_jin": format_jin_amount(st.lifetime_infused_jin_units),
            "active_infused_jin_units": st.active_infused_jin_units.to_string(),
            "active_infused_jin": format_jin_amount(st.active_infused_jin_units),
            "units_per_qub_atom": st.units_per_qub_atom.to_string(),
            "jin_per_qub": format_jin_amount(st.units_per_qub_atom.saturating_mul(ATOMS_PER_QUB as u128)),
        })),
        "target_spacing_secs": settings.consensus.target_spacing_secs,
        "initial_subsidy_qub": amount_string(settings.consensus.initial_subsidy_atoms),
        "halving_interval": settings.consensus.subsidy_halving_interval,
        "best_blocks": latest,
        "qns_count": qns_registry_from_blocks(settings, &chain.blocks).map(|m| m.len()).unwrap_or(0),
        "qns_activation_height": settings.qns.activation_height,
        "qns_miner_split_activation_height": settings.qns.miner_split_activation_height,
        "qns_protocol_name": settings.qns.protocol_name,
        "qns_protocol_address": settings.qns.protocol_address,
        "pools_enabled": settings.features.pooled_mining_enabled && settings.pools.enabled,
        "pools_activation_height": settings.pools.activation_height,
        "pools_protocol_name": settings.pools.protocol_name,
        "pools_protocol_address": settings.pools.protocol_address,
        "pools_count": pools_registry_from_blocks(settings, &chain.blocks).map(|m| m.len()).unwrap_or(0),
        "peer_snapshot": peers.map(|p| serde_json::json!({
            "known_peers": p.known_peers,
            "reachable_peers": p.reachable_peers,
        }))
    })
}

fn explorer_blocks(
    settings: &Settings,
    chain: &ChainState,
    limit: usize,
    offset: usize,
) -> serde_json::Value {
    let total = chain.blocks.len();
    let rows = chain
        .blocks
        .iter()
        .enumerate()
        .rev()
        .skip(offset)
        .take(limit)
        .map(|(height, block)| block_summary_json(settings, block, height as u32))
        .collect::<Vec<_>>();
    serde_json::json!({"network": settings.network.name, "total": total, "limit": limit, "offset": offset, "blocks": rows})
}

fn explorer_block(settings: &Settings, chain: &ChainState, id: &str) -> Result<serde_json::Value> {
    let maybe = if let Ok(height) = id.parse::<usize>() {
        chain.blocks.get(height).map(|b| (height as u32, b))
    } else {
        chain
            .blocks
            .iter()
            .enumerate()
            .find(|(_, b)| b.block_hash().to_string() == id)
            .map(|(h, b)| (h as u32, b))
    };
    let (height, block) = maybe.context("block not found")?;
    let txs = block
        .transactions
        .iter()
        .map(|tx| tx_json(settings, chain, tx, Some(height)))
        .collect::<Vec<_>>();
    let prev = if height == 0 {
        None
    } else {
        chain
            .blocks
            .get(height as usize - 1)
            .map(|b| b.block_hash().to_string())
    };
    let next = chain
        .blocks
        .get(height as usize + 1)
        .map(|b| b.block_hash().to_string());
    Ok(serde_json::json!({
        "network": settings.network.name,
        "height": height,
        "hash": block.block_hash().to_string(),
        "prev_block_hash": block.header.prev_block_hash.to_string(),
        "prev": prev,
        "next": next,
        "confirmations": chain.height().saturating_sub(height).saturating_add(1),
        "header": {
            "version": block.header.version,
            "merkle_root": block.header.merkle_root.to_string(),
            "time": block.header.time,
            "bits": format!("0x{:08x}", block.header.bits),
            "nonce": block.header.nonce,
        },
        "tx_count": block.transactions.len(),
        "transactions": txs
    }))
}

fn explorer_tx(settings: &Settings, chain: &ChainState, txid: &str) -> Result<serde_json::Value> {
    for (height, block) in chain.blocks.iter().enumerate() {
        for tx in &block.transactions {
            if tx.txid().to_string() == txid {
                return Ok(
                    serde_json::json!({"network": settings.network.name, "status": "confirmed", "height": height, "block_hash": block.block_hash().to_string(), "confirmations": chain.height().saturating_sub(height as u32).saturating_add(1), "tx": tx_json(settings, chain, tx, Some(height as u32))}),
                );
            }
        }
    }
    for tx in chain.mempool.iter() {
        if tx.txid().to_string() == txid {
            return Ok(
                serde_json::json!({"network": settings.network.name, "status": "mempool", "confirmations": 0, "tx": tx_json(settings, chain, tx, None)}),
            );
        }
    }
    bail!("transaction not found")
}

fn explorer_address(
    settings: &Settings,
    chain: &ChainState,
    address: &str,
    limit: usize,
    offset: usize,
) -> Result<serde_json::Value> {
    let addr = Address::parse_with_prefix(address, &settings.network.address_prefix)?;
    let script = addr.script_pubkey().0;
    let index = build_output_index(settings, chain);
    let mut received_atoms = 0u64;
    let mut spent_atoms = 0u64;
    let mut utxo_atoms = 0u64;
    let mut immature_atoms = 0u64;
    let mut utxos = Vec::new();
    let mut history = Vec::new();

    for entry in index
        .outputs
        .values()
        .filter(|e| e.address.as_deref() == Some(address))
    {
        received_atoms = received_atoms.saturating_add(entry.value_atoms);
        if let Some(sp) = index.spent.get(&entry.outpoint_key) {
            spent_atoms = spent_atoms.saturating_add(entry.value_atoms);
            history.push(serde_json::json!({
                "kind": "spent",
                "height": sp.height,
                "txid": sp.txid,
                "value_atoms": entry.value_atoms,
                "value_qub": amount_string(entry.value_atoms),
                "spent_outpoint": entry.outpoint_key,
                "block_hash": sp.block_hash,
            }));
        } else {
            utxo_atoms = utxo_atoms.saturating_add(entry.value_atoms);
            if entry.is_coinbase
                && chain.height().saturating_sub(entry.height)
                    < settings.consensus.coinbase_maturity
            {
                immature_atoms = immature_atoms.saturating_add(entry.value_atoms);
            }
            utxos.push(serde_json::json!({
                "outpoint": entry.outpoint_key,
                "txid": entry.txid,
                "vout": entry.vout,
                "height": entry.height,
                "value_atoms": entry.value_atoms,
                "value_qub": amount_string(entry.value_atoms),
                "coinbase": entry.is_coinbase,
                "mature": !(entry.is_coinbase && chain.height().saturating_sub(entry.height) < settings.consensus.coinbase_maturity),
            }));
        }
        history.push(serde_json::json!({
            "kind": "received",
            "height": entry.height,
            "txid": entry.txid,
            "vout": entry.vout,
            "value_atoms": entry.value_atoms,
            "value_qub": amount_string(entry.value_atoms),
            "block_hash": entry.block_hash,
            "coinbase": entry.is_coinbase,
        }));
    }

    for tx in chain.mempool.iter() {
        for (vout, out) in tx.outputs.iter().enumerate() {
            if out.script_pubkey.0 == script {
                history.push(serde_json::json!({"kind":"mempool_received", "height": null, "txid": tx.txid().to_string(), "vout": vout, "value_atoms": out.value.atoms(), "value_qub": amount_string(out.value.atoms())}));
            }
        }
    }

    history.sort_by(|a, b| json_height_sort_key(b).cmp(&json_height_sort_key(a)));
    let total_history = history.len();
    let history_page = history
        .into_iter()
        .skip(offset)
        .take(limit)
        .collect::<Vec<_>>();
    utxos.sort_by(|a, b| json_height_sort_key(b).cmp(&json_height_sort_key(a)));

    Ok(serde_json::json!({
        "network": settings.network.name,
        "address": address,
        "height": chain.height(),
        "received_atoms": received_atoms,
        "received_qub": amount_string(received_atoms),
        "spent_atoms": spent_atoms,
        "spent_qub": amount_string(spent_atoms),
        "balance_atoms": utxo_atoms,
        "balance_qub": amount_string(utxo_atoms),
        "spendable_atoms": utxo_atoms.saturating_sub(immature_atoms),
        "spendable_qub": amount_string(utxo_atoms.saturating_sub(immature_atoms)),
        "immature_atoms": immature_atoms,
        "immature_qub": amount_string(immature_atoms),
        "qns_names": qns_names_for_address(settings, chain, address).unwrap_or_default().into_iter().map(|r| r.name).collect::<Vec<_>>(),
        "utxo_count": utxos.len(),
        "utxos": utxos.into_iter().take(100).collect::<Vec<_>>(),
        "history_total": total_history,
        "limit": limit,
        "offset": offset,
        "history": history_page,
    }))
}

fn explorer_search(settings: &Settings, chain: &ChainState, q: &str) -> Result<serde_json::Value> {
    if q.is_empty() {
        bail!("empty search query");
    }
    if q.to_ascii_lowercase().ends_with(".qub") {
        if let Some(rec) = qns_resolve(settings, chain, q)? {
            return Ok(
                serde_json::json!({"type":"qns", "name": rec.name, "address": rec.address, "height": rec.height, "txid": rec.txid.to_string()}),
            );
        }
        return Ok(serde_json::json!({"type":"not_found", "query": q}));
    }
    if Address::parse_with_prefix(q, &settings.network.address_prefix).is_ok() {
        return Ok(serde_json::json!({"type":"address", "address": q}));
    }
    if let Ok(height) = q.parse::<usize>() {
        if height < chain.blocks.len() {
            return Ok(
                serde_json::json!({"type":"block", "height": height, "hash": chain.blocks[height].block_hash().to_string()}),
            );
        }
    }
    if q.len() == 64 && q.chars().all(|c| c.is_ascii_hexdigit()) {
        for (height, block) in chain.blocks.iter().enumerate() {
            if block.block_hash().to_string() == q {
                return Ok(serde_json::json!({"type":"block", "height": height, "hash": q}));
            }
            for tx in &block.transactions {
                if tx.txid().to_string() == q {
                    return Ok(
                        serde_json::json!({"type":"tx", "txid": q, "height": height, "block_hash": block.block_hash().to_string()}),
                    );
                }
            }
        }
        for tx in chain.mempool.iter() {
            if tx.txid().to_string() == q {
                return Ok(serde_json::json!({"type":"tx", "txid": q, "status":"mempool"}));
            }
        }
    }
    Ok(serde_json::json!({"type":"not_found", "query": q}))
}

fn explorer_pool_list(
    settings: &Settings,
    chain: &ChainState,
    limit: usize,
    offset: usize,
) -> Result<serde_json::Value> {
    let mut rows = pools_registry_from_blocks(settings, &chain.blocks)?
        .into_values()
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| {
        a.created_height
            .cmp(&b.created_height)
            .then(a.pool_id.to_string().cmp(&b.pool_id.to_string()))
    });
    let total = rows.len();
    let page = rows
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|p| pool_create_summary_json(settings, chain, &p))
        .collect::<Vec<_>>();
    Ok(serde_json::json!({
        "network": settings.network.name,
        "height": chain.height(),
        "activation_height": settings.pools.activation_height,
        "protocol_name": settings.pools.protocol_name,
        "protocol_address": settings.pools.protocol_address,
        "total": total,
        "limit": limit,
        "offset": offset,
        "pools": page,
    }))
}

fn explorer_pool_info(
    settings: &Settings,
    chain: &ChainState,
    pool_id_s: &str,
) -> Result<serde_json::Value> {
    let pool_id = Hash256::from_hex(pool_id_s)?;
    let registry = pools_registry_from_blocks(settings, &chain.blocks)?;
    let pool = registry.get(&pool_id).context("pool not found")?;
    let mut scores =
        pool_share_scores_from_blocks(settings, &chain.blocks, chain.height() + 1, pool_id)
            .into_iter()
            .collect::<Vec<_>>();
    scores.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(serde_json::json!({
        "network": settings.network.name,
        "height": chain.height(),
        "pool": pool_create_summary_json(settings, chain, pool),
        "scores": scores.into_iter().map(|(address, shares)| serde_json::json!({"address": address, "shares": shares})).collect::<Vec<_>>(),
        "pplns_window_blocks": settings.pools.share_window_blocks,
    }))
}

fn explorer_qns_list(
    settings: &Settings,
    chain: &ChainState,
    limit: usize,
    offset: usize,
) -> Result<serde_json::Value> {
    let mut rows = qns_registry_from_blocks(settings, &chain.blocks)?
        .into_values()
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    let total = rows.len();
    let page = rows.into_iter().skip(offset).take(limit).map(|r| serde_json::json!({"name": r.name, "address": r.address, "height": r.height, "txid": r.txid.to_string(), "price_atoms": r.price_atoms, "price_qub": amount_string(r.price_atoms)})).collect::<Vec<_>>();
    Ok(
        serde_json::json!({"network": settings.network.name, "height": chain.height(), "activation_height": settings.qns.activation_height, "total": total, "limit": limit, "offset": offset, "names": page}),
    )
}

fn explorer_qns_name(
    settings: &Settings,
    chain: &ChainState,
    name: &str,
) -> Result<serde_json::Value> {
    let normalized = normalize_qns_name(name, settings.qns.max_label_chars)?;
    let price_atoms = qns_registration_price_atoms(settings, &normalized)?;
    match qns_resolve(settings, chain, &normalized)? {
        Some(r) => Ok(
            serde_json::json!({"found": true, "name": r.name, "address": r.address, "height": r.height, "txid": r.txid.to_string(), "price_atoms": r.price_atoms, "price_qub": amount_string(r.price_atoms)}),
        ),
        None => Ok(
            serde_json::json!({"found": false, "name": normalized, "available_after_activation": chain.height() + 1 >= settings.qns.activation_height, "activation_height": settings.qns.activation_height, "price_atoms": price_atoms, "price_qub": amount_string(price_atoms)}),
        ),
    }
}

fn explorer_mempool(settings: &Settings, chain: &ChainState) -> serde_json::Value {
    // HF123 Explorer API hotfix: building the full confirmed-output index once
    // per mempool response avoids an O(mempool_tx_count * chain_size) scan.
    // Previously tx_json rebuilt this index independently for every pending tx,
    // which made the public endpoint effectively unusable as the mempool grew.
    let index = build_output_index(settings, chain);
    let txs = chain
        .mempool
        .iter()
        .map(|tx| tx_json_with_index(settings, chain, &index, tx, None))
        .collect::<Vec<_>>();
    serde_json::json!({"network": settings.network.name, "count": txs.len(), "transactions": txs})
}

fn block_summary_json(settings: &Settings, block: &Block, height: u32) -> serde_json::Value {
    let coinbase_to = block
        .transactions
        .first()
        .and_then(|tx| tx.outputs.first())
        .and_then(|o| {
            address_from_script_pubkey(&settings.network.address_prefix, &o.script_pubkey)
        })
        .map(|a| a.to_string());
    let reward_atoms = block
        .transactions
        .first()
        .map(|tx| tx.outputs.iter().map(|o| o.value.atoms()).sum::<u64>())
        .unwrap_or(0);
    let consensus_pool_id = parse_pool_block_marker(block).map(|id| id.to_string());
    // POOLCOMPAT1 is diagnostic metadata for APIs/UI only. Consensus and JIN
    // accounting continue to recognize only POOLBLOCK1.
    let pool_compatibility = parse_pool_compatibility_marker(block);
    let pool_compatibility_reason = pool_compatibility
        .as_ref()
        .map(|(_, reason)| reason.clone());
    let pool_id = consensus_pool_id.clone().or_else(|| {
        pool_compatibility
            .as_ref()
            .map(|(id, _)| id.to_string())
    });
    let is_pool_compatibility = pool_compatibility.is_some();
    serde_json::json!({
        "height": height,
        "hash": block.block_hash().to_string(),
        "time": block.header.time,
        "version": block.header.version,
        "tx_count": block.transactions.len(),
        "coinbase_only": block.transactions.len() == 1,
        "reward_atoms": reward_atoms,
        "reward_qub": amount_string(reward_atoms),
        "miner_address": coinbase_to.unwrap_or_else(|| "unknown".to_string()),
        "pool_block": pool_id.is_some(),
        "pool_id": pool_id,
        "pool_consensus_marker": consensus_pool_id.is_some(),
        "pool_compatibility": is_pool_compatibility,
        "pool_compatibility_reason": pool_compatibility_reason,
        "bits": format!("0x{:08x}", block.header.bits),
        "nonce": block.header.nonce,
        "merkle_root": block.header.merkle_root.to_string(),
    })
}

fn tx_json(
    settings: &Settings,
    chain: &ChainState,
    tx: &Transaction,
    confirmed_height: Option<u32>,
) -> serde_json::Value {
    let index = build_output_index(settings, chain);
    tx_json_with_index(settings, chain, &index, tx, confirmed_height)
}

fn tx_json_with_index(
    settings: &Settings,
    chain: &ChainState,
    index: &ExplorerIndex,
    tx: &Transaction,
    confirmed_height: Option<u32>,
) -> serde_json::Value {
    let txid = tx.txid().to_string();
    let outputs = tx.outputs.iter().enumerate().map(|(vout, out)| {
        let address = address_from_script_pubkey(&settings.network.address_prefix, &out.script_pubkey).map(|a| a.to_string());
        let key = format!("{}:{}", txid, vout);
        let spent_by = index.spent.get(&key).map(|s| serde_json::json!({"txid": s.txid, "height": s.height, "block_hash": s.block_hash}));
        serde_json::json!({
            "vout": vout,
            "value_atoms": out.value.atoms(),
            "value_qub": amount_string(out.value.atoms()),
            "address": address,
            "script_pubkey_hex": hex::encode(out.script_pubkey.as_bytes()),
            "qns_registration": parse_qns_marker_script(&out.script_pubkey, settings).map(|r| serde_json::json!({"name": r.name, "address": r.address})),
            "pool_create": parse_pool_create_marker_script(&out.script_pubkey, settings).map(|p| serde_json::json!({"name": p.name, "manager_address": p.manager_address, "commission_bps": p.commission_bps, "capacity_slots": p.capacity_slots})),
            "pool_top_up": parse_pool_topup_marker_script(&out.script_pubkey, settings).map(|p| serde_json::json!({"pool_id": p.pool_id.to_string(), "manager_address": p.manager_address, "extra_capacity_slots": p.extra_capacity_slots})),
            "pool_commission": parse_pool_commission_marker_script(&out.script_pubkey, settings).map(|p| serde_json::json!({"pool_id": p.pool_id.to_string(), "manager_address": p.manager_address, "new_commission_bps": p.new_commission_bps})),
            "pool_rename": parse_pool_rename_marker_script(&out.script_pubkey, settings).map(|p| serde_json::json!({"pool_id": p.pool_id.to_string(), "manager_address": p.manager_address, "new_name": p.new_name})),
            "qub_jin_infusion": parse_qub_jin_infusion_script(&out.script_pubkey, settings).map(|m| match m {
                QubJinInfusionMarker::InfuseJin { from, amount_units } => serde_json::json!({"kind":"infuse_jin_into_qub", "from": from, "amount_units": amount_units.to_string(), "amount_jin": format_jin_amount(amount_units)}),
                QubJinInfusionMarker::MeltQub { from, qub_atoms, min_jin_units } => serde_json::json!({"kind":"melt_qub_for_jin", "from": from, "qub_atoms": qub_atoms, "qub": amount_string(qub_atoms), "min_jin_units": min_jin_units.to_string(), "min_jin": format_jin_amount(min_jin_units)}),
            }),
            "spent_by": spent_by,
        })
    }).collect::<Vec<_>>();
    let inputs = tx.inputs.iter().enumerate().map(|(vin, input)| {
        if is_pool_share_transaction(tx) {
            let share = parse_pool_share_tx(tx);
            serde_json::json!({"vin": vin, "coinbase": false, "pool_share": share.map(|s| serde_json::json!({"pool_id": s.pool_id.to_string(), "miner_address": s.miner_address, "parent_height": s.parent_height, "parent_hash": s.parent_hash.to_string(), "nonce": s.nonce})), "sequence": input.sequence, "signature_script_hex": hex::encode(input.signature_script.as_bytes())})
        } else if input.previous_output == OutPoint::null() {
            serde_json::json!({"vin": vin, "coinbase": true, "sequence": input.sequence, "signature_script_hex": hex::encode(input.signature_script.as_bytes())})
        } else {
            let key = input.previous_output.key();
            let prev = index.outputs.get(&key);
            serde_json::json!({
                "vin": vin,
                "coinbase": false,
                "previous_output": key,
                "prev_txid": input.previous_output.txid.to_string(),
                "prev_vout": input.previous_output.vout,
                "prev_value_atoms": prev.map(|p| p.value_atoms),
                "prev_value_qub": prev.map(|p| amount_string(p.value_atoms)),
                "prev_address": prev.and_then(|p| p.address.clone()),
                "sequence": input.sequence,
                "signature_script_hex": hex::encode(input.signature_script.as_bytes()),
            })
        }
    }).collect::<Vec<_>>();
    let output_sum: u64 = tx.outputs.iter().map(|o| o.value.atoms()).sum();
    let input_sum: Option<u64> = if tx.is_coinbase() {
        None
    } else {
        let mut sum = 0u64;
        let mut complete = true;
        for input in &tx.inputs {
            if let Some(prev) = index.outputs.get(&input.previous_output.key()) {
                sum = sum.saturating_add(prev.value_atoms);
            } else {
                complete = false;
            }
        }
        if complete {
            Some(sum)
        } else {
            None
        }
    };
    let fee_atoms = input_sum.map(|v| v.saturating_sub(output_sum));
    serde_json::json!({
        "txid": txid,
        "version": tx.version,
        "locktime": tx.locktime,
        "coinbase": tx.is_coinbase(),
        "pool_share": parse_pool_share_tx(tx).map(|s| serde_json::json!({"pool_id": s.pool_id.to_string(), "miner_address": s.miner_address, "parent_height": s.parent_height, "parent_hash": s.parent_hash.to_string(), "nonce": s.nonce})),
        "height": confirmed_height,
        "confirmations": confirmed_height.map(|h| chain.height().saturating_sub(h).saturating_add(1)),
        "input_count": tx.inputs.len(),
        "output_count": tx.outputs.len(),
        "output_sum_atoms": output_sum,
        "output_sum_qub": amount_string(output_sum),
        "fee_atoms": fee_atoms,
        "fee_qub": fee_atoms.map(amount_string),
        "inputs": inputs,
        "outputs": outputs,
        "raw_hex": hex::encode(tx.serialize_base()),
    })
}

#[derive(Clone)]
struct OutputEntry {
    outpoint_key: String,
    txid: String,
    vout: usize,
    value_atoms: u64,
    address: Option<String>,
    height: u32,
    block_hash: String,
    is_coinbase: bool,
}

#[derive(Clone)]
struct SpendEntry {
    txid: String,
    height: u32,
    block_hash: String,
}
struct ExplorerIndex {
    outputs: HashMap<String, OutputEntry>,
    spent: HashMap<String, SpendEntry>,
}

fn build_output_index(settings: &Settings, chain: &ChainState) -> ExplorerIndex {
    let mut outputs = HashMap::new();
    let mut spent = HashMap::new();
    for (height, block) in chain.blocks.iter().enumerate() {
        let height = height as u32;
        let block_hash = block.block_hash().to_string();
        for (tx_index, tx) in block.transactions.iter().enumerate() {
            let txid = tx.txid().to_string();
            for (vout, out) in tx.outputs.iter().enumerate() {
                outputs.insert(
                    format!("{}:{}", txid, vout),
                    OutputEntry {
                        outpoint_key: format!("{}:{}", txid, vout),
                        txid: txid.clone(),
                        vout,
                        value_atoms: out.value.atoms(),
                        address: address_from_script_pubkey(
                            &settings.network.address_prefix,
                            &out.script_pubkey,
                        )
                        .map(|a| a.to_string()),
                        height,
                        block_hash: block_hash.clone(),
                        is_coinbase: tx_index == 0,
                    },
                );
            }
            for input in &tx.inputs {
                if input.previous_output != OutPoint::null() {
                    spent.insert(
                        input.previous_output.key(),
                        SpendEntry {
                            txid: txid.clone(),
                            height,
                            block_hash: block_hash.clone(),
                        },
                    );
                }
            }
        }
    }
    ExplorerIndex { outputs, spent }
}

fn amount_string(atoms: u64) -> String {
    Amount::from_atoms(atoms)
        .map(|a| a.to_string())
        .unwrap_or_else(|_| atoms.to_string())
}
fn json_height_sort_key(v: &serde_json::Value) -> u64 {
    v.get("height").and_then(|h| h.as_u64()).unwrap_or(u64::MAX)
}

fn explorer_pagination(
    query: &HashMap<String, String>,
    default_limit: usize,
    max_limit: usize,
) -> (usize, usize) {
    let limit = query
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(default_limit)
        .clamp(1, max_limit);
    let offset = query
        .get("offset")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    (limit, offset)
}

fn split_path_query(target: &str) -> (String, HashMap<String, String>) {
    let mut parts = target.splitn(2, '?');
    let path = parts.next().unwrap_or("/").to_string();
    let mut query = HashMap::new();
    if let Some(q) = parts.next() {
        for pair in q.split('&') {
            if pair.is_empty() {
                continue;
            }
            let mut kv = pair.splitn(2, '=');
            let k = url_decode(kv.next().unwrap_or(""));
            let v = url_decode(kv.next().unwrap_or(""));
            query.insert(k, v);
        }
    }
    (path, query)
}

fn url_decode(input: &str) -> String {
    let mut out = Vec::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(a), Some(b)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((a << 4) | b);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(10 + b - b'a'),
        b'A'..=b'F' => Some(10 + b - b'A'),
        _ => None,
    }
}

fn write_json_value(stream: &mut TcpStream, status: u16, value: serde_json::Value) -> Result<()> {
    write_json_value_with_cors(stream, status, value, true)
}

fn write_json_value_with_cors(
    stream: &mut TcpStream,
    status: u16,
    value: serde_json::Value,
    cors: bool,
) -> Result<()> {
    let body = serde_json::to_string_pretty(&value)?;
    write_http(
        stream,
        status,
        "application/json; charset=utf-8",
        &body,
        cors,
    )
}

fn write_http(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
    cors: bool,
) -> Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "OK",
    };
    let cors_headers = if cors {
        "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\n"
    } else {
        ""
    };
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\n{cors_headers}Connection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes())?;
    Ok(())
}
fn take_flag(args: &mut Vec<String>, flag: &str) -> Option<String> {
    let pos = args.iter().position(|a| a == flag)?;
    args.remove(pos);
    if pos >= args.len() {
        None
    } else {
        Some(args.remove(pos))
    }
}
fn help(config: &str) {
    println!("Wallet security: wallet-encrypt | wallet-change-password | wallet-backup | wallet-security-status | wallet-finish-migration");
    println!("Add --unlock-wallet to an interactive signing command. Passwords are never command-line arguments. Node/API services stay locked.");
    println!("QUB Core v1.8.9\nUsage: qubd --config {config} <command>\nCommands: init, info, status-fast, storage-stats, export-chain-json [path], validate, node, sync, peers, peers-raw, preflight, wallet-new, wallet-address, wallet-list, balance, mempool, relay-mempool, block-relay-status, relay-pending-block, tx-delivery-status [txid], relay-pending-txs, send <address> <amount> [fee], send-jin <address> <amount_jin> [fee] [JIN|QUB], send-multi <QUB|JIN> <addr:amount,...> [fee] [JIN|QUB], blast-create <total_qub> <per_claim_qub> <max_claims> [private_code] [fee], blast-claim <QUBBLAST1|txid|vout|code> [claimant-address], convert-jin-token <matrix-address> <amount_jin> [fee] [JIN|QUB], jin-balance [address], jin-sale-list, buy-jin <listing-id> <amount_jin> [fee], qub-jin-infusion, infuse-jin-qub <amount_jin> [fee], melt-qub-jin <amount_qub> [fee] [min_jin], mine [blocks] [address], pool-list, pool-info <pool-id>, pool-create <name> [commission_bps] [capacity_slots] [manager-address] [fee], pool-top-up <pool-id> <extra_capacity_slots> [fee], pool-set-commission <pool-id> <new_commission_bps> [fee], pool-rename <pool-id> <new-name> [fee], pool-join <pool-id> [miner-address], pool-mine <pool-id> [blocks] [miner-address], qns-resolve <name.qub>, qns-price <name.qub>, qns-list [address], qns-register <name.qub> [target-address] [fee], explorer-api [bind], rpc-api [bind]");
}

fn prompt_wallet_password(prompt:&str)->Result<zeroize::Zeroizing<String>> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() {bail!("Wallet passwords require an interactive terminal; do not pass them in arguments, environment variables or scripts");}
    Ok(zeroize::Zeroizing::new(rpassword::prompt_password(prompt)?))
}
fn cmd_wallet_security(settings:&Settings,action:&str)->Result<()> {
    let path=NodePaths::from_settings(settings).wallet_file;
    let context=wallet_context(settings);
    match action {
        "encrypt"|"change"=>{
            eprintln!("Keep the encrypted backup and passphrase separately. There is no password reset. Close other Core processes using this wallet first.");
            let old=if action=="change" {Some(prompt_wallet_password("Current passphrase: ")?)}else{None};
            let password=prompt_wallet_password("New passphrase (at least 12 characters): ")?;
            let confirm=prompt_wallet_password("Repeat new passphrase: ")?;
            if *password!=*confirm {bail!("Passphrases do not match; no file changed");}
            let backup=if let Some(old)=old {change_wallet_password(settings,&old,&password)?}else{encrypt_wallet(settings,&password)?};
            println!("Verified encrypted backup: {}",backup.display());
            println!("Existing addresses preserved. This command ends its unlock session on exit.");
        }
        "backup"=>println!("Encrypted backup: {}",wallet_vault::backup(&path,&context)?.display()),
        "finish"=>{wallet_vault::finish_migration(&path,&context)?;println!("Migration completed after exact legacy-byte comparison.");}
        _=>println!("Wallet protection: {:?}",wallet_security_state(settings)?),
    }
    wallet_vault::lock_all();Ok(())
}
