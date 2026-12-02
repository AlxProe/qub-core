#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

use anyhow::{Context as AnyhowContext, Result};
use eframe::egui;
mod core_wallet_security;
use core_wallet_security::*;
use zeroize::Zeroize;
use qubd::*;
use image::AnimationDecoder;
use qrcode::{QrCode, types::Color as QrColor};
use num_bigint::BigUint;
use num_traits::{One, Zero, ToPrimitive, Num};
use secp256k1::{Secp256k1, SecretKey, PublicKey, Message};
use secp256k1::ecdsa::RecoverableSignature;
use tiny_keccak::{Hasher, Keccak};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::str::FromStr;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
#[path = "../gpu_miner.rs"]
mod gpu_miner;
#[cfg(target_os = "windows")]
#[path = "qub_core/updater.rs"]
mod hf134_updater;

#[cfg(any(target_os = "windows", test))]
#[path = "../gui_audio.rs"]
mod gui_audio;
#[cfg(target_os = "windows")]
#[path = "../gui_audio_windows.rs"]
mod gui_audio_windows;

#[cfg(test)]
#[path = "../hf135_sale_ui_tests.rs"]
mod hf135_sale_ui_tests;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
#[cfg(target_os = "windows")]
use std::process::{Command, Stdio};
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

const APP_TITLE: &str = "QUB Core";
const APP_TITLE_TESTNET: &str = "QUB Core Testnet";
const APP_VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
const BUILD_CONFIG: &str = env!("QUB_BUILD_CONFIG");
const LOGO_PATH: &str = "assets/qubit-coin-logo.png";
const JIN_LOGO_PATH: &str = "assets/jin-coin-logo.png";
const MINED_SOUND_PATH: &str = "assets/mined.mp3";
const NETWORK_MINED_SOUND_PATH: &str = "assets/network-mined.mp3";
const MINING_OFF_ICON_PATH: &str = "assets/mining-off.png";
const MINING_OFF_ICON_WHITE_PATH: &str = "assets/mining-off-white.png";
const MINING_PREP_GIF_PATH: &str = "assets/mining-prep.gif";
const MINING_PREP_GIF_WHITE_PATH: &str = "assets/mining-prep-white.gif";
const MINING_ON_GIF_PATH: &str = "assets/mining-on.gif";
const MINING_ON_GIF_WHITE_PATH: &str = "assets/mining-on-white.gif";
const MINING_ON_SOUND_PATH: &str = "assets/mining-on.mp3";
const ONLINE_ICON_PATH: &str = "assets/online.png";
const OFFLINE_ICON_PATH: &str = "assets/offline.png";
const MINING_ON_SOUND_LOOP_SECS: u64 = 4;
const FONT_PATH: &str = "assets/fonts/Ubuntu-BoldItalic.ttf";
const PREFS_FILE: &str = "data/qub-core-gui-settings.json";
const HF105_POST_UPDATE_RESTART_MARKER: &str = "data/updater/hf99-post-update-restart.flag";
const BLOCK_HISTORY_LIMIT: usize = 32;
const LOCAL_ACTIVE_DOT_SECS: u64 = 14;
const LOCAL_BLOCK_ROLLBACK_WATCH_SECS: u64 = 20 * 60;
const LEGACY_DEFAULT_UPDATE_URL: &str = "https://download.qubit-coin.io/QUB-Core-Latest.exe";
const LEGACY_MAINNET_UPDATE_URL: &str = "https://download.qubit-coin.io/mainnet/QUB-Core-Latest.exe";
const LEGACY_TESTNET_UPDATE_URL: &str = "https://download.qubit-coin.io/testnet/QUB-Core-Latest.exe";
const DEFAULT_MAINNET_UPDATE_URL: &str = "https://download.qubit-coin.io/mainnet/windows-x64/manifest.json";
const DEFAULT_TESTNET_UPDATE_URL: &str = "https://download.qubit-coin.io/testnet/windows-x64/manifest.json";
const DEFAULT_UPDATE_URL: &str = DEFAULT_MAINNET_UPDATE_URL;
const ALLOW_UNSIGNED_MAINNET_UPDATES_LEGACY_POLICY: bool = true;
const UPDATE_CHECK_INTERVAL_SECS: u64 = 60;
// The manifest and installer each have three bounded download attempts. Their
// combined worst-case network budget is a little over 15 minutes, before local
// hashing and bounded Authenticode inspection. Keep the GUI watchdog safely
// above that budget; operation-unique staging paths make even an exceptional
// late worker harmless to a subsequent retry.
const UPDATE_CHECK_WATCHDOG_SECS: u64 = 20 * 60;
const UPDATE_INSTALL_COUNTDOWN_SECS: u64 = 15;
const UPDATE_MANIFEST_MAX_BYTES: u64 = 1_048_576;
const UPDATE_INSTALLER_MAX_BYTES: u64 = 1_073_741_824;
const UPDATE_INSTALL_RESULT_PATH: &str = "data/updater/install-result.txt";
const DEFAULT_WALLET_SYNC_INTERVAL_SECS: u64 = 15;
const HF127_HIGH_POWER_WARNING_PERCENT: u8 = 85;
const ENJIN_MATRIX_METRICS_REFRESH_SECS: u64 = 300;
const ENJIN_MATRIX_JIN_INITIAL_MAX_SUPPLY: u128 = 105_000_000;
const ENJIN_MATRIX_RPC_URLS: &[&str] = &[
    "https://rpc.matrix.blockchain.enjin.io",
    "https://matrix-rpc.enjin.io",
];
const ENJIN_MATRIX_JIN_TOKEN_STORAGE_KEY: &str = "0xfa7484c926e764ee2a64df96876c814599971b5749ac43e0235e41b0d378691884fc0f7cf200fdee9785e65b2cef05e3471100000000000000000000000000003ba80a3778f04ebf45e806d19a05202501000000000000000000000000000000";
const JIN_TOKEN_SUBSCAN_URL: &str = "https://matrix.subscan.io/multitoken_item/4423-1";
const JIN_TOKEN_NFT_IO_URL: &str = "https://nft.io/asset/4423-1";
const QUB_EXPLORER_URL: &str = "https://explorer.qubit-coin.io/";
const USDJ_ETH_BACKING_NOTE: &str = "USDJ is designed as Jinex USD on QUB Chain, backed by USDT + USDC smart contracts on Ethereum through the future bridge.";
const USDJ_BRIDGE_DISABLED_NOTE: &str = "Bridge contracts are not live yet. QUB-chain USDJ/EURJ mint/burn is shown as roadmap UI only.";
const EURJ_ETH_BACKING_NOTE: &str = "EURJ is designed as Jinex EUR, backed by EURC + EURS smart contracts on Ethereum through the same pooled-reserve model as USDJ.";
const XAUJ_ETH_BACKING_NOTE: &str = "XAUJ is designed as Jinex Gold, backed by PAXG + XAUt smart contracts on Ethereum through the same pooled-reserve model as USDJ/EURJ.";
const ETHEREUM_WALLETS_FILE: &str = "data/ethereum-wallets.json";
const ETHEREUM_CHAIN_ID: u64 = 1;
const ETHEREUM_USDC_ADDRESS: &str = "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48";
const ETHEREUM_USDT_ADDRESS: &str = "0xdAC17F958D2ee523a2206206994597C13D831ec7";
const ETHEREUM_EURC_ADDRESS: &str = "0x1aBaEA1f7C830bD89Acc67eC4Af516284b1bC33c";
const ETHEREUM_EURS_ADDRESS: &str = "0xdB25f211AB05b1c97D595516F45794528a807ad8";
const ETHEREUM_PAXG_ADDRESS: &str = "0x45804880De22913dAFE09f4980848ECE6EcbAf78";
const ETHEREUM_XAUT_ADDRESS: &str = "0x68749665FF8D2d112Fa859AA293F07A622782F38";
const ETHEREUM_USDJ_ADDRESS_DEFAULT: &str = "0x458E9D99a1B79EB23819023BBEd39c59098FFE66"; // Official USDJ mainnet token.
const ETHEREUM_USDJ_VAULT_ADDRESS_DEFAULT: &str = "0xf9d43BF71d7bc86baeB0fD3bd09e0151e19460CF"; // Official USDJ ReserveVault.
const ETHEREUM_EURJ_ADDRESS_DEFAULT: &str = "0x8AF433799acc1452eF5582d9423f8162306Fa091"; // Official EURJ mainnet token.
const ETHEREUM_EURJ_VAULT_ADDRESS_DEFAULT: &str = "0x81ca538FF5BfB24b1B228C9039b1EC56643fE5B2"; // Official EURJ ReserveVault.
const ETHEREUM_XAUJ_ADDRESS_DEFAULT: &str = "0xe4F7fd0cC31F215d8Ac1ccb75AA1b166EA49aC6b"; // Official XAUJ mainnet token.
const ETHEREUM_XAUJ_VAULT_ADDRESS_DEFAULT: &str = "0x0761dd9969007dC7A1A9b4F79c9FA3d0FaA84Beb"; // Official XAUJ ReserveVault.
const ETHEREUM_USDJ_BRIDGE_ADDRESS_DEFAULT: &str = ""; // Filled after official USDJ bridge gateway deployment.
const USDJ_BRIDGE_TOLL_BPS: u32 = 100; // 1% QUB-side protocol toll.
const QUB_USDJ_BRIDGE_PROTOCOL_ADDRESS: &str = "qub1a229a209ca3fc2b3066f6f31d4b27c9d663c46959346d1";
const ETHEREUM_DEFAULT_RPC_URLS: &[&str] = &[
    "https://ethereum-rpc.publicnode.com",
    "https://eth.llamarpc.com",
    "https://cloudflare-eth.com",
];
const ETHEREUM_ERC20_TRANSFER_SELECTOR: &str = "a9059cbb";
const ETHEREUM_ERC20_BALANCE_OF_SELECTOR: &str = "70a08231";
const FIATJ_DECIMALS: u32 = 6;
const GOLDJ_DECIMALS: u32 = 18;
const FIATJ_INFUSE_GAS_LIMIT: u64 = 220_000;
const FIATJ_MELT_GAS_LIMIT: u64 = 190_000;
const FIATJ_APPROVE_GAS_LIMIT: u64 = 70_000;



static HF105_CATCHUP_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static HF105_CATCHUP_STARTED_MS: AtomicU64 = AtomicU64::new(0);
static HF130_CATCHUP_MANUAL_PENDING: AtomicBool = AtomicBool::new(false);
static HF129_SNAPSHOT_CAPTURE_SEQ: AtomicU64 = AtomicU64::new(0);
#[cfg(target_os = "windows")]
static HF128_UPDATE_TEMP_NONCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Default)]
struct Hf129CatchupOutcome {
    epoch: u64,
    terminal: String,
    reason: String,
    writer_acquired: bool,
    writer_busy: bool,
    active_writer: String,
    progressed: bool,
    fresh_at_tip: bool,
    before_height: u32,
    target_height: u32,
    after_height: u32,
    after_tip_hash: String,
    error: String,
}

fn hf129_catchup_outcome_slot() -> &'static Mutex<Option<Hf129CatchupOutcome>> {
    static SLOT: OnceLock<Mutex<Option<Hf129CatchupOutcome>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

fn hf129_publish_catchup_outcome(outcome: Hf129CatchupOutcome) {
    if let Ok(mut slot) = hf129_catchup_outcome_slot().lock() {
        *slot = Some(outcome);
    }
}

fn hf129_latest_catchup_outcome() -> Option<Hf129CatchupOutcome> {
    hf129_catchup_outcome_slot()
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
}

fn hf129_snapshot_capture_gate() -> &'static Mutex<()> {
    static GATE: OnceLock<Mutex<()>> = OnceLock::new();
    GATE.get_or_init(|| Mutex::new(()))
}

fn hf129_snapshot_capture_is_newer(last_applied: u64, candidate: u64) -> bool {
    candidate > last_applied
}

fn hf129_preserve_newer_snapshot_head(current: &ChainSnapshot, incoming: &mut ChainSnapshot) {
    incoming.head_capture_seq = current.head_capture_seq;
    incoming.height = current.height;
    incoming.best_hash = current.best_hash.clone();
    incoming.recent_blocks = current.recent_blocks.clone();
    incoming.recent_avg_10_secs = current.recent_avg_10_secs;
    incoming.recent_avg_20_secs = current.recent_avg_20_secs;
    incoming.daa_observation = current.daa_observation.clone();
    incoming.mempool_txs = current.mempool_txs;
    incoming.spendable = current.spendable.clone();
    incoming.immature = current.immature.clone();
    incoming.total = current.total.clone();
    incoming.block_reward = current.block_reward.clone();
    incoming.qub_jin_infusion_active = current.qub_jin_infusion_active;

    // Peer visibility is not an independently sequenced lane. Preserve the
    // highest paired observation, never a height with a hash from another tip.
    if current.known_network_height > incoming.known_network_height
        || (current.known_network_height == incoming.known_network_height
            && !current.known_network_hash.trim().is_empty())
    {
        incoming.known_network_height = current.known_network_height;
        incoming.known_network_hash = current.known_network_hash.clone();
    }
    incoming.direct_network_height = incoming
        .direct_network_height
        .max(current.direct_network_height);
}

fn hf131_peer_tip_for_display(peer: &p2p::P2PPeerStatus) -> Option<(u32, String)> {
    if !peer.reachable || peer.seen_age_secs.unwrap_or(u64::MAX) > 30
        || peer.error.as_deref().map(|error| !error.trim().is_empty()).unwrap_or(false)
    {
        return None;
    }
    let height = peer.height?;
    let hash = peer.tip_hash.as_deref()?.trim();
    Hash256::from_hex(hash).ok()?;
    Some((height, hash.to_string()))
}

fn hf85_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX as u128) as u64
}

fn hf85_catchup_epoch() -> u64 {
    hf129_latest_catchup_outcome()
        .map(|outcome| outcome.epoch)
        .unwrap_or(0)
}

fn hf85_catchup_running() -> bool {
    HF105_CATCHUP_IN_FLIGHT.load(Ordering::SeqCst)
}

fn hf85_catchup_elapsed_secs() -> u64 {
    let started = HF105_CATCHUP_STARTED_MS.load(Ordering::SeqCst);
    if started == 0 { return 0; }
    hf85_now_ms().saturating_sub(started) / 1000
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hf130CatchupRequest {
    Automatic,
    AutomaticDeep,
    ManualRepair,
}

fn spawn_hf85_catchup_pulse(config_path: String, force: bool) {
    spawn_hf130_catchup_pulse(config_path, if force {
        Hf130CatchupRequest::ManualRepair
    } else {
        Hf130CatchupRequest::Automatic
    });
}

fn hf130_queue_manual_repair(pending: &AtomicBool, request: Hf130CatchupRequest) {
    // Periodic automatic requests must never extend an in-flight request.
    if request == Hf130CatchupRequest::ManualRepair {
        pending.store(true, Ordering::SeqCst);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hf130GuiCatchupRoute {
    Disabled,
    PublicAuto,
    PublicRepair,
    RegtestPeers,
    RegtestLocal,
}

fn hf130_gui_catchup_route(settings: &Settings, run_deep: bool) -> Result<Hf130GuiCatchupRoute> {
    if !settings.p2p.enabled {
        return Ok(Hf130GuiCatchupRoute::Disabled);
    }
    match settings.network.name.as_str() {
        "mainnet" | "testnet" if run_deep => Ok(Hf130GuiCatchupRoute::PublicRepair),
        "mainnet" | "testnet" => Ok(Hf130GuiCatchupRoute::PublicAuto),
        "regtest" if run_deep => Ok(Hf130GuiCatchupRoute::RegtestPeers),
        "regtest" => Ok(Hf130GuiCatchupRoute::RegtestLocal),
        name => anyhow::bail!("GUI Sync does not support network {name}"),
    }
}

fn hf134_gui_startup_pending(settings: &Settings, route: Hf130GuiCatchupRoute) -> bool {
    matches!(route, Hf130GuiCatchupRoute::PublicAuto | Hf130GuiCatchupRoute::PublicRepair)
        && live_chain_arc(settings).is_none()
}

fn hf130_run_gui_catchup(settings: &Settings, run_deep: bool) -> Result<p2p::P2PSyncReport> {
    let route = hf130_gui_catchup_route(settings, run_deep)?;
    // The embedded node publishes its live owner only after full validation.
    // Starting a second replay from this GUI worker wastes CPU/memory and can
    // hold the catch-up writer for the entire startup. CLI sync remains usable
    // without an embedded node. GUI seed discovery is an independent reader.
    if hf134_gui_startup_pending(settings, route) {
        return Ok(p2p::P2PSyncReport {
            terminal: "waiting-startup-validation".to_string(),
            sync_reason: "startup-validation".to_string(),
            ..Default::default()
        });
    }
    match route {
        Hf130GuiCatchupRoute::PublicRepair => p2p::hf110_deep_official_repair(settings, 420_000),
        Hf130GuiCatchupRoute::PublicAuto => p2p::hf90_auto_catchup(settings, 240_000),
        Hf130GuiCatchupRoute::RegtestPeers => {
            // The existing P2P path validates network, PoW and fork choice and
            // shares the canonical writer/deadline. Regtest has no public seed
            // fallback. Its peer observation is not an official canonical proof.
            let mut report = p2p::sync_quick(settings, settings.p2p.max_outbound_peers.min(8), 60_000)?;
            report.sync_reason = "regtest-peer-sync".to_string();
            Ok(report)
        }
        Hf130GuiCatchupRoute::RegtestLocal => Ok(p2p::P2PSyncReport {
            // Keep controlled regtest gaps intact until an explicit Sync click.
            terminal: "local-only".to_string(),
            sync_reason: "regtest-local-only".to_string(),
            ..Default::default()
        }),
        Hf130GuiCatchupRoute::Disabled => Ok(p2p::P2PSyncReport {
            terminal: "p2p-disabled".to_string(),
            sync_reason: "p2p-disabled".to_string(),
            ..Default::default()
        }),
    }
}

fn spawn_hf130_catchup_pulse(config_path: String, request: Hf130CatchupRequest) {
        // Compile-time fixture isolation; absent from production builds.
        if cfg!(feature = "hf189-review") { return; }
    hf130_queue_manual_repair(&HF130_CATCHUP_MANUAL_PENDING, request);
    if HF105_CATCHUP_IN_FLIGHT
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    HF105_CATCHUP_STARTED_MS.store(hf85_now_ms(), Ordering::SeqCst);
    thread::spawn(move || {
        let mut startup_deferred = false;
        // One initial pass plus one coalesced explicit manual request. Automatic
        // timers cannot create a third pass, even when a pass lasts minutes.
        for pass in 0..2 {
            let manual = HF130_CATCHUP_MANUAL_PENDING.swap(false, Ordering::SeqCst);
            let run_deep = manual || (pass == 0 && request != Hf130CatchupRequest::Automatic);
            let reason = if manual { "manual-deep-repair" }
                else if run_deep { "auto-deep-repair" } else { "auto" };
            let result = std::panic::catch_unwind(|| -> Result<p2p::P2PSyncReport> {
                let settings = load_gui_settings(&config_path)?;
                hf130_run_gui_catchup(&settings, run_deep)
            });
            let mut outcome = match result {
                Ok(Ok(report)) => Hf129CatchupOutcome {
                    terminal: report.terminal.clone(),
                    reason: if report.sync_reason.starts_with("regtest-") || report.terminal == "p2p-disabled" {
                        report.sync_reason.clone()
                    } else { reason.to_string() },
                    writer_acquired: report.writer_acquired,
                    writer_busy: report.writer_busy,
                    active_writer: report.active_writer,
                    progressed: report.progressed,
                    fresh_at_tip: report.fresh_at_tip,
                    before_height: report.before_height,
                    target_height: report.best_peer_height,
                    after_height: report.height,
                    after_tip_hash: report.tip_hash,
                    ..Default::default()
                },
                Ok(Err(err)) => Hf129CatchupOutcome {
                    terminal: "failed".to_string(), reason: reason.to_string(),
                    error: format!("{err:#}"), ..Default::default()
                },
                Err(_) => Hf129CatchupOutcome {
                    terminal: "failed".to_string(), reason: reason.to_string(),
                    error: "catch-up worker panicked".to_string(), ..Default::default()
                },
            };
            outcome.epoch = hf85_catchup_epoch().saturating_add(1);
            startup_deferred = outcome.terminal == "waiting-startup-validation";
            // Publish every pass, including a busy/failed manual repair. A busy
            // deadline is an outcome, not permission to restart it forever.
            hf129_publish_catchup_outcome(outcome);
            if startup_deferred {
                // Retain one explicit request for the normal timer after the
                // node is ready. Never recursively retry a deferred startup.
                if run_deep { HF130_CATCHUP_MANUAL_PENDING.store(true, Ordering::SeqCst); }
                break;
            }
            if !HF130_CATCHUP_MANUAL_PENDING.load(Ordering::SeqCst) { break; }
            HF105_CATCHUP_STARTED_MS.store(hf85_now_ms(), Ordering::SeqCst);
        }
        HF105_CATCHUP_IN_FLIGHT.store(false, Ordering::SeqCst);
        // Close the handoff race for a real click; do not enqueue another click.
        if !startup_deferred && HF130_CATCHUP_MANUAL_PENDING.load(Ordering::SeqCst) {
            spawn_hf130_catchup_pulse(config_path, Hf130CatchupRequest::Automatic);
        }
    });
}

fn hf130_recapture_head<T: Clone>(
    prior: &T,
    prior_seq: u64,
    read: impl FnOnce() -> Result<T>,
    next_seq: impl FnOnce() -> u64,
) -> (T, u64) {
    match read() {
        Ok(head) => (head, next_seq()),
        Err(_) => (prior.clone(), prior_seq),
    }
}


fn hf132_snapshot_reader_gate() -> &'static Arc<AtomicBool> {
    static GATE: OnceLock<Arc<AtomicBool>> = OnceLock::new();
    GATE.get_or_init(|| Arc::new(AtomicBool::new(false)))
}

struct Hf132SnapshotReaderLease(Arc<AtomicBool>);

impl Drop for Hf132SnapshotReaderLease {
    fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); }
}

fn hf88_snapshot_worker_running() -> bool {
    hf132_snapshot_reader_gate().load(Ordering::SeqCst)
}

fn hf132_spawn_snapshot_reader<T: Send + 'static>(
    gate: Arc<AtomicBool>,
    read: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<Option<mpsc::Receiver<std::result::Result<T, String>>>> {
    if gate.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return Ok(None);
    }
    let lease = Hf132SnapshotReaderLease(gate);
    let (tx, rx) = mpsc::channel();
    // The captured lease also releases admission if the OS refuses the thread.
    thread::Builder::new().name("qub-snapshot-reader".to_string()).spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read))
            .unwrap_or_else(|_| Err(anyhow::anyhow!("QUB Core snapshot worker panicked")))
            .map_err(|err| format!("{err:#}"));
        drop(lease);
        let _ = tx.send(result);
    })?;
    Ok(Some(rx))
}

fn hf132_observed_sync_fraction(local: u32, known: u32) -> f32 {
    if known == 0 { 0.0 } else { (local as f32 / known as f32).clamp(0.0, 1.0) }
}

fn hf132_recent_sync_rate(rate: f32, sample_age: Duration) -> f32 {
    if sample_age <= Duration::from_secs(30) { rate } else { 0.0 }
}

fn hf132_snapshot_read_deferred(error: &str) -> bool {
    error.starts_with("live chain snapshot is busy;")
        || error.starts_with("chain initialization is busy;")
}

const UI_ICON_NAMES: &[&str] = &[
    "mining-controls", "start-mining", "stop-mining", "cpu", "gpu",
    "wallet-address", "send", "success", "failed", "qub", "jin", "register-qub",
    "danger-zone", "delete-local-private-keys", "benchmark", "settings",
    "dark", "light", "sync", "live-chain-data", "network", "height", "best-block",
    "mempool-tx", "spendable", "immature", "total-wallet", "wallet-keys",
    "coinbase-maturity", "block-target", "next-reward", "halving-interval",
    "pow-bits", "p2p-peers", "qns", "data-dir", "miner-telemetry", "hashrate",
    "total-hashes", "cpu-workers", "duty", "target-block", "peers-block-stream",
    "web-map", "list", "peers-other-miners", "recent-global-blocks",
    "your-pending-mined-block", "your-confirmed-mined-block", "updates-available", "check-now", "install-and-restart",
    "online", "offline", "verified", "qr", "qr-scan", "i",
    "address-balances", "crypto", "stablecoins", "import-private-key", "buy", "sell", "offer",
    "melt", "infuse", "convert", "jin-token", "usd", "eur", "gold", "usdj", "usdt", "usdc", "eurj", "eurc", "eurs", "xauj", "paxg", "xaut", "eth", "enj", "subscan-logo", "nft-io-logo", "auction", "list-asset",
    "pools", "create-pool", "join-pool", "pool-capacity", "pool-commission",
    "to-right", "to-left", "full-to-right", "full-to-left", "qub-explorer",
];


fn build_channel() -> &'static str {
    if BUILD_CONFIG.eq_ignore_ascii_case("testnet") { "testnet" } else { "mainnet" }
}

fn app_title() -> &'static str {
    if build_channel() == "testnet" { APP_TITLE_TESTNET } else { APP_TITLE }
}


fn qub_explorer_route_url(route: &str) -> String {
    let clean = route.trim().trim_start_matches('/').trim_start_matches("#/");
    if clean.is_empty() {
        QUB_EXPLORER_URL.to_string()
    } else {
        format!("{}#/{}", QUB_EXPLORER_URL, clean)
    }
}

fn qub_explorer_entity_url(kind: &str, id: &str) -> String {
    let id = id.trim();
    if id.is_empty() { QUB_EXPLORER_URL.to_string() } else { qub_explorer_route_url(&format!("{}/{}", kind.trim_matches('/'), id)) }
}

fn default_config_path() -> String {
    cli_config_path().unwrap_or_else(|| {
        if build_channel() == "testnet" { "config/testnet.toml".to_string() } else { "config/mainnet.toml".to_string() }
    })
}

fn default_update_url() -> &'static str {
    if build_channel() == "testnet" { DEFAULT_TESTNET_UPDATE_URL } else { DEFAULT_MAINNET_UPDATE_URL }
}

fn default_setup_profile() -> SetupProfile {
    if build_channel() == "testnet" { SetupProfile::Testnet } else { SetupProfile::Mainnet }
}

#[cfg(all(feature = "hf189-review", not(debug_assertions)))]
compile_error!("hf189-review is a private debug-only fixture; never distribute it as a release");
#[cfg(feature = "hf189-review")]
#[path = "qub_core/hf189_review.rs"]
mod hf189_review;

fn main() -> eframe::Result<()> {
    #[cfg(feature = "hf189-review")]
    return hf189_review::run();
    #[cfg(target_os = "windows")]
    {
        let mut args = std::env::args_os().skip(1);
        if args.next().as_deref() == Some(std::ffi::OsStr::new(hf134_updater::HELPER_FLAG)) {
            let code = args.next().map(PathBuf::from)
                .map(|path| if hf134_updater::helper_main(&path).is_ok() { 0 } else { 1 }).unwrap_or(2);
            // Helper mode never initializes a window/GPU or the node.
            std::process::exit(code);
        }
    }
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!("{} {}", app_title(), APP_VERSION))
        .with_inner_size([1220.0, 820.0])
        .with_min_inner_size([980.0, 680.0]);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let result = eframe::run_native(
        app_title(),
        options,
        Box::new(|cc| Ok(Box::new(QubCoreApp::new(cc)))),
    );
    shutdown_core_audio();
    result
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
enum ThemeChoice {
    System,
    Dark,
    Light,
}

impl Default for ThemeChoice {
    fn default() -> Self { Self::Dark }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum UiLanguage {
    EnUs,
    ElGr,
    FrFr,
    DeDe,
    EsEs,
    ZhCn,
    JaJp,
    KoKr,
}

impl UiLanguage {
    const ALL: [UiLanguage; 8] = [Self::EnUs, Self::ElGr, Self::FrFr, Self::DeDe, Self::EsEs, Self::ZhCn, Self::JaJp, Self::KoKr];
    fn code(&self) -> &'static str {
        match self {
            Self::EnUs => "en-US",
            Self::ElGr => "el-GR",
            Self::FrFr => "fr-FR",
            Self::DeDe => "de-DE",
            Self::EsEs => "es-ES",
            Self::ZhCn => "zh-CN",
            Self::JaJp => "ja-JP",
            Self::KoKr => "ko-KR",
        }
    }
    fn label(&self) -> &'static str {
        match self {
            Self::EnUs => "English",
            Self::ElGr => "Greek",
            Self::FrFr => "French",
            Self::DeDe => "German",
            Self::EsEs => "Spanish",
            Self::ZhCn => "Chinese",
            Self::JaJp => "Japanese",
            Self::KoKr => "Korean",
        }
    }
    fn flag_icon(&self) -> &'static str {
        match self {
            Self::EnUs => "flag-en-US",
            Self::ElGr => "flag-el-GR",
            Self::FrFr => "flag-fr-FR",
            Self::DeDe => "flag-de-DE",
            Self::EsEs => "flag-es-ES",
            Self::ZhCn => "flag-zh-CN",
            Self::JaJp => "flag-ja-JP",
            Self::KoKr => "flag-ko-KR",
        }
    }
    fn from_system_hint(raw: &str) -> Self {
        let raw = raw.to_ascii_lowercase().replace('_', "-");
        if raw.starts_with("el") { Self::ElGr }
        else if raw.starts_with("fr") { Self::FrFr }
        else if raw.starts_with("de") { Self::DeDe }
        else if raw.starts_with("es") { Self::EsEs }
        else if raw.starts_with("zh") || raw.contains("chinese") { Self::ZhCn }
        else if raw.starts_with("ja") || raw.contains("japanese") { Self::JaJp }
        else if raw.starts_with("ko") || raw.contains("korean") { Self::KoKr }
        else { Self::EnUs }
    }
}

impl Default for UiLanguage {
    fn default() -> Self { default_ui_language() }
}

fn default_ui_language() -> UiLanguage {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("powershell.exe");
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", "[System.Globalization.CultureInfo]::CurrentUICulture.Name"]);
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !raw.is_empty() { return UiLanguage::from_system_hint(&raw); }
            }
        }
    }
    let raw = std::env::var("LANG")
        .or_else(|_| std::env::var("LANGUAGE"))
        .or_else(|_| std::env::var("LC_ALL"))
        .unwrap_or_default();
    UiLanguage::from_system_hint(&raw)
}


#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum PeerViewMode {
    Web,
    List,
}

impl Default for PeerViewMode {
    fn default() -> Self { Self::Web }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum AutoMiningMode {
    Solo,
    Pool,
}

impl Default for AutoMiningMode {
    fn default() -> Self { Self::Solo }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MiningPhase {
    Off,
    Preparing,
    Mining,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum SetupProfile {
    RegtestLan,
    Testnet,
    Mainnet,
}

impl Default for SetupProfile {
    fn default() -> Self { Self::Mainnet }
}

impl SetupProfile {
    fn label(&self) -> &'static str {
        match self {
            Self::RegtestLan => "Regtest-LAN rehearsal",
            Self::Testnet => "Public testnet",
            Self::Mainnet => "Mainnet production",
        }
    }
    fn template_config(&self) -> &'static str {
        match self {
            Self::RegtestLan => "config/regtest-lan.toml",
            Self::Testnet => "config/testnet.toml",
            Self::Mainnet => "config/mainnet.toml",
        }
    }
    fn generated_config(&self) -> &'static str {
        match self {
            Self::RegtestLan => "config/qub-core-regtest-lan.toml",
            Self::Testnet => "config/qub-core-testnet.toml",
            Self::Mainnet => "config/qub-core-mainnet.toml",
        }
    }
}

#[derive(Debug, Clone, Default)]
struct PeerUiStatus {
    addr: String,
    reachable: bool,
    global_live: bool,
    height: Option<u32>,
    tip_hash: String,
    user_agent: String,
    error: String,
    node_id: String,
    observed_addr: String,
    listen_addr: String,
    role: String,
    miner_address: String,
    last_seen_unix: Option<u64>,
    seen_age_secs: Option<u64>,
    qns_names: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct SnapshotBlock {
    height: u32,
    hash: String,
    txs: usize,
    reward: String,
    time: u32,
    first_seen_unix: u32,
    canonical: bool,
    local: bool,
    miner_address: String,
    miner_qns: Vec<String>,
    pool_block: bool,
    pool_id: String,
    pool_name: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum ActivityTypeFilter { All, Transfer, Mining, QnsRegistration, Library, Infusion, Melt, Conversion }
impl Default for ActivityTypeFilter { fn default() -> Self { Self::All } }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum ActivityStatusFilter { All, Mempool, Confirmed, Immature, PendingDecision, Matured }
impl Default for ActivityStatusFilter { fn default() -> Self { Self::All } }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum ActivityDirectionFilter { All, Incoming, Outgoing }
impl Default for ActivityDirectionFilter { fn default() -> Self { Self::All } }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum ActivityAssetFilter { All, Qub, Jin }
impl Default for ActivityAssetFilter { fn default() -> Self { Self::All } }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum BalanceTab { Crypto, Qns }
impl Default for BalanceTab { fn default() -> Self { Self::Crypto } }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum JinBalanceSubTab { Coin, Token }
impl Default for JinBalanceSubTab { fn default() -> Self { Self::Coin } }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum UsdjBalanceSubTab { Usdj, Usdt, Usdc }
impl Default for UsdjBalanceSubTab { fn default() -> Self { Self::Usdj } }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum EurjBalanceSubTab { Eurj, Eurc, Eurs }
impl Default for EurjBalanceSubTab { fn default() -> Self { Self::Eurj } }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum XaujBalanceSubTab { Xauj, Paxg, Xaut }
impl Default for XaujBalanceSubTab { fn default() -> Self { Self::Xauj } }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum StablecoinFamily { Usd, Eur, Gold }
impl StablecoinFamily {
    fn icon(&self) -> &'static str { match self { Self::Usd => "usd", Self::Eur => "eur", Self::Gold => "gold" } }
    fn label(&self) -> &'static str { match self { Self::Usd => "USD", Self::Eur => "EUR", Self::Gold => "Gold" } }
    fn token_symbol(&self) -> &'static str { match self { Self::Usd => "USDJ", Self::Eur => "EURJ", Self::Gold => "XAUJ" } }
    fn token_icon(&self) -> &'static str { match self { Self::Usd => "usdj", Self::Eur => "eurj", Self::Gold => "xauj" } }
    fn token_decimals(&self) -> u32 { match self { Self::Gold => GOLDJ_DECIMALS, Self::Usd | Self::Eur => FIATJ_DECIMALS } }
}
fn default_stablecoin_family() -> StablecoinFamily {
    match default_ui_language() {
        UiLanguage::ElGr | UiLanguage::FrFr | UiLanguage::DeDe | UiLanguage::EsEs => StablecoinFamily::Eur,
        _ => StablecoinFamily::Usd,
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
enum EthereumAsset { Eth, Usdt, Usdc, Usdj, Eurc, Eurs, Eurj, Paxg, Xaut, Xauj }
impl EthereumAsset {
    fn symbol(&self) -> &'static str { match self { Self::Eth => "ETH", Self::Usdt => "USDT", Self::Usdc => "USDC", Self::Usdj => "USDJ", Self::Eurc => "EURC", Self::Eurs => "EURS", Self::Eurj => "EURJ", Self::Paxg => "PAXG", Self::Xaut => "XAUt", Self::Xauj => "XAUJ" } }
    fn icon(&self) -> &'static str { match self { Self::Eth => "eth", Self::Usdt => "usdt", Self::Usdc => "usdc", Self::Usdj => "usdj", Self::Eurc => "eurc", Self::Eurs => "eurs", Self::Eurj => "eurj", Self::Paxg => "paxg", Self::Xaut => "xaut", Self::Xauj => "xauj" } }
    fn decimals(&self) -> u32 { match self { Self::Eth => 18, Self::Eurs => 2, Self::Paxg | Self::Xauj => 18, Self::Usdt | Self::Usdc | Self::Usdj | Self::Eurc | Self::Eurj | Self::Xaut => 6 } }
    fn gas_limit(&self) -> u64 { match self { Self::Eth => 21_000, _ => 75_000 } }
    fn family(&self) -> Option<StablecoinFamily> { match self { Self::Usdt | Self::Usdc | Self::Usdj => Some(StablecoinFamily::Usd), Self::Eurc | Self::Eurs | Self::Eurj => Some(StablecoinFamily::Eur), Self::Paxg | Self::Xaut | Self::Xauj => Some(StablecoinFamily::Gold), Self::Eth => None } }
    fn reserve_asset_id(&self) -> u8 { match self { Self::Usdc | Self::Eurs | Self::Xaut => 1, _ => 0 } }
}
impl Default for EthereumAsset { fn default() -> Self { Self::Eth } }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EthereumSendMode { Single, Multi }

#[derive(Debug, Clone)]
struct EthereumSendRow { recipient: String, amount: String }
impl Default for EthereumSendRow { fn default() -> Self { Self { recipient: String::new(), amount: String::new() } } }

#[derive(Clone, Serialize, Deserialize)]
struct EthereumWalletEntry {
    address: String,
    private_key_hex: String,
    label: String,
    created_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EthereumWalletBook {
    wallets: Vec<EthereumWalletEntry>,
    selected_index: usize,
    rpc_url: String,
    chain_id: u64,
    #[serde(skip)]
    loaded_digest: Option<String>,
}
impl Default for EthereumWalletBook {
    fn default() -> Self { Self { wallets: Vec::new(), selected_index: 0, rpc_url: ETHEREUM_DEFAULT_RPC_URLS[0].to_string(), chain_id: ETHEREUM_CHAIN_ID, loaded_digest: None } }
}

#[derive(Debug, Clone)]
struct EthereumBalanceState {
    eth: String,
    usdt: String,
    usdc: String,
    usdj_eth: String,
    usdt_reserve: String,
    usdc_reserve: String,
    eurc: String,
    eurs: String,
    eurj_eth: String,
    eurc_reserve: String,
    eurs_reserve: String,
    paxg: String,
    xaut: String,
    xauj_eth: String,
    paxg_reserve: String,
    xaut_reserve: String,
    reserve_status: String,
    eur_reserve_status: String,
    gold_reserve_status: String,
    status: String,
    updated_at: Option<Instant>,
}
impl Default for EthereumBalanceState {
    fn default() -> Self {
        Self {
            eth: "-".to_string(),
            usdt: "-".to_string(),
            usdc: "-".to_string(),
            usdj_eth: "-".to_string(),
            usdt_reserve: "-".to_string(),
            usdc_reserve: "-".to_string(),
            eurc: "-".to_string(),
            eurs: "-".to_string(),
            eurj_eth: "-".to_string(),
            eurc_reserve: "-".to_string(),
            eurs_reserve: "-".to_string(),
            paxg: "-".to_string(),
            xaut: "-".to_string(),
            xauj_eth: "-".to_string(),
            paxg_reserve: "-".to_string(),
            xaut_reserve: "-".to_string(),
            reserve_status: "USDJ contracts not configured".to_string(),
            eur_reserve_status: "EURJ contracts not configured".to_string(),
            gold_reserve_status: "XAUJ contracts not configured".to_string(),
            status: "Not fetched yet".to_string(),
            updated_at: None,
        }
    }
}

#[derive(Clone)]
struct EthereumWalletDialog {
    import_private_key: String,
    import_label: String,
    message: String,
}
impl Drop for EthereumWalletDialog { fn drop(&mut self) {self.import_private_key.zeroize();} }
impl Default for EthereumWalletDialog {
    fn default() -> Self { Self { import_private_key: String::new(), import_label: "Ethereum wallet".to_string(), message: String::new() } }
}

#[derive(Debug, Clone)]
struct EthereumSendDialog {
    open: bool,
    asset: EthereumAsset,
    mode: EthereumSendMode,
    recipient: String,
    amount: String,
    multi_entries: String,
    multi_rows: Vec<EthereumSendRow>,
    gas_price_gwei: String,
    status: SendDialogStatus,
    txid: String,
    message: String,
}
impl Default for EthereumSendDialog {
    fn default() -> Self {
        Self { open: false, asset: EthereumAsset::Eth, mode: EthereumSendMode::Single, recipient: String::new(), amount: "0".to_string(), multi_entries: String::new(), multi_rows: vec![EthereumSendRow::default()], gas_price_gwei: String::new(), status: SendDialogStatus::Editing, txid: String::new(), message: String::new() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UsdjVaultMode { Infuse, Melt }

#[derive(Debug, Clone)]
struct UsdjVaultDialog {
    open: bool,
    mode: UsdjVaultMode,
    asset: EthereumAsset,
    amount: String,
    receiver: String,
    gas_price_gwei: String,
    status: SendDialogStatus,
    txid: String,
    message: String,
}
impl Default for UsdjVaultDialog {
    fn default() -> Self {
        Self {
            open: false,
            mode: UsdjVaultMode::Infuse,
            asset: EthereumAsset::Usdt,
            amount: "0".to_string(),
            receiver: String::new(),
            gas_price_gwei: String::new(),
            status: SendDialogStatus::Editing,
            txid: String::new(),
            message: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QubJinMode { Infuse, Melt }

impl QubJinMode {
    fn title(&self) -> &'static str { match self { Self::Infuse => "Infuse JIN into QUB", Self::Melt => "Melt QUB for JIN" } }
    fn action_label(&self) -> &'static str { match self { Self::Infuse => "Infuse", Self::Melt => "Melt" } }
    fn icon(&self) -> &'static str { match self { Self::Infuse => "infuse", Self::Melt => "melt" } }
    fn pending_label(&self) -> &'static str { match self { Self::Infuse => "JIN infusion", Self::Melt => "QUB melt" } }
}

#[derive(Debug, Clone)]
struct QubJinDialog {
    open: bool,
    mode: QubJinMode,
    amount: String,
    fee: String,
    min_jin: String,
    status: SendDialogStatus,
    txid: String,
    message: String,
    relayed_to_peers: usize,
    local_mempooltx: usize,
    preview_key: String,
    preview_lines: Vec<String>,
    last_checked_height: u32,
}

impl Default for QubJinDialog {
    fn default() -> Self {
        Self {
            open: false,
            mode: QubJinMode::Infuse,
            amount: "0".to_string(),
            fee: "0.00001".to_string(),
            min_jin: String::new(),
            status: SendDialogStatus::Editing,
            txid: String::new(),
            message: String::new(),
            relayed_to_peers: 0,
            local_mempooltx: 0,
            preview_key: String::new(),
            preview_lines: Vec::new(),
            last_checked_height: 0,
        }
    }
}

#[derive(Debug)]
enum QubJinPreviewEvent {
    Ready { key: String, lines: Vec<String> },
    Failed { key: String, message: String },
}


#[derive(Debug)]
enum EthereumWalletEvent {
    Balance { eth: String, usdt: String, usdc: String, usdj_eth: String, usdt_reserve: String, usdc_reserve: String, eurc: String, eurs: String, eurj_eth: String, eurc_reserve: String, eurs_reserve: String, paxg: String, xaut: String, xauj_eth: String, paxg_reserve: String, xaut_reserve: String, reserve_status: String, eur_reserve_status: String, gold_reserve_status: String, status: String },
    SendCreated { txids: Vec<String>, message: String },
    UsdjActionCreated { txids: Vec<String>, message: String },
    Failed(String),
}

#[derive(Debug, Clone, Default)]
struct AddressActivityEntry {
    txid: String,
    activity_type: String,
    status: String,
    direction: String,
    amount: String,
    fee: String,
    height: Option<u32>,
    confirmations: u32,
    time: u32,
    counterparty: String,
    details: String,
    qns_name: String,
}

impl AddressActivityEntry {
    fn matches_type(&self, filter: ActivityTypeFilter) -> bool {
        match filter {
            ActivityTypeFilter::All => true,
            ActivityTypeFilter::Transfer => self.activity_type == "Transfer",
            ActivityTypeFilter::Mining => self.activity_type == "Mining",
            ActivityTypeFilter::QnsRegistration => self.activity_type == "QNS Registration",
            ActivityTypeFilter::Library => self.activity_type == "Library",
            ActivityTypeFilter::Infusion => self.activity_type == "Infusion",
            ActivityTypeFilter::Melt => self.activity_type == "Melt",
            ActivityTypeFilter::Conversion => self.activity_type == "Conversion",
        }
    }
    fn matches_status(&self, filter: ActivityStatusFilter) -> bool {
        match filter {
            ActivityStatusFilter::All => true,
            ActivityStatusFilter::Mempool => self.status == "Mempool",
            ActivityStatusFilter::Confirmed => self.status == "Confirmed",
            ActivityStatusFilter::Immature => self.status == "Immature",
            ActivityStatusFilter::PendingDecision => self.status == "Pending Decision",
            ActivityStatusFilter::Matured => self.status == "Matured",
        }
    }
    fn matches_direction(&self, filter: ActivityDirectionFilter) -> bool {
        match filter {
            ActivityDirectionFilter::All => true,
            ActivityDirectionFilter::Incoming => self.direction == "Incoming",
            ActivityDirectionFilter::Outgoing => self.direction == "Outgoing",
        }
    }
    fn matches_asset(&self, filter: ActivityAssetFilter) -> bool {
        let amount = self.amount.to_ascii_uppercase();
        let fee = self.fee.to_ascii_uppercase();
        match filter {
            ActivityAssetFilter::All => true,
            ActivityAssetFilter::Qub => amount.contains("QUB") || fee.contains("QUB"),
            ActivityAssetFilter::Jin => amount.contains("JIN") || fee.contains("JIN"),
        }
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct GuiPrefs {
    config_path: String,
    payout_address: String,
    cpu_percent: u8,
    gpu_percent: u8,
    /// HF127/v1.8.3: zero uses the automatic logical-CPU plan; non-zero is an
    /// explicit user-selected worker count with no QUB Core software ceiling.
    cpu_worker_override: usize,
    /// Zero uses safe GPU auto-tuning; non-zero is the exact OpenCL work-item
    /// batch requested per selected device.
    gpu_work_items_override: usize,
    /// Session-only acknowledgement. It is deliberately not persisted: every
    /// QUB Core launch requires an explicit confirmation before high-power mode.
    #[serde(skip)]
    confirm_unrestricted_mining_risk: bool,
    gpu_device_selector: String,
    theme: ThemeChoice,
    language: UiLanguage,
    auto_start_windows: bool,
    sound_enabled: bool,
    network_sound_enabled: bool,
    mining_loop_sound_enabled: bool,
    visual_enabled: bool,
    auto_sync_wallet_balances: bool,
    auto_sync_wallet_interval_secs: u64,
    start_mining_on_open: bool,
    start_mining_on_open_mode: AutoMiningMode,
    start_mining_after_update_restart: bool,
    start_mining_after_update_restart_mode: AutoMiningMode,
    hf105_auto_restart_default_applied: bool,
    mining_peak_hash_rate_hps: f64,
    mining_peak_cpu_hash_rate_hps: f64,
    mining_peak_gpu_hash_rate_hps: f64,
    confirm_plaintext_wallet_risk: bool,
    benchmark_seconds: u64,
    pace_to_target_spacing: bool,
    peer_view_mode: PeerViewMode,
    peer_zoom: f32,
    left_mining_controls_expanded: bool,
    central_live_expanded: bool,
    central_miner_expanded: bool,
    central_peers_expanded: bool,
    central_recent_blocks_expanded: bool,
    activity_type_filter: ActivityTypeFilter,
    activity_status_filter: ActivityStatusFilter,
    activity_direction_filter: ActivityDirectionFilter,
    activity_asset_filter: ActivityAssetFilter,
    activity_page: usize,
    balance_tab: BalanceTab,
    jin_balance_tab: JinBalanceSubTab,
    usdj_balance_tab: UsdjBalanceSubTab,
    eurj_balance_tab: EurjBalanceSubTab,
    xauj_balance_tab: XaujBalanceSubTab,
    stablecoin_family: StablecoinFamily,
    last_pool_id: String,
    setup_complete: bool,
    setup_profile: SetupProfile,
    setup_bootnodes: String,
    setup_advertise_addr: String,
    setup_listen_for_peers: bool,
    setup_seed_node_mode: bool,
    allow_isolated_regtest_mining: bool,
    auto_check_updates: bool,
    auto_download_updates: bool,
    auto_install_updates: bool,
    stop_miner_on_update_available: bool,
    update_url: String,
    eth_usdt_contract_override: String,
    eth_usdc_contract_override: String,
    eth_usdj_token_contract: String,
    eth_usdj_vault_contract: String,
    eth_eurc_contract_override: String,
    eth_eurs_contract_override: String,
    eth_eurj_token_contract: String,
    eth_eurj_vault_contract: String,
    eth_paxg_contract_override: String,
    eth_xaut_contract_override: String,
    eth_xauj_token_contract: String,
    eth_xauj_vault_contract: String,
}


fn hf127_unrestricted_mining_requested(prefs: &GuiPrefs) -> bool {
    prefs.cpu_percent >= HF127_HIGH_POWER_WARNING_PERCENT
        || prefs.gpu_percent >= HF127_HIGH_POWER_WARNING_PERCENT
        || prefs.cpu_worker_override > 0
        || (prefs.gpu_percent > 0 && prefs.gpu_work_items_override > 0)
}

impl Default for GuiPrefs {
    fn default() -> Self {
        Self {
            config_path: default_config_path(),
            payout_address: String::new(),
            cpu_percent: 50,
            gpu_percent: 0,
            cpu_worker_override: 0,
            gpu_work_items_override: 0,
            confirm_unrestricted_mining_risk: false,
            gpu_device_selector: gpu_miner::GPU_DEVICE_ALL.to_string(),
            theme: ThemeChoice::Dark,
            language: default_ui_language(),
            auto_start_windows: false,
            sound_enabled: true,
            network_sound_enabled: true,
            mining_loop_sound_enabled: true,
            visual_enabled: true,
            auto_sync_wallet_balances: false,
            auto_sync_wallet_interval_secs: DEFAULT_WALLET_SYNC_INTERVAL_SECS,
            start_mining_on_open: false,
            start_mining_on_open_mode: AutoMiningMode::Solo,
            start_mining_after_update_restart: true,
            start_mining_after_update_restart_mode: AutoMiningMode::Solo,
            hf105_auto_restart_default_applied: false,
            mining_peak_hash_rate_hps: 0.0,
            mining_peak_cpu_hash_rate_hps: 0.0,
            mining_peak_gpu_hash_rate_hps: 0.0,
            confirm_plaintext_wallet_risk: false,
            benchmark_seconds: 3,
            pace_to_target_spacing: false,
            peer_view_mode: PeerViewMode::Web,
            peer_zoom: 1.0,
            left_mining_controls_expanded: true,
            central_live_expanded: false,
            central_miner_expanded: false,
            central_peers_expanded: false,
            central_recent_blocks_expanded: true,
            activity_type_filter: ActivityTypeFilter::All,
            activity_status_filter: ActivityStatusFilter::All,
            activity_direction_filter: ActivityDirectionFilter::All,
            activity_asset_filter: ActivityAssetFilter::All,
            activity_page: 0,
            balance_tab: BalanceTab::Crypto,
            jin_balance_tab: JinBalanceSubTab::Coin,
            usdj_balance_tab: UsdjBalanceSubTab::Usdj,
            eurj_balance_tab: EurjBalanceSubTab::Eurj,
            xauj_balance_tab: XaujBalanceSubTab::Xauj,
            stablecoin_family: default_stablecoin_family(),
            last_pool_id: String::new(),
            setup_complete: false,
            setup_profile: default_setup_profile(),
            setup_bootnodes: String::new(),
            setup_advertise_addr: String::new(),
            setup_listen_for_peers: true,
            setup_seed_node_mode: false,
            allow_isolated_regtest_mining: false,
            auto_check_updates: true,
            auto_download_updates: true,
            auto_install_updates: true,
            stop_miner_on_update_available: true,
            update_url: default_update_url().to_string(),
            eth_usdt_contract_override: String::new(),
            eth_usdc_contract_override: String::new(),
            eth_usdj_token_contract: String::new(),
            eth_usdj_vault_contract: String::new(),
            eth_eurc_contract_override: String::new(),
            eth_eurs_contract_override: String::new(),
            eth_eurj_token_contract: String::new(),
            eth_eurj_vault_contract: String::new(),
            eth_paxg_contract_override: String::new(),
            eth_xaut_contract_override: String::new(),
            eth_xauj_token_contract: String::new(),
            eth_xauj_vault_contract: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpdateStatus {
    Idle,
    Checking,
    Ready,
    Installing,
    Failed,
    UpToDate,
}

impl Default for UpdateStatus {
    fn default() -> Self { Self::Idle }
}

#[derive(Debug, Clone, Default)]
struct UpdateDialog {
    open: bool,
    status: UpdateStatus,
    latest_version: String,
    installer_path: String,
    installer_sha256: String,
    installer_bytes: u64,
    installer_allow_unsigned: bool,
    remote_signature: String,
    message: String,
    auto_install_at: Option<Instant>,
}

#[derive(Debug)]
enum UpdateEvent {
    UpToDate { signature: String, message: String },
    Ready {
        version: String,
        installer_path: String,
        installer_sha256: String,
        installer_bytes: u64,
        installer_allow_unsigned: bool,
        signature: String,
        message: String,
    },
    Failed(String),
}

#[derive(Debug, Clone)]
struct ChainSnapshot {
    capture_seq: u64,
    head_capture_seq: u64,
    network: String,
    address_prefix: String,
    height: u32,
    best_hash: String,
    known_network_height: u32,
    known_network_hash: String,
    direct_network_height: u32,
    recent_avg_10_secs: u32,
    recent_avg_20_secs: u32,
    daa_observation: String,
    mempool_txs: usize,
    spendable: String,
    immature: String,
    total: String,
    jin_total: String,
    wallet_keys: usize,
    default_address: String,
    coinbase_maturity: u32,
    target_spacing_secs: u32,
    block_reward: String,
    mined_qub_supply: String,
    melted_qub_supply: String,
    true_max_qub_supply: String,
    active_jin_infused_into_qub: String,
    lifetime_jin_infused_into_qub: String,
    jin_per_qub_infusion: String,
    qub_jin_infusion_activation_height: u32,
    qub_jin_infusion_active: bool,
    halving_interval: u64,
    pow_bits: String,
    data_dir: String,
    qns_count: usize,
    pools_count: usize,
    verified_wallets_count: usize,
    verified_pools_count: usize,
    report_cases_count: usize,
    active_moderators_count: usize,
    verified_governance_activation_height: u32,
    pools_activation_height: u32,
    pools_protocol_address: String,
    pools: Vec<PoolUiSummary>,
    qns_activation_height: u32,
    qns_protocol_name: String,
    qns_protocol_address: String,
    owned_qns: Vec<String>,
    features: String,
    p2p_enabled: bool,
    known_peers: usize,
    reachable_peers: usize,
    direct_reachable_peers: usize,
    global_live_peers: usize,
    relay_capable: bool,
    nat_private: bool,
    stale_warning: String,
    peers: Vec<PeerUiStatus>,
    recent_blocks: Vec<SnapshotBlock>,
    activity: Vec<AddressActivityEntry>,
}

impl Default for ChainSnapshot {
    fn default() -> Self {
        Self {
            capture_seq: 0,
            head_capture_seq: 0,
            network: "not loaded".to_string(),
            address_prefix: String::new(),
            height: 0,
            best_hash: "-".to_string(),
            known_network_height: 0,
            known_network_hash: String::new(),
            direct_network_height: 0,
            recent_avg_10_secs: 0,
            recent_avg_20_secs: 0,
            daa_observation: String::new(),
            mempool_txs: 0,
            spendable: "0".to_string(),
            immature: "0".to_string(),
            total: "0".to_string(),
            jin_total: "0".to_string(),
            wallet_keys: 0,
            default_address: String::new(),
            coinbase_maturity: 0,
            target_spacing_secs: 0,
            block_reward: "0".to_string(),
            mined_qub_supply: "0".to_string(),
            melted_qub_supply: "0 QUB".to_string(),
            true_max_qub_supply: "21,000,000 QUB".to_string(),
            active_jin_infused_into_qub: "0 JIN".to_string(),
            lifetime_jin_infused_into_qub: "0 JIN".to_string(),
            jin_per_qub_infusion: "0 JIN/QUB".to_string(),
            qub_jin_infusion_activation_height: 16777,
            qub_jin_infusion_active: false,
            halving_interval: 0,
            pow_bits: String::new(),
            data_dir: String::new(),
            qns_count: 0,
            pools_count: 0,
            verified_wallets_count: 0,
            verified_pools_count: 0,
            report_cases_count: 0,
            active_moderators_count: 0,
            verified_governance_activation_height: 0,
            pools_activation_height: 0,
            pools_protocol_address: String::new(),
            pools: Vec::new(),
            qns_activation_height: 0,
            qns_protocol_name: String::new(),
            qns_protocol_address: String::new(),
            owned_qns: Vec::new(),
            features: String::new(),
            p2p_enabled: false,
            known_peers: 0,
            reachable_peers: 0,
            direct_reachable_peers: 0,
            global_live_peers: 0,
            relay_capable: false,
            nat_private: true,
            stale_warning: String::new(),
            peers: Vec::new(),
            recent_blocks: Vec::new(),
            activity: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
struct PoolUiSummary {
    pool_id: String,
    name: String,
    manager_address: String,
    commission_bps: u16,
    capacity_slots: u32,
    active_miners: usize,
    open_slots: i64,
    recent_shares: u128,
    your_shares: u128,
    your_active: bool,
    is_manager: bool,
    created_height: u32,
    total_paid_qub: String,
}

#[derive(Debug, Clone)]
struct PoolDialog {
    open: bool,
    create_open: bool,
    manage_open: bool,
    search: String,
    open_only: bool,
    selected_pool_id: String,
    create_name: String,
    create_commission_bps: String,
    create_capacity_slots: u32,
    create_fee: String,
    create_price_capacity_slots: u32,
    create_price_preview: String,
    manage_pool_id: String,
    rename_name: String,
    new_commission_bps: String,
    extra_capacity_slots: u32,
    manage_fee: String,
    join_pool_id: String,
    miner_address: String,
    status: SendDialogStatus,
    txid: String,
    action: String,
    message: String,
    relayed_to_peers: usize,
    local_mempooltx: usize,
    last_checked_height: u32,
}

impl Default for PoolDialog {
    fn default() -> Self {
        Self {
            open: false,
            create_open: false,
            manage_open: false,
            search: String::new(),
            open_only: false,
            selected_pool_id: String::new(),
            create_name: "My QUB Pool".to_string(),
            create_commission_bps: "500".to_string(),
            create_capacity_slots: 8,
            create_fee: "0.00001".to_string(),
            create_price_capacity_slots: 0,
            create_price_preview: String::new(),
            manage_pool_id: String::new(),
            rename_name: String::new(),
            new_commission_bps: "0".to_string(),
            extra_capacity_slots: 8,
            manage_fee: "0.00001".to_string(),
            join_pool_id: String::new(),
            miner_address: String::new(),
            status: SendDialogStatus::Editing,
            txid: String::new(),
            action: String::new(),
            message: String::new(),
            relayed_to_peers: 0,
            local_mempooltx: 0,
            last_checked_height: 0,
        }
    }
}

#[derive(Debug)]
enum PoolGuiEvent {
    Created { action: String, txid: String, pool_id: String, relayed_to_peers: usize, local_mempooltx: usize, message: String },
    Failed(String),
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LibraryTab { Browse, Read, Create }

#[derive(Debug, Clone)]
struct LibraryDialog {
    open: bool,
    tab: LibraryTab,
    selected_post_id: String,
    create_title: String,
    create_category: String,
    create_body: String,
    edit_target_kind: String,
    edit_target_id: String,
    edit_title: String,
    edit_category: String,
    edit_body: String,
    comment_body: String,
    comment_parent_id: String,
    fee: String,
    message: String,
    pending_txid: String,
    create_price_preview_key: String,
    create_price_preview: String,
}
impl Default for LibraryDialog {
    fn default() -> Self {
        Self {
            open: false,
            tab: LibraryTab::Browse,
            selected_post_id: String::new(),
            create_title: String::new(),
            create_category: "general".to_string(),
            create_body: String::new(),
            edit_target_kind: "post".to_string(),
            edit_target_id: String::new(),
            edit_title: String::new(),
            edit_category: String::new(),
            edit_body: String::new(),
            comment_body: String::new(),
            comment_parent_id: String::new(),
            fee: "0.00001".to_string(),
            message: String::new(),
            pending_txid: String::new(),
            create_price_preview_key: String::new(),
            create_price_preview: String::new(),
        }
    }
}


#[derive(Debug, Clone)]
enum LibraryGuiAction {
    Create,
    Comment { post_id: String, parent: Option<String> },
    Vote { kind: String, id: String, up: bool },
    Edit { kind: String, id: String },
    Delete { kind: String, id: String },
}

#[derive(Debug)]
enum LibraryActionEvent {
    Created { txid: String, relayed_to_peers: usize, local_mempooltx: usize },
    Failed(String),
}

#[derive(Debug, Clone)]
struct EnjinMatrixMetrics {
    melted_jin_supply: String,
    true_max_jin_supply: String,
    total_infused_enj: String,
    per_jin_infusion: String,
    last_status: String,
    updated_at: Option<Instant>,
}

impl Default for EnjinMatrixMetrics {
    fn default() -> Self {
        Self {
            melted_jin_supply: "0 JIN".to_string(),
            true_max_jin_supply: "105,000,000 JIN".to_string(),
            total_infused_enj: "0 ENJ".to_string(),
            per_jin_infusion: "0 ENJ/JIN".to_string(),
            last_status: "Matrixchain RPC not fetched yet".to_string(),
            updated_at: None,
        }
    }
}

#[derive(Debug)]
enum MinerEvent {
    PayoutResolved { requested: String, address: String },
    Started { threads: usize, duty: u8, target_height: u32 },
    Hashrate { hps: f64, total_hashes: u64, threads: usize, duty: u8, target_height: u32 },
    GpuStarted { device: String, workers: usize, power: u8, target_height: u32 },
    GpuHashrate { hps: f64, total_hashes: u64, workers: usize, device: String, target_height: u32 },
    GpuStatus(String),
    GpuStopped { device: String },
    BlockFound { height: u32, hash: String, txs: usize, reward: String, mode: String },
    BlockStale { height: u32, hash: String, winner_hash: String },
    Status(String),
    Error(String),
    PlanRejected(String),
    Stopped { reason: MinerExitReason },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MinerExitReason {
    Cancelled,
    PlanRejected,
    UnexpectedExit,
}

fn hf130_miner_exit_reason(cancelled: bool, restart_allowed: bool) -> MinerExitReason {
    if !restart_allowed { MinerExitReason::PlanRejected }
    else if cancelled { MinerExitReason::Cancelled }
    else { MinerExitReason::UnexpectedExit }
}

#[derive(Debug)]
enum BenchmarkEvent {
    Done { hps: f64, seconds: f64 },
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MinerRunMode {
    Solo { payout_address: String },
    Pool { pool_id: String, miner_address: String },
}

impl MinerRunMode {
    fn pool_id(&self) -> Option<&str> {
        match self {
            Self::Solo { .. } => None,
            Self::Pool { pool_id, .. } => Some(pool_id),
        }
    }

    fn payout_address(&self) -> &str {
        match self {
            Self::Solo { payout_address } => payout_address,
            Self::Pool { miner_address, .. } => miner_address,
        }
    }
}

fn hf131_mode_with_resolved_payout(
    mode: &MinerRunMode, requested: &str, address: &str,
) -> Option<MinerRunMode> {
    match mode {
        MinerRunMode::Solo { payout_address } if payout_address.trim() == requested.trim() => {
            Some(MinerRunMode::Solo { payout_address: address.to_string() })
        }
        MinerRunMode::Pool { pool_id, miner_address } if miner_address.trim() == requested.trim() => {
            Some(MinerRunMode::Pool { pool_id: pool_id.clone(), miner_address: address.to_string() })
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MiningRestartCause {
    CanonicalCatchup,
    Reconfigure,
    UnexpectedExit,
}

#[derive(Debug, Clone)]
struct MiningRestartPlan {
    at: Instant,
    mode: MinerRunMode,
    cause: MiningRestartCause,
    retiring_generation: u64,
}

fn hf129_authorized_restart_plan(
    intent: &Option<MinerRunMode>,
    plan: Option<&MiningRestartPlan>,
    retiring_generation: u64,
    retiring_mode: &MinerRunMode,
) -> Option<MiningRestartPlan> {
    plan.filter(|candidate| {
        candidate.retiring_generation == retiring_generation
            && &candidate.mode == retiring_mode
            && intent.as_ref() == Some(&candidate.mode)
    })
    .cloned()
}

struct MinerHandle {
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<MinerEvent>,
    join: Option<thread::JoinHandle<()>>,
    generation: u64,
    mode: MinerRunMode,
    cancellation_requested: bool,
    exit_reason: Option<MinerExitReason>,
}

impl MinerHandle {
    fn stop(&mut self) {
        self.cancellation_requested = true;
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for MinerHandle {
    fn drop(&mut self) {
        // HF53/v1.5.2: never join worker threads from the GUI thread.
        // The stop flag is enough; dropping JoinHandle detaches the worker so
        // Stop mining, auto-update, and window close cannot freeze the UI.
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.join.take();
    }
}

struct AnimatedAsset {
    frames: Vec<egui::TextureHandle>,
    frame_ms: Vec<u64>,
    total_ms: u64,
}

impl AnimatedAsset {
    fn texture_at(&self, elapsed: Duration) -> Option<&egui::TextureHandle> {
        if self.frames.is_empty() { return None; }
        if self.frames.len() == 1 || self.total_ms == 0 { return self.frames.first(); }
        let mut t = (elapsed.as_millis() as u64) % self.total_ms;
        for (idx, ms) in self.frame_ms.iter().enumerate() {
            if t < *ms { return self.frames.get(idx); }
            t = t.saturating_sub(*ms);
        }
        self.frames.last()
    }
}

struct IconSet {
    textures: HashMap<String, egui::TextureHandle>,
}

impl IconSet {
    fn load(ctx: &egui::Context) -> Self {
        let mut textures = HashMap::new();
        for base in UI_ICON_NAMES {
            for candidate in [base.to_string(), format!("{base}-white")] {
                let path = format!("assets/{candidate}.png");
                if let Some(tex) = load_asset_texture(ctx, &path, &format!("ui-icon-{candidate}")) {
                    textures.insert(candidate, tex);
                }
            }
        }
        for (key, path) in [("flag-en-US", "assets/flags/en-US.png"), ("flag-el-GR", "assets/flags/el-GR.png"), ("flag-fr-FR", "assets/flags/fr-FR.png"), ("flag-de-DE", "assets/flags/de-DE.png"), ("flag-es-ES", "assets/flags/es-ES.png"), ("flag-zh-CN", "assets/flags/zh-CN.png"), ("flag-ja-JP", "assets/flags/ja-JP.png"), ("flag-ko-KR", "assets/flags/ko-KR.png")] {
            if let Some(tex) = load_asset_texture(ctx, path, &format!("ui-icon-{key}")) {
                textures.insert(key.to_string(), tex);
            }
        }
        Self { textures }
    }

    fn get(&self, base: &str, dark: bool) -> Option<&egui::TextureHandle> {
        if dark {
            self.textures.get(&format!("{base}-white")).or_else(|| self.textures.get(base))
        } else {
            self.textures.get(base).or_else(|| self.textures.get(&format!("{base}-white")))
        }
    }
}

struct QubCoreApp {
    prefs: GuiPrefs,
    snapshot: ChainSnapshot,
    status_line: String,
    status_history: VecDeque<String>,
    last_recorded_status: String,
    last_error: Option<String>,
    last_success: Option<String>,
    last_block_card: Option<BlockCard>,
    miner: Option<MinerHandle>,
    benchmark_rx: Option<mpsc::Receiver<BenchmarkEvent>>,
    benchmark_running: bool,
    benchmark_result: Option<String>,
    delete_private_key_confirm: bool,
    import_key_dialog: ImportKeyDialog,
    send_dialog: SendDialog,
    send_rx: Option<mpsc::Receiver<SendEvent>>,
    wallet_security: WalletSecurityUi,
    eth_wallet_load_error: Option<String>,
    eth_wallets: EthereumWalletBook,
    eth_wallet_dialog: EthereumWalletDialog,
    eth_balances: EthereumBalanceState,
    eth_balance_rx: Option<mpsc::Receiver<EthereumWalletEvent>>,
    eth_balance_in_flight: bool,
    eth_send_dialog: EthereumSendDialog,
    eth_send_rx: Option<mpsc::Receiver<EthereumWalletEvent>>,
    usdj_vault_dialog: UsdjVaultDialog,
    usdj_vault_rx: Option<mpsc::Receiver<EthereumWalletEvent>>,
    conversion_dialog: ConversionDialog,
    conversion_rx: Option<mpsc::Receiver<SendEvent>>,
    qub_jin_dialog: QubJinDialog,
    qub_jin_rx: Option<mpsc::Receiver<SendEvent>>,
    qub_jin_preview_rx: Option<mpsc::Receiver<QubJinPreviewEvent>>,
    qub_jin_preview_in_flight: bool,
    buy_jin_dialog: BuyJinDialog,
    buy_jin_rx: Option<mpsc::Receiver<BuyJinEvent>>,
    qns_dialog: QnsDialog,
    qns_rx: Option<mpsc::Receiver<QnsEvent>>,
    pool_dialog: PoolDialog,
    pool_rx: Option<mpsc::Receiver<PoolGuiEvent>>,
    library_dialog: LibraryDialog,
    library_state_cache: Option<LibraryState>,
    library_state_rx: Option<mpsc::Receiver<std::result::Result<LibraryState, String>>>,
    library_state_in_flight: bool,
    library_state_last_started: ElapsedTimer,
    library_state_last_loaded: Option<Instant>,
    library_state_error: Option<String>,
    library_action_rx: Option<mpsc::Receiver<LibraryActionEvent>>,
    library_action_in_flight: bool,
    pool_mining_pool_id: String,
    right_balances_collapsed: bool,
    right_activity_collapsed: bool,
    last_send_status_poll: ElapsedTimer,
    snapshot_rx: Option<mpsc::Receiver<std::result::Result<ChainSnapshot, String>>>,
    snapshot_in_flight: bool,
    last_applied_snapshot_capture_seq: u64,
    last_applied_snapshot_head_capture_seq: u64,
    last_theme_applied: ThemeChoice,
    logo: Option<egui::TextureHandle>,
    jin_logo: Option<egui::TextureHandle>,
    mining_off_icon: Option<egui::TextureHandle>,
    mining_off_icon_white: Option<egui::TextureHandle>,
    mining_prep_anim: Option<AnimatedAsset>,
    mining_prep_anim_white: Option<AnimatedAsset>,
    mining_on_anim: Option<AnimatedAsset>,
    mining_on_anim_white: Option<AnimatedAsset>,
    online_icon: Option<egui::TextureHandle>,
    offline_icon: Option<egui::TextureHandle>,
    icons: IconSet,
    wallet_sync_in_flight: bool,
    wallet_create_rx: Option<mpsc::Receiver<std::result::Result<String, String>>>,
    wallet_create_in_flight: bool,
    send_qns_resolve_rx: Option<mpsc::Receiver<std::result::Result<(String, String), String>>>,
    send_qns_resolve_in_flight: bool,
    multi_qns_resolve_rx: Option<mpsc::Receiver<(usize, String, std::result::Result<String, String>)>>,
    last_wallet_sync: ElapsedTimer,
    app_started: Instant,
    last_refresh: ElapsedTimer,
    hash_rate_hps: f64,
    total_hashes: u64,
    gpu_hash_rate_hps: f64,
    gpu_total_hashes: u64,
    gpu_workers: usize,
    gpu_device: String,
    gpu_device_options: Vec<String>,
    gpu_device_last_scan: Instant,
    gpu_device_rates: HashMap<String, (f64, u64, usize)>,
    miner_threads: usize,
    miner_duty: u8,
    miner_gpu_power: u8,
    target_height: u32,
    block_history: VecDeque<BlockCard>,
    last_local_mined_at: Option<Instant>,
    mining_phase: MiningPhase,
    mining_phase_started_at: Option<Instant>,
    mining_on_next_sound_at: Option<Instant>,
    last_observed_tip_hash: String,
    last_observed_height: u32,
    sync_progress_last_height: u32,
    sync_progress_last_sample: Instant,
    sync_progress_rate_bps: f32,
    prefs_dirty: bool,
    p2p_node_started: bool,
    p2p_node_rx: Option<mpsc::Receiver<String>>,
    update_dialog: UpdateDialog,
    #[cfg(target_os = "windows")]
    update_handoff_rx: Option<mpsc::Receiver<std::result::Result<hf134_updater::Handoff, String>>>,
    update_close_ready: bool,
    update_auto_install_blocked: bool,
    hf134_last_sync_log: ElapsedTimer,
    update_rx: Option<mpsc::Receiver<UpdateEvent>>,
    update_check_in_flight: bool,
    update_check_forced: bool,
    update_check_started_at: Option<Instant>,
    last_update_check: ElapsedTimer,
    qr_cache_address: String,
    qr_cache_texture: Option<egui::TextureHandle>,
    qr_hover_until: Option<Instant>,
    qr_hover_address: String,
    qr_scan_dialog_open: bool,
    qr_scan_message: String,
    qr_camera_devices: Vec<String>,
    qr_camera_selected: usize,
    tx_status_rx: Option<mpsc::Receiver<std::result::Result<(String, TxUiStatus), String>>>,
    tx_status_in_flight: bool,
    enjin_metrics: EnjinMatrixMetrics,
    enjin_metrics_rx: Option<mpsc::Receiver<std::result::Result<EnjinMatrixMetrics, String>>>,
    enjin_metrics_in_flight: bool,
    last_enjin_metrics_refresh: ElapsedTimer,
    initial_loading: bool,
    initial_loading_started_at: Instant,
    pending_start_mining_on_open: bool,
    pending_start_mining_mode: AutoMiningMode,
    hf86_force_quick_snapshot: bool,
    manual_stop_requested: bool,
    desired_pool_mining_pool_id: String,
    auto_restart_mining_at: Option<Instant>,
    mining_intent: Option<MinerRunMode>,
    mining_restart_plan: Option<MiningRestartPlan>,
    next_miner_generation: u64,
    mining_plan_rejected_generation: Option<u64>,
    hf85_last_auto_catchup_sync: ElapsedTimer,
    hf85_auto_catchup_last_height: u32,
    hf85_auto_catchup_stale_since: Instant,
    hf85_seen_catchup_epoch: u64,
    hf129_retained_catchup_target_height: u32,
    hf129_retained_catchup_target_at: Option<Instant>,
    hf88_last_peer_probe: ElapsedTimer,
    hf88_last_snapshot_height: u32,
    hf88_snapshot_stale_since: Instant,
    hf88_snapshot_backoff_until: Option<Instant>,
    hf88_snapshot_timeout_count: u32,
    hf88_last_snapshot_success: Instant,
}


#[derive(Debug, Clone)]
struct BlockCard {
    height: u32,
    hash: String,
    txs: usize,
    reward: String,
    at: Instant,
    confirmed: bool,
    confirmations: u32,
}


#[derive(Clone, Default)]
struct ImportKeyDialog {
    open: bool,
    secret_key_hex: String,
    label: String,
    message: String,
    success: bool,
}

impl Drop for ImportKeyDialog { fn drop(&mut self) {self.secret_key_hex.zeroize();} }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SendDialogStatus {
    Editing,
    Sending,
    Pending,
    Confirmed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SendMode { Single, Multi, Blast }

#[derive(Debug, Clone, Default)]
struct MultiSendRow {
    recipient: String,
    amount: String,
    resolved_address: String,
    resolve_message: String,
    resolving: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BlastCodeRecord {
    txid: String,
    private_code: String,
    claim_payload: String,
    saved_unix: u64,
}

#[derive(Debug, Clone)]
struct SendDialog {
    open: bool,
    send_mode: SendMode,
    multi_entries: String,
    multi_rows: Vec<MultiSendRow>,
    blast_create_mode: bool,
    blast_total: String,
    blast_per_claim: String,
    blast_max_claims: String,
    blast_private_code: String,
    blast_claim_code: String,
    blast_claimant_address: String,
    blast_last_claim_payload: String,
    blast_show_qr: bool,
    recipient: String,
    resolved_address: String,
    amount: String,
    fee: String,
    asset: String,
    fee_asset: String,
    status: SendDialogStatus,
    txid: String,
    message: String,
    relayed_to_peers: usize,
    last_checked_height: u32,
    last_relay_at: Option<Instant>,
}

#[derive(Debug, Clone)]
struct ConversionDialog {
    open: bool,
    matrix_address: String,
    amount: String,
    fee: String,
    fee_asset: String,
    status: SendDialogStatus,
    txid: String,
    message: String,
    relayed_to_peers: usize,
    last_checked_height: u32,
}

impl Default for ConversionDialog {
    fn default() -> Self {
        Self {
            open: false,
            matrix_address: String::new(),
            amount: "1".to_string(),
            fee: "0.001".to_string(),
            fee_asset: "JIN".to_string(),
            status: SendDialogStatus::Editing,
            txid: String::new(),
            message: String::new(),
            relayed_to_peers: 0,
            last_checked_height: 0,
        }
    }
}


#[derive(Debug, Clone)]
struct JinSaleUiListing {
    listing_id: u32,
    price_qub_per_jin: String,
    total_jin: String,
    sold_jin: String,
    remaining_jin: String,
    remaining_units: u128,
}

#[derive(Debug, Clone)]
struct JinSaleUiSnapshot {
    chain_height: u32,
    active: bool,
    activation_height: u32,
    offered_units: u128,
    reserved_units: u128,
    reserved_batches: u32,
    listings: Vec<JinSaleUiListing>,
}

fn jin_sale_buy_form_check(
    sale: Option<&JinSaleUiSnapshot>,
    listing_id: u32,
    amount: &str,
    extra_fee: &str,
) -> std::result::Result<(), String> {
    let sale = sale.ok_or_else(|| "Load current sale availability before buying.".to_string())?;
    if !sale.active {
        return Err(format!("The public sale opens at block #{}.", sale.activation_height));
    }
    let listing = sale.listings.iter().find(|l| l.listing_id == listing_id)
        .ok_or_else(|| "Select an available sale batch.".to_string())?;
    if listing.remaining_units == 0 { return Err("This batch is sold out. Select another batch.".to_string()); }
    let units = parse_jin_amount(amount.trim()).map_err(|_| "Enter a valid whole JIN amount.".to_string())?;
    if units == 0 || units % JIN_UNITS_PER_COIN != 0 {
        return Err("Enter a positive whole JIN amount.".to_string());
    }
    if units > HF106_MAX_STANDARD_JIN_SALE_BUY_UNITS {
        return Err("You can buy up to 50,000 JIN per transaction.".to_string());
    }
    if units > listing.remaining_units { return Err("The amount exceeds this batch's remaining JIN.".to_string()); }
    Amount::from_str(extra_fee.trim()).map_err(|_| "Enter a valid extra QUB fee.".to_string())?;
    Ok(())
}

#[derive(Debug, Clone)]
struct BuyJinDialog {
    open: bool,
    sale: Option<JinSaleUiSnapshot>,
    last_refresh_key: Option<(String, u32, String)>,
    page: usize,
    selected_listing: u32,
    amount_jin: String,
    fee: String,
    status: SendDialogStatus,
    txid: String,
    message: String,
    relayed_to_peers: usize,
    loading: bool,
    preview_key: String,
    preview_lines: Vec<String>,
}

impl Default for BuyJinDialog {
    fn default() -> Self {
        Self {
            open: false,
            sale: None,
            last_refresh_key: None,
            page: 0,
            selected_listing: 0,
            amount_jin: "100".to_string(),
            fee: "0.00001".to_string(),
            status: SendDialogStatus::Editing,
            txid: String::new(),
            message: String::new(),
            relayed_to_peers: 0,
            loading: false,
            preview_key: String::new(),
            preview_lines: Vec::new(),
        }
    }
}

#[derive(Debug)]
enum BuyJinEvent {
    Listings {
        config_path: String,
        result: std::result::Result<JinSaleUiSnapshot, String>,
    },
    Created { txid: String, relayed_to_peers: usize, local_mempooltx: usize },
    Failed(String),
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QnsDialogStatus { Editing, Sending, Pending, Confirmed, Failed }

#[derive(Debug, Clone)]
struct QnsDialog {
    open: bool,
    name: String,
    target_address: String,
    fee: String,
    price: String,
    status: QnsDialogStatus,
    txid: String,
    message: String,
    relayed_to_peers: usize,
}

impl Default for QnsDialog {
    fn default() -> Self {
        Self { open: false, name: String::new(), target_address: String::new(), fee: "0.00001".to_string(), price: "-".to_string(), status: QnsDialogStatus::Editing, txid: String::new(), message: String::new(), relayed_to_peers: 0 }
    }
}

#[derive(Debug)]
enum QnsEvent { Created { txid: String, relayed_to_peers: usize, local_mempooltx: usize }, Failed(String) }

impl Default for SendDialog {
    fn default() -> Self {
        Self {
            open: false,
            send_mode: SendMode::Single,
            multi_entries: String::new(),
            multi_rows: vec![MultiSendRow::default()],
            blast_create_mode: true,
            blast_total: "100".to_string(),
            blast_per_claim: "1".to_string(),
            blast_max_claims: "100".to_string(),
            blast_private_code: String::new(),
            blast_claim_code: String::new(),
            blast_claimant_address: String::new(),
            blast_last_claim_payload: String::new(),
            blast_show_qr: false,
            recipient: String::new(),
            resolved_address: String::new(),
            amount: "0".to_string(),
            fee: "0.00001".to_string(),
            asset: "QUB".to_string(),
            fee_asset: "QUB".to_string(),
            status: SendDialogStatus::Editing,
            txid: String::new(),
            message: String::new(),
            relayed_to_peers: 0,
            last_checked_height: 0,
            last_relay_at: None,
        }
    }
}

#[derive(Debug)]
enum SendWork {
    Single { recipient: String, amount: String, fee: String, asset: String, fee_asset: String },
    Multi { entries: String, fee: String, asset: String, fee_asset: String },
    BlastCreate { total: String, per_claim: String, max_claims: String, private_code: String, fee: String },
    BlastClaim { claim_code: String, claimant: String },
}

#[derive(Debug)]
enum SendEvent {
    Created { txid: String, relayed_to_peers: usize, local_mempooltx: usize },
    Failed(String),
}

#[derive(Debug, Clone)]
enum TxUiStatus {
    PendingMempool,
    Confirmed { height: u32, confirmations: u32 },
    NotFound,
}

fn tr_fr(en: &'static str) -> &'static str { en }
fn tr_de(en: &'static str) -> &'static str { en }
fn tr_es(en: &'static str) -> &'static str { en }
fn tr_zh(en: &'static str) -> &'static str { en }
fn tr_ja(en: &'static str) -> &'static str { en }
fn tr_ko(en: &'static str) -> &'static str { en }


impl QubCoreApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut prefs = load_gui_prefs().unwrap_or_default();
        prefs.confirm_unrestricted_mining_risk = false;
        prefs.language = UiLanguage::EnUs; // v1.5.2 safety: temporarily disable broken localized rendering.
        if let Some(config_path) = cli_config_path() {
            prefs.config_path = config_path;
        }
        let initial_theme = prefs.theme.clone();
        apply_theme(&cc.egui_ctx, &prefs.theme);
        apply_visual_tuning(&cc.egui_ctx);
        install_optional_font(&cc.egui_ctx);
        #[cfg(all(test,feature="hf189-review"))] eprintln!("constructor: font");
        preload_core_audio();

        let initial_eth = load_ethereum_wallet_book();
        #[cfg(all(test,feature="hf189-review"))] eprintln!("constructor: eth");
        let initial_eth_error = initial_eth.as_ref().err().map(|e|format!("{e:#}"));
        let mut app = Self {
            prefs,
            snapshot: ChainSnapshot::default(),
            status_line: "Ready.".to_string(),
            status_history: VecDeque::from(["[+0s] Ready.".to_string()]),
            last_recorded_status: "Ready.".to_string(),
            last_error: None,
            last_success: None,
            last_block_card: None,
            miner: None,
            benchmark_rx: None,
            benchmark_running: false,
            benchmark_result: None,
            delete_private_key_confirm: false,
            import_key_dialog: ImportKeyDialog::default(),
            send_dialog: SendDialog::default(),
            send_rx: None,
            wallet_security: WalletSecurityUi::default(),
            eth_wallet_load_error: initial_eth_error,
            eth_wallets: initial_eth.unwrap_or_default(),
            eth_wallet_dialog: EthereumWalletDialog::default(),
            eth_balances: EthereumBalanceState::default(),
            eth_balance_rx: None,
            eth_balance_in_flight: false,
            eth_send_dialog: EthereumSendDialog::default(),
            eth_send_rx: None,
            usdj_vault_dialog: UsdjVaultDialog::default(),
            usdj_vault_rx: None,
            conversion_dialog: ConversionDialog::default(),
            conversion_rx: None,
            qub_jin_dialog: QubJinDialog::default(),
            qub_jin_rx: None,
            qub_jin_preview_rx: None,
            qub_jin_preview_in_flight: false,
            buy_jin_dialog: BuyJinDialog::default(),
            buy_jin_rx: None,
            qns_dialog: QnsDialog::default(),
            qns_rx: None,
            pool_dialog: PoolDialog::default(),
            pool_rx: None,
            library_dialog: LibraryDialog::default(),
            library_state_cache: None,
            library_state_rx: None,
            library_state_in_flight: false,
            library_state_last_started: ElapsedTimer::with_elapsed(Duration::from_secs(60)),
            library_state_last_loaded: None,
            library_state_error: None,
            library_action_rx: None,
            library_action_in_flight: false,
            pool_mining_pool_id: String::new(),
            right_balances_collapsed: false,
            right_activity_collapsed: false,
            last_send_status_poll: ElapsedTimer::with_elapsed(Duration::from_secs(10)),
            snapshot_rx: None,
            snapshot_in_flight: false,
            last_applied_snapshot_capture_seq: 0,
            last_applied_snapshot_head_capture_seq: 0,
            last_theme_applied: initial_theme,
            logo: load_logo_texture(&cc.egui_ctx),
            jin_logo: load_asset_texture(&cc.egui_ctx, JIN_LOGO_PATH, "jin-coin-logo"),
            mining_off_icon: load_asset_texture(&cc.egui_ctx, MINING_OFF_ICON_PATH, "mining-off"),
            mining_off_icon_white: load_asset_texture(&cc.egui_ctx, MINING_OFF_ICON_WHITE_PATH, "mining-off-white"),
            // v1.2.0: GIF frames are decoded once at startup into egui textures.
            // This restores v1.0.6 mining visuals without disk reads during frames.
            mining_prep_anim: load_gif_animation(&cc.egui_ctx, MINING_PREP_GIF_PATH, "mining-prep"),
            mining_prep_anim_white: load_gif_animation(&cc.egui_ctx, MINING_PREP_GIF_WHITE_PATH, "mining-prep-white"),
            mining_on_anim: load_gif_animation(&cc.egui_ctx, MINING_ON_GIF_PATH, "mining-on"),
            mining_on_anim_white: load_gif_animation(&cc.egui_ctx, MINING_ON_GIF_WHITE_PATH, "mining-on-white"),
            online_icon: load_asset_texture(&cc.egui_ctx, ONLINE_ICON_PATH, "online-icon"),
            offline_icon: load_asset_texture(&cc.egui_ctx, OFFLINE_ICON_PATH, "offline-icon"),
            icons: IconSet::load(&cc.egui_ctx),
            wallet_sync_in_flight: false,
            wallet_create_rx: None,
            wallet_create_in_flight: false,
            send_qns_resolve_rx: None,
            send_qns_resolve_in_flight: false,
            multi_qns_resolve_rx: None,
            last_wallet_sync: ElapsedTimer::with_elapsed(Duration::from_secs(DEFAULT_WALLET_SYNC_INTERVAL_SECS)),

            app_started: Instant::now(),
            last_refresh: ElapsedTimer::with_elapsed(Duration::from_secs(10)),
            hash_rate_hps: 0.0,
            total_hashes: 0,
            gpu_hash_rate_hps: 0.0,
            gpu_total_hashes: 0,
            gpu_workers: 0,
            gpu_device: String::new(),
            gpu_device_options: gpu_miner::available_gpu_device_labels().unwrap_or_default(),
            gpu_device_last_scan: Instant::now(),
            gpu_device_rates: HashMap::new(),
            miner_threads: 0,
            miner_duty: 0,
            miner_gpu_power: 0,
            target_height: 0,
            block_history: VecDeque::new(),
            last_local_mined_at: None,
            mining_phase: MiningPhase::Off,
            mining_phase_started_at: None,
            mining_on_next_sound_at: None,
            last_observed_tip_hash: String::new(),
            last_observed_height: 0,
            sync_progress_last_height: 0,
            sync_progress_last_sample: Instant::now(),
            sync_progress_rate_bps: 0.0,
            prefs_dirty: false,
            p2p_node_started: false,
            p2p_node_rx: None,
            update_dialog: UpdateDialog::default(),
            #[cfg(target_os = "windows")]
            update_handoff_rx: None,
            update_close_ready: false,
            update_auto_install_blocked: false,
            hf134_last_sync_log: ElapsedTimer::with_elapsed(Duration::from_secs(15)),
            update_rx: None,
            update_check_in_flight: false,
            update_check_forced: false,
            update_check_started_at: None,
            last_update_check: ElapsedTimer::with_elapsed(Duration::from_secs(UPDATE_CHECK_INTERVAL_SECS)),
            qr_cache_address: String::new(),
            qr_cache_texture: None,
            qr_hover_until: None,
            qr_hover_address: String::new(),
            qr_scan_dialog_open: false,
            qr_scan_message: String::new(),
            qr_camera_devices: detect_camera_devices(),
            qr_camera_selected: 0,
            tx_status_rx: None,
            tx_status_in_flight: false,
            enjin_metrics: EnjinMatrixMetrics::default(),
            enjin_metrics_rx: None,
            enjin_metrics_in_flight: false,
            last_enjin_metrics_refresh: ElapsedTimer::with_elapsed(Duration::from_secs(ENJIN_MATRIX_METRICS_REFRESH_SECS)),
            initial_loading: true,
            initial_loading_started_at: Instant::now(),
            pending_start_mining_on_open: false,
            pending_start_mining_mode: AutoMiningMode::Solo,
            hf86_force_quick_snapshot: false,
            manual_stop_requested: false,
            desired_pool_mining_pool_id: String::new(),
            auto_restart_mining_at: None,
            mining_intent: None,
            mining_restart_plan: None,
            next_miner_generation: 1,
            mining_plan_rejected_generation: None,
            hf85_last_auto_catchup_sync: ElapsedTimer::with_elapsed(Duration::from_secs(60)),
            hf85_auto_catchup_last_height: 0,
            hf85_auto_catchup_stale_since: Instant::now(),
            hf85_seen_catchup_epoch: hf85_catchup_epoch(),
            hf129_retained_catchup_target_height: 0,
            hf129_retained_catchup_target_at: None,
            hf88_last_peer_probe: ElapsedTimer::with_elapsed(Duration::from_secs(60)),
            hf88_last_snapshot_height: 0,
            hf88_snapshot_stale_since: Instant::now(),
            hf88_snapshot_backoff_until: None,
            hf88_snapshot_timeout_count: 0,
            hf88_last_snapshot_success: Instant::now(),
        };
        // HF124/v1.8.1: local wall-clock pacing and last-winner cooldowns are
        // retired. Consensus/DAA and canonical-parent guards determine whether
        // work is valid; a GUI-only sleep must never make the network stall.
        if app.prefs.pace_to_target_spacing {
            app.prefs.pace_to_target_spacing = false;
            app.prefs_dirty = true;
        }
        if app.prefs.gpu_device_selector.trim().is_empty() {
            app.prefs.gpu_device_selector = gpu_miner::GPU_DEVICE_ALL.to_string();
        }
        #[cfg(all(test,feature="hf189-review"))] eprintln!("constructor: fields");
        app.normalize_update_prefs_for_network();
        app.apply_hf105_first_run_auto_restart_default();
        #[cfg(all(test,feature="hf189-review"))] eprintln!("constructor: identity-before");
        app.update_runtime_identity();
        #[cfg(all(test,feature="hf189-review"))] eprintln!("constructor: identity-after");
        if let Some(update_error) = consume_update_install_error() {
            app.update_auto_install_blocked = true;
            app.last_error = Some(update_error.clone());
            app.status_line = update_error;
        }
        #[cfg(all(test,feature="hf189-review"))] eprintln!("constructor: snapshot-before");
        if app.prefs.setup_complete {
            let after_update_restart = consume_hf86_post_update_restart_marker();
            if after_update_restart {
                app.pending_start_mining_on_open = app.prefs.start_mining_after_update_restart && !app.prefs.payout_address.trim().is_empty();
                app.pending_start_mining_mode = app.prefs.start_mining_after_update_restart_mode;
                if app.pending_start_mining_on_open {
                    app.status_line = "Startup: post-update restart detected; local wallet/blocks load first, then QUB Core auto-mining policy applies.".to_string();
                } else {
                    app.status_line = "Startup: post-update restart detected; auto-mining after update is disabled.".to_string();
                }
            } else {
                app.pending_start_mining_on_open = app.prefs.start_mining_on_open && !app.prefs.payout_address.trim().is_empty();
                app.pending_start_mining_mode = app.prefs.start_mining_on_open_mode;
                app.status_line = "Startup: loading local wallet/blocks first; network workers start after the first local view is visible...".to_string();
            }
            app.start_background_snapshot_refresh();
        } else {
            app.initial_loading = false;
            app.status_line = "Setup wizard ready.".to_string();
        }
        #[cfg(all(test,feature="hf189-review"))] eprintln!("constructor: snapshot-after");
        if !app.eth_wallets.wallets.is_empty() {
            app.start_ethereum_balance_refresh();
        }
        app
    }

    fn poll_enjin_matrix_metrics(&mut self) {
        let polled = self.enjin_metrics_rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(Ok(metrics))) => {
                self.enjin_metrics = metrics;
                self.enjin_metrics_in_flight = false;
                self.enjin_metrics_rx = None;
            }
            Some(Ok(Err(err))) => {
                self.enjin_metrics.last_status = format!("Matrixchain RPC fetch failed: {err}");
                self.enjin_metrics.updated_at = Some(Instant::now());
                self.enjin_metrics_in_flight = false;
                self.enjin_metrics_rx = None;
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.enjin_metrics_in_flight = false;
                self.enjin_metrics_rx = None;
            }
        }
    }

    fn start_enjin_matrix_metrics_fetch(&mut self) {
        // Compile-time fixture isolation; absent from production builds.
        if cfg!(feature = "hf189-review") { return; }
        if self.enjin_metrics_in_flight { return; }
        if !self.snapshot.network.eq_ignore_ascii_case("mainnet") { return; }
        let (tx, rx) = mpsc::channel();
        self.enjin_metrics_rx = Some(rx);
        self.enjin_metrics_in_flight = true;
        self.last_enjin_metrics_refresh = ElapsedTimer::now();
        thread::spawn(move || {
            let result = fetch_enjin_matrix_metrics_direct().map_err(|err| format!("{err:#}"));
            let _ = tx.send(result);
        });
    }

    fn normalize_update_prefs_for_network(&mut self) {
        // Updates are tied to the installed build channel, not to the currently selected config.
        // This prevents a testnet canary update from replacing the mainnet install.
        let channel = build_channel();
        let desired_url = if channel == "testnet" { DEFAULT_TESTNET_UPDATE_URL } else { DEFAULT_MAINNET_UPDATE_URL };
        let current = self.prefs.update_url.trim();
        let should_migrate_url = current.is_empty()
            || current.eq_ignore_ascii_case(LEGACY_DEFAULT_UPDATE_URL)
            || current.eq_ignore_ascii_case(LEGACY_MAINNET_UPDATE_URL)
            || current.eq_ignore_ascii_case(LEGACY_TESTNET_UPDATE_URL)
            || (channel == "mainnet" && current.contains("/testnet/"))
            || (channel == "testnet" && current.contains("/mainnet/"));
        if should_migrate_url {
            self.prefs.update_url = desired_url.to_string();
            self.prefs_dirty = true;
        }
        // Auto-update booleans are user choices. Defaults remain enabled for a
        // new profile, but normalization must never turn an explicit opt-out
        // back on (HF127 made all three checkboxes effectively non-persistent).
        if self.prefs.pace_to_target_spacing {
            self.prefs.pace_to_target_spacing = false;
            self.prefs_dirty = true;
        }
    }

    fn is_mainnet_network(&self) -> bool {
        self.snapshot.network.trim().eq_ignore_ascii_case("mainnet")
    }

    fn version_network_label(&self) -> String {
        // Network/consensus details belong in their own telemetry, not the version label.
        APP_VERSION.to_string()
    }


    fn normalized_gpu_device_selector(&self) -> String {
        let selected = self.prefs.gpu_device_selector.trim();
        if selected.is_empty() { gpu_miner::GPU_DEVICE_ALL.to_string() } else { selected.to_string() }
    }

    fn gpu_selector_status_label(&self) -> String {
        let selected = self.normalized_gpu_device_selector();
        if selected.eq_ignore_ascii_case(gpu_miner::GPU_DEVICE_ALL) {
            let count = self.gpu_device_options.len();
            if count == 0 {
                "All high-performance GPUs (auto-detect at mining start)".to_string()
            } else {
                format!("All high-performance GPUs by default ({count} detected; integrated GPUs can be selected manually)")
            }
        } else if selected.eq_ignore_ascii_case(gpu_miner::GPU_DEVICE_ALL_DETECTED) {
            let count = self.gpu_device_options.len();
            if count == 0 {
                "All detected GPUs (experimental; auto-detect at mining start)".to_string()
            } else {
                format!("All detected GPUs (experimental, {count} device(s))")
            }
        } else {
            selected
        }
    }

    fn refresh_gpu_devices(&mut self) {
        self.gpu_device_options = gpu_miner::available_gpu_device_labels().unwrap_or_default();
        self.gpu_device_last_scan = Instant::now();
        if self.prefs.gpu_device_selector.trim().is_empty() {
            self.prefs.gpu_device_selector = gpu_miner::GPU_DEVICE_ALL.to_string();
            self.prefs_dirty = true;
        }
        let selected = self.prefs.gpu_device_selector.trim().to_string();
        if !selected.eq_ignore_ascii_case(gpu_miner::GPU_DEVICE_ALL)
            && !selected.eq_ignore_ascii_case(gpu_miner::GPU_DEVICE_ALL_DETECTED)
            && !self.gpu_device_options.iter().any(|d| d == &selected)
        {
            self.prefs.gpu_device_selector = gpu_miner::GPU_DEVICE_ALL.to_string();
            self.prefs_dirty = true;
        }
    }

    fn recompute_gpu_aggregate(&mut self) {
        if self.gpu_device_rates.is_empty() { return; }
        let mut entries = self.gpu_device_rates.iter().collect::<Vec<_>>();
        entries.sort_by(|a, b| a.0.cmp(b.0));
        self.gpu_hash_rate_hps = entries.iter().map(|(_, (hps, _, _))| *hps).sum::<f64>();
        self.gpu_total_hashes = entries.iter().map(|(_, (_, total, _))| *total).sum::<u64>();
        self.gpu_workers = entries.iter().map(|(_, (_, _, workers))| *workers).sum::<usize>();
        self.gpu_device = if entries.len() == 1 {
            entries[0].0.to_string()
        } else {
            format!("All ({} GPUs)", entries.len())
        };
    }

    fn total_hash_rate_hps(&self) -> f64 {
        self.hash_rate_hps.max(0.0) + self.gpu_hash_rate_hps.max(0.0)
    }

    fn cpu_hashing_active(&self) -> bool {
        self.miner.is_some() && self.hash_rate_hps > 0.5
    }

    fn gpu_hashing_active(&self) -> bool {
        self.miner.is_some() && self.gpu_hash_rate_hps > 0.5
    }

    fn truly_mining_active(&self) -> bool {
        self.miner.is_some() && self.total_hash_rate_hps() > 0.5
    }

    fn same_height_network_tip_conflict(&self) -> bool {
        self.snapshot.height > 0
            && self.snapshot.known_network_height == self.snapshot.height
            && !self.snapshot.best_hash.trim().is_empty()
            && !self.snapshot.known_network_hash.trim().is_empty()
            && self.snapshot.best_hash != self.snapshot.known_network_hash
    }

    fn mining_header_status(&self) -> (&'static str, egui::Color32) {
        if self.miner.is_none() {
            if self.mining_restart_plan.is_some() {
                return ("WAITING", egui::Color32::from_rgb(236, 190, 78));
            }
            return ("IDLE", egui::Color32::GRAY);
        }
        if self.truly_mining_active() {
            return ("MINING", egui::Color32::from_rgb(80, 205, 130));
        }

        let mut context = self.status_line.to_ascii_lowercase();
        if let Some(error) = &self.last_error {
            context.push(' ');
            context.push_str(&error.to_ascii_lowercase());
        }
        let waiting = [
            "waiting",
            "paused",
            "catch-up",
            "catchup",
            "syncing",
            "green-light",
            "acknowledgement",
            "pending block",
            "competing tip",
            "re-anchor",
        ]
        .iter()
        .any(|needle| context.contains(needle));

        if waiting {
            ("WAITING", egui::Color32::from_rgb(236, 190, 78))
        } else {
            ("PREPARING", egui::Color32::from_rgb(90, 170, 255))
        }
    }

    fn mining_mode_short(&self) -> &'static str {
        let mode = self
            .miner
            .as_ref()
            .map(|miner| &miner.mode)
            .or_else(|| self.mining_restart_plan.as_ref().map(|plan| &plan.mode));
        if matches!(mode, Some(MinerRunMode::Pool { .. })) { "P" } else { "S" }
    }

    fn mining_status_dot_text(&self, active: bool) -> &'static str {
        if active { "●" } else { "○" }
    }

    fn mining_controls_header_text(&self) -> String {
        "Mining controls".to_string()
    }

    fn miner_telemetry_header_text(&self) -> String {
        "Miner telemetry".to_string()
    }

    fn mining_controls_header_suffix(&self) -> &'static str {
        if self.miner.is_some() { self.mining_mode_short() } else { "-" }
    }

    fn hashrate_text_meter_hf96(&self, segments: usize) -> String {
        let total = self.total_hash_rate_hps();
        let peak = self.prefs.mining_peak_hash_rate_hps.max(total).max(1.0);
        let fraction = (total / peak).clamp(0.0, 1.0);
        let filled = ((segments as f64) * fraction).round().clamp(0.0, segments as f64) as usize;
        let mut out = String::with_capacity(segments + 2);
        out.push('[');
        for idx in 0..segments {
            out.push(if idx < filled { '=' } else { '-' });
        }
        out.push(']');
        out
    }

    fn update_hashrate_records(&mut self) {
        let total = self.total_hash_rate_hps();
        if total <= 0.5 { return; }
        let mut changed = false;
        if total > self.prefs.mining_peak_hash_rate_hps {
            self.prefs.mining_peak_hash_rate_hps = total;
            changed = true;
        }
        if self.hash_rate_hps > self.prefs.mining_peak_cpu_hash_rate_hps {
            self.prefs.mining_peak_cpu_hash_rate_hps = self.hash_rate_hps;
            changed = true;
        }
        if self.gpu_hash_rate_hps > self.prefs.mining_peak_gpu_hash_rate_hps {
            self.prefs.mining_peak_gpu_hash_rate_hps = self.gpu_hash_rate_hps;
            changed = true;
        }
        if changed { self.prefs_dirty = true; }
    }

    fn ui_status_dot_png(&self, ui: &mut egui::Ui, active: bool, size: f32) {
        let texture = if active { self.online_icon.as_ref() } else { self.offline_icon.as_ref() };
        if let Some(texture) = texture {
            let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(size, size));
            ui.add(egui::Image::from_texture(sized));
        } else {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
            let color = if active { egui::Color32::from_rgb(60, 220, 120) } else { egui::Color32::from_gray(110) };
            ui.painter().circle_filled(rect.center(), size * 0.38, color);
        }
    }

    fn ui_disclosure_glyph(&self, ui: &mut egui::Ui, open: bool) {
        let glyph = if open { "v" } else { ">" };
        ui.label(egui::RichText::new(glyph).strong().weak());
    }

    fn ui_mining_mode_badge(&self, ui: &mut egui::Ui) {
        let active = self.truly_mining_active();
        ui.horizontal(|ui| {
            let text = self.mining_controls_header_suffix();
            self.ui_status_dot_png(ui, active, 12.0);
            ui.add_space(2.0);
            let color = if active { egui::Color32::from_rgb(80, 230, 135) } else { ui.visuals().weak_text_color() };
            ui.label(egui::RichText::new(text).strong().color(color));
        }).response.on_hover_text("Mining status: green = actively hashing. S = solo mining, P = pool mining.");
    }


    fn ui_mining_controls_header_hf99(&self, ui: &mut egui::Ui) {
        self.ui_icon(ui, "mining-controls", 16.0);
        ui.label(egui::RichText::new(self.mining_controls_header_text()).strong());
        ui.add_space(4.0);
        self.ui_mining_mode_badge(ui);
    }

    fn ui_miner_telemetry_header_hf99(&self, ui: &mut egui::Ui) {
        self.ui_icon(ui, "miner-telemetry", 16.0);
        ui.label(egui::RichText::new(self.miner_telemetry_header_text()).strong());
        ui.add_space(8.0);
        self.ui_status_dot_png(ui, self.cpu_hashing_active(), 12.0);
        ui.label(egui::RichText::new(format!("CPU {}", format_hps(self.hash_rate_hps))).strong());
        ui.add_space(8.0);
        self.ui_status_dot_png(ui, self.gpu_hashing_active(), 12.0);
        let gpu_text = if self.gpu_workers == 0 && self.gpu_hash_rate_hps <= 0.5 { "off".to_string() } else { format_hps(self.gpu_hash_rate_hps) };
        ui.label(egui::RichText::new(format!("GPU {}", gpu_text)).strong());
        ui.add_space(10.0);
        let meter_width = ui.available_width().clamp(140.0, 360.0);
        self.ui_hashrate_horizontal_meter_sized(ui, meter_width, 12.0);
    }

    fn ui_hashrate_horizontal_meter(&self, ui: &mut egui::Ui) {
        self.ui_hashrate_horizontal_meter_sized(ui, ui.available_width().clamp(180.0, 520.0), 14.0);
    }

    fn ui_hashrate_horizontal_meter_sized(&self, ui: &mut egui::Ui, width: f32, height: f32) {
        let total = self.total_hash_rate_hps();
        let peak = self.prefs.mining_peak_hash_rate_hps.max(total).max(1.0);
        let fraction = (total / peak).clamp(0.0, 1.0) as f32;
        let active = self.truly_mining_active();
        let width = width.clamp(120.0, 520.0);
        let height = height.clamp(10.0, 18.0);
        let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        let bg = if ui.visuals().dark_mode { egui::Color32::from_gray(34) } else { egui::Color32::from_gray(210) };
        let outline = if active { egui::Color32::from_rgb(72, 210, 120) } else { egui::Color32::from_gray(110) };
        let rounding = height * 0.5;
        painter.rect_filled(rect, rounding, bg);
        painter.rect_stroke(rect, rounding, egui::Stroke::new(1.0, outline), egui::StrokeKind::Inside);
        let fill_w = (rect.width() * fraction).clamp(0.0, rect.width());
        if fill_w > 1.0 {
            let fill_rect = egui::Rect::from_min_size(rect.min, egui::vec2(fill_w, rect.height()));
            let fill = if active { egui::Color32::from_rgb(54, 204, 116) } else { egui::Color32::from_gray(120) };
            painter.rect_filled(fill_rect.shrink(2.0), rounding.max(4.0) - 1.0, fill);
            if active {
                let t = (self.app_started.elapsed().as_secs_f32() * 0.55).fract();
                let x = rect.left() + fill_w * t;
                painter.line_segment(
                    [egui::pos2(x, rect.top() + 2.0), egui::pos2(x, rect.bottom() - 2.0)],
                    egui::Stroke::new(1.8, egui::Color32::from_rgba_unmultiplied(235, 255, 235, 185)),
                );
            }
        }
        response.on_hover_text(format!(
            "Live total hashrate: {}
Personal GUI record: {}
The bar uses your local record as the dynamic max.",
            format_hps(total),
            format_hps(self.prefs.mining_peak_hash_rate_hps.max(total)),
        ));
    }

    fn ui_hashrate_vertical_meter(&self, ui: &mut egui::Ui, label: &str, current: f64, peak: f64, active: bool) {
        // HF106/v1.6.9: fixed-size meter cell. Do not use vertical_centered(),
        // because on wide panels it can consume the whole remaining row width and
        // push CPU/GPU meters to the far right.
        let cell_width = 56.0;
        let meter_width = 38.0;
        let meter_height = 108.0;
        ui.allocate_ui_with_layout(
            egui::vec2(cell_width, meter_height + 42.0),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                let peak = peak.max(current).max(1.0);
                let fraction = (current / peak).clamp(0.0, 1.0) as f32;
                let (rect, response) = ui.allocate_exact_size(egui::vec2(meter_width, meter_height), egui::Sense::hover());
                let painter = ui.painter_at(rect);
                let bg = if ui.visuals().dark_mode { egui::Color32::from_gray(30) } else { egui::Color32::from_gray(220) };
                let outline = if active { egui::Color32::from_rgb(72, 210, 120) } else { egui::Color32::from_gray(115) };
                painter.rect_filled(rect, 8, bg);
                painter.rect_stroke(rect, 8, egui::Stroke::new(1.0, outline), egui::StrokeKind::Inside);
                let fill_h = (rect.height() * fraction).clamp(0.0, rect.height());
                if fill_h > 1.0 {
                    let fill_rect = egui::Rect::from_min_max(
                        egui::pos2(rect.left() + 3.0, rect.bottom() - 3.0 - fill_h),
                        egui::pos2(rect.right() - 3.0, rect.bottom() - 3.0),
                    );
                    let fill = if active { egui::Color32::from_rgb(54, 204, 116) } else { egui::Color32::from_gray(120) };
                    painter.rect_filled(fill_rect, 6, fill);
                    if active {
                        let t = (self.app_started.elapsed().as_secs_f32() * 0.65).fract();
                        let y = fill_rect.bottom() - fill_rect.height() * t;
                        painter.line_segment(
                            [egui::pos2(fill_rect.left() + 3.0, y), egui::pos2(fill_rect.right() - 3.0, y)],
                            egui::Stroke::new(1.6, egui::Color32::from_rgba_unmultiplied(235, 255, 235, 180)),
                        );
                    }
                }
                response.on_hover_text(format!("{label}
Current: {}
Personal record: {}", format_hps(current), format_hps(peak)));
                ui.label(egui::RichText::new(label).strong());
                ui.small(format_hps(current));
            },
        );
    }

    fn ui_hashrate_vertical_meters(&self, ui: &mut egui::Ui) {
        // HF106/v1.6.9: compact left-anchored personal meters.
        ui.vertical(|ui| {
            ui.label(egui::RichText::new("Personal hashrate meters").strong());
            ui.small("Dynamic max = your local GUI record");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                self.ui_hashrate_vertical_meter(ui, "Total", self.total_hash_rate_hps(), self.prefs.mining_peak_hash_rate_hps, self.truly_mining_active());
                ui.add_space(22.0);
                self.ui_hashrate_vertical_meter(ui, "CPU", self.hash_rate_hps, self.prefs.mining_peak_cpu_hash_rate_hps, self.cpu_hashing_active());
                ui.add_space(10.0);
                self.ui_hashrate_vertical_meter(ui, "GPU", self.gpu_hash_rate_hps, self.prefs.mining_peak_gpu_hash_rate_hps, self.gpu_hashing_active());
            });
        });
    }

    fn best_known_network_height(&self) -> u32 {
        // HF106/v1.6.9: canonical progress/mining UI must not be driven by
        // arbitrary reachable peers or cached blockstream rows. A random peer can
        // advertise a future/local branch and should remain telemetry only. Use
        // the locally validated height plus official/direct seed-derived heights
        // only; recent block rows are rendered from this value, not vice versa.
        let official_known = self
            .snapshot
            .known_network_height
            .max(self.snapshot.direct_network_height)
            .max(if self
                .hf129_retained_catchup_target_at
                .map(|seen| seen.elapsed() <= Duration::from_secs(3 * 60))
                .unwrap_or(false)
            {
                self.hf129_retained_catchup_target_height
            } else {
                0
            });
        self.snapshot.height.max(official_known)
    }

    fn sync_progress_fraction(&self) -> f32 {
        // Elapsed time and queued work cannot advance a verified block count.
        hf132_observed_sync_fraction(self.snapshot.height, self.best_known_network_height())
    }

    fn sync_progress_rows(&self, label: &str) -> (String, String, String) {
        if let Some(replay) = validation_progress::snapshot(&self.snapshot.data_dir) {
            return (
                "Validating saved chain".to_string(),
                format!("Checked #{} / #{} | observed network #{}", replay.checked_height,
                    replay.target_height, self.best_known_network_height()),
                format!("{}s elapsed | Network catch-up continues after local validation", replay.elapsed_seconds),
            );
        }
        let elapsed = if self.wallet_sync_in_flight {
            self.last_wallet_sync.elapsed().as_secs()
        } else if self.snapshot_in_flight {
            self.last_refresh.elapsed().as_secs()
        } else {
            self.initial_loading_started_at.elapsed().as_secs()
        };
        let local = self.snapshot.height;
        let known = self.best_known_network_height();
        let rate = hf132_recent_sync_rate(self.sync_progress_rate_bps, self.sync_progress_last_sample.elapsed());
        let detail = if known > local {
            let remaining = known.saturating_sub(local);
            let source = if self.snapshot.known_network_height >= known { "official seeds" }
                else if self.snapshot.direct_network_height >= known { "direct peers" }
                else { "local block stream" };
            let rate_extra = if rate > 0.01 {
                let bpm = rate * 60.0;
                let eta_secs = (remaining as f32 / rate).max(1.0);
                let eta = if eta_secs < 90.0 { format!("{:.0}s", eta_secs) } else { format!("{:.1}m", eta_secs / 60.0) };
                format!(" | live rate {:.1} block(s)/min | ETA {eta}", bpm)
            } else {
                " | measuring live catch-up rate".to_string()
            };
            format!("local #{local} -> {source} #{known} | {remaining} block(s) remaining{rate_extra}")
        } else if known > 0 {
            if self.same_height_network_tip_conflict() {
                format!("local #{local} matches the observed height, but the tip hash differs | canonical verification pending")
            } else {
                format!("local #{local} matches the last observed height #{known} | peer freshness and wallet verification are separate")
            }
        } else {
            "discovering official/peer tip | waiting for first height sample".to_string()
        };
        let meta = format!("{elapsed}s elapsed | Height ratio uses the last observed tip; wallet refresh and network verification finish separately");
        (label.to_string(), detail, meta)
    }

    fn ui_sync_progress_bar_rows(&self, ui: &mut egui::Ui, label: &str, rows: usize) {
        let (headline, detail, meta) = self.sync_progress_rows(label);
        let fraction = validation_progress::snapshot(&self.snapshot.data_dir)
            .map(|replay| replay.checked_height as f32 / replay.target_height.max(1) as f32)
            .unwrap_or_else(|| self.sync_progress_fraction());
        ui.add(egui::ProgressBar::new(fraction).show_percentage().text(headline));
        if rows >= 3 {
            ui.small(detail);
            ui.small(meta);
        } else {
            ui.small(format!("{} | {}", detail, meta));
        }
    }

    fn ui_sync_progress_bar(&self, ui: &mut egui::Ui, label: &str) {
        self.ui_sync_progress_bar_rows(ui, label, 2);
    }

    fn refresh_snapshot(&mut self) {
        match read_snapshot_for_payout(&self.prefs.config_path, &self.prefs.payout_address) {
            Ok(snapshot) => self.apply_snapshot(snapshot),
            Err(err) => {
                self.last_error = Some(format!("Refresh failed: {err:#}"));
            }
        }
        self.last_refresh = ElapsedTimer::now();
        self.update_runtime_identity();
    }

    fn apply_snapshot(&mut self, mut snapshot: ChainSnapshot) {
        // HF129: background and wallet readers can finish out of order. The
        // sequence is assigned while the immutable canonical chain is captured,
        // not when a thread is requested, so an older capture can never roll the
        // GUI height/hash/recent-block list back over a newer one.
        let apply_full_snapshot = hf129_snapshot_capture_is_newer(
            self.last_applied_snapshot_capture_seq,
            snapshot.capture_seq,
        );
        let apply_head = hf129_snapshot_capture_is_newer(
            self.last_applied_snapshot_head_capture_seq,
            snapshot.head_capture_seq,
        );
        if !apply_full_snapshot && !apply_head {
            return;
        }
        if apply_head && !apply_full_snapshot {
            // A long wallet/derived reader may carry an older full capture but a
            // newer final head capture. Apply only the canonical head lane; do
            // not roll activity back over a newer full result. QUB balances
            // were recomputed against this head and travel with its identity.
            self.last_applied_snapshot_head_capture_seq = snapshot.head_capture_seq;
            self.handle_snapshot_tip_change(&snapshot);
            self.last_observed_tip_hash = snapshot.best_hash.clone();
            self.last_observed_height = snapshot.height;
            hf129_preserve_newer_snapshot_head(&snapshot, &mut self.snapshot);
            if snapshot.height >= self.hf129_retained_catchup_target_height {
                self.hf129_retained_catchup_target_height = 0;
                self.hf129_retained_catchup_target_at = None;
            }
            self.last_refresh = ElapsedTimer::now();
            self.update_runtime_identity();
            return;
        }
        if apply_full_snapshot && !apply_head {
            // The full/derived lane can be newer while its final head capture
            // is older (two independent receiver queues can be polled out of
            // completion order). Keep the newer canonical head already shown
            // by the GUI while accepting the newer derived payload.
            hf129_preserve_newer_snapshot_head(&self.snapshot, &mut snapshot);
        }
        self.last_applied_snapshot_capture_seq = snapshot.capture_seq;
        if apply_head {
            self.last_applied_snapshot_head_capture_seq = snapshot.head_capture_seq;
        }
        let now = Instant::now();
        let sample_secs = now.duration_since(self.sync_progress_last_sample).as_secs_f32();
        if sample_secs >= 1.0 {
            if self.sync_progress_last_height == 0 && snapshot.height > 1 {
                // HF79/v1.6.0: the first real snapshot can jump from default 0
                // to current mainnet height. Treat that as the baseline, not a
                // fake 10k+ blocks/sec progress sample.
                self.sync_progress_rate_bps = 0.0;
            } else if snapshot.height > self.sync_progress_last_height {
                let delta = snapshot.height.saturating_sub(self.sync_progress_last_height) as f32;
                let instant_rate = delta / sample_secs.max(0.001);
                self.sync_progress_rate_bps = if self.sync_progress_rate_bps <= 0.0 {
                    instant_rate
                } else {
                    (self.sync_progress_rate_bps * 0.65) + (instant_rate * 0.35)
                };
            } else {
                self.sync_progress_rate_bps = 0.0;
            }
            self.sync_progress_last_height = snapshot.height;
            self.sync_progress_last_sample = now;
        }
        if self.prefs.payout_address.trim().is_empty() && !snapshot.default_address.is_empty() {
            self.prefs.payout_address = snapshot.default_address.clone();
        }
        self.handle_snapshot_tip_change(&snapshot);
        self.last_observed_tip_hash = snapshot.best_hash.clone();
        self.last_observed_height = snapshot.height;
        if snapshot.height >= self.hf129_retained_catchup_target_height {
            self.hf129_retained_catchup_target_height = 0;
            self.hf129_retained_catchup_target_at = None;
        }
        self.snapshot = snapshot;
        self.ensure_pool_selection_from_last();
        self.last_error = None;
        if self.last_success.as_deref().map(|s| s.contains("Startup sync is still running")).unwrap_or(false) {
            self.last_success = None;
        }
        let was_initial_loading = self.initial_loading;
        if self.initial_loading {
            self.initial_loading = false;
            self.hf85_last_auto_catchup_sync = ElapsedTimer::with_elapsed(Duration::from_secs(60));
        }
        if self.prefs.setup_complete && !self.p2p_node_started && matches!(self.snapshot.network.as_str(), "mainnet" | "testnet") {
            self.ensure_p2p_node_started();
            self.hf85_last_auto_catchup_sync = ElapsedTimer::now();
            spawn_hf85_catchup_pulse(self.prefs.config_path.clone(), false);
            self.status_line = if was_initial_loading {
                "QUB Core ready: local wallet/blocks are visible; QUB Core network catch-up is detached in the background.".to_string()
            } else {
                "QUB Core local snapshot is live; starting delayed network catch-up in the background.".to_string()
            };
        } else if was_initial_loading {
            self.status_line = "QUB Core ready: local wallet/blocks are visible.".to_string();
        }
        self.update_runtime_identity();
    }

    fn hf134_record_sync_status(&mut self) {
        if self.hf134_last_sync_log.elapsed() < Duration::from_secs(15) { return; }
        self.hf134_last_sync_log = ElapsedTimer::now();
        let record = serde_json::json!({
            "unix_ms": hf85_now_ms(), "version": APP_VERSION,
            "local_height": self.snapshot.height, "local_tip": self.snapshot.best_hash,
            "observed_height": self.best_known_network_height(),
            "writer": p2p::hf134_sync_writer_status(),
            "validation": validation_progress::snapshot(&self.snapshot.data_dir),
            "gui_request_running": hf85_catchup_running(),
            "gui_request_elapsed_secs": hf85_catchup_elapsed_secs(),
        });
        let path = app_write_path("data/hf134-sync.jsonl");
        // Bounded, public chain/process diagnostics only; no wallet material.
        let _ = (|| -> std::io::Result<()> {
            use std::io::Write;
            if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
            if std::fs::metadata(&path).map(|m| m.len() > 2 * 1024 * 1024).unwrap_or(false) {
                let previous = path.with_extension("previous.jsonl");
                let _ = std::fs::remove_file(&previous);
                std::fs::rename(&path, previous)?;
            }
            let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
            writeln!(file, "{record}")
        })();
    }

    fn maybe_start_hf85_auto_catchup_sync(&mut self) {
        if !self.prefs.setup_complete || self.initial_loading { return; }
        // A timer tick while a request is running neither starts work nor
        // observes progress. Preserve the worker's real status until it ends.
        if hf85_catchup_running() { return; }
        // HF106: snapshot refresh is a UI read and must not suppress catch-up.
        // Otherwise a slow balance/activity snapshot can freeze network progress.
        // Wallet derivation is a reader and must not suppress the detached
        // canonical writer. The snapshot capture gate is short and readers are
        // independently ordered before application.
        if !matches!(self.snapshot.network.as_str(), "mainnet" | "testnet") { return; }

        let local = self.snapshot.height;
        let known = self.best_known_network_height();

        // HF106: if no network height has been sampled yet, still send a bounded
        // detached catch-up/probe pulse. HF82 could sit forever at #0/unknown
        // because the first sync worker owned both discovery and wallet loading.
        if known == 0 {
            if self.hf85_last_auto_catchup_sync.elapsed() >= Duration::from_secs(20) {
                self.hf85_last_auto_catchup_sync = ElapsedTimer::now();
                self.status_line = "QUB Core background catch-up pulse: discovering official/peer tip after local wallet loaded.".to_string();
                spawn_hf85_catchup_pulse(self.prefs.config_path.clone(), false);
            }
            return;
        }

        if known <= local {
            if local != self.hf85_auto_catchup_last_height {
                self.hf85_auto_catchup_last_height = local;
                self.hf85_auto_catchup_stale_since = Instant::now();
            }
            // Even when the last fast snapshot only knows the local height, keep
            // a low-frequency official/peer pulse alive. This is the safety net
            // for users who leave QUB Core open overnight without pressing Sync.
            if self.hf85_last_auto_catchup_sync.elapsed() >= Duration::from_secs(18) {
                self.hf85_last_auto_catchup_sync = ElapsedTimer::now();
                self.status_line = format!("QUB Core heartbeat catch-up: last visible local #{} matches the last observed height; checking peers for a fresh tip.", local);
                spawn_hf85_catchup_pulse(self.prefs.config_path.clone(), false);
            }
            return;
        }

        if local != self.hf85_auto_catchup_last_height {
            self.hf85_auto_catchup_last_height = local;
            self.hf85_auto_catchup_stale_since = Instant::now();
        }

        let gap = known.saturating_sub(local);
        let stalled_for = self.hf85_auto_catchup_stale_since.elapsed();
        let mining_or_waiting = self.miner.is_some() || matches!(self.mining_phase, MiningPhase::Preparing | MiningPhase::Mining);

        // HF131: peer-display heights are discovery hints, never authority to
        // stop a mining controller. Its canonical safety/template/watch/submit
        // guards own that decision using the locally validated chain. In
        // particular, a stale or falsely advertised high tip must not strand
        // a Pool intent in an official-seed-only restart loop.

        let force_strong = stalled_for >= Duration::from_secs(45) || gap >= 4;
        let interval = if force_strong { Duration::from_secs(5) }
            else if mining_or_waiting || gap >= 2 { Duration::from_secs(9) }
            else { Duration::from_secs(14) };

        if self.hf85_last_auto_catchup_sync.elapsed() >= interval {
            self.hf85_last_auto_catchup_sync = ElapsedTimer::now();
            self.status_line = format!(
                "QUB Core detached catch-up: local #{} -> observed #{} ({} block(s) difference, unchanged for {}s). Mining validates its parent independently.",
                local,
                known,
                gap,
                stalled_for.as_secs()
            );
            spawn_hf130_catchup_pulse(self.prefs.config_path.clone(), Hf130CatchupRequest::Automatic);
        }
    }


    fn poll_hf85_catchup_completion(&mut self) {
        let outcome = hf129_latest_catchup_outcome().unwrap_or_default();
        let epoch = outcome.epoch;
        if epoch == self.hf85_seen_catchup_epoch {
            return;
        }
        self.hf85_seen_catchup_epoch = epoch;
        if outcome.writer_acquired && outcome.fresh_at_tip {
            // A newer authoritative writer has proven the current canonical
            // height/hash. Replace a stale prior target instead of retaining one
            // bad/high observation forever and permanently blocking mining.
            self.hf129_retained_catchup_target_height = outcome.after_height;
            self.hf129_retained_catchup_target_at = Some(Instant::now());
        } else if self.snapshot.network != "regtest"
            && matches!(outcome.reason.as_str(), "manual-deep-repair" | "auto-deep-repair") {
            // The deep repair path is official-only. Generic adaptive peer
            // telemetry from ordinary auto ladders must never become a durable
            // canonical target that can pause every miner indefinitely.
            self.hf129_retained_catchup_target_height = self
                .hf129_retained_catchup_target_height
                .max(outcome.target_height);
            self.hf129_retained_catchup_target_at = Some(Instant::now());
        }
        if outcome.progressed {
            self.hf85_auto_catchup_stale_since = Instant::now();
        }
        // No-work outcomes must not turn a five-second writer-busy retry into
        // a full wallet/registry scan. Normal refresh still updates peer hints.
        let refresh_needed = outcome.progressed
            || (outcome.writer_acquired && !outcome.after_tip_hash.is_empty()
                && outcome.after_tip_hash != self.snapshot.best_hash);
        self.hf86_force_quick_snapshot |= refresh_needed;
        self.status_line = if outcome.reason == "regtest-local-only" {
            "Regtest wallet refreshed locally. Press Sync to catch up from the configured peers.".to_string()
        } else if outcome.terminal == "waiting-startup-validation" {
            "Validating the saved chain before network catch-up. Sync remains queued; peer discovery continues.".to_string()
        } else if outcome.terminal == "p2p-disabled" {
            "Network Sync is disabled in the active configuration; the wallet refresh is local only.".to_string()
        } else if outcome.reason == "regtest-peer-sync" {
            if outcome.progressed {
                format!("Regtest peer Sync progressed #{} -> #{} ({}); refreshing the wallet view.",
                    outcome.before_height, outcome.after_height, shorten_hash(&outcome.after_tip_hash))
            } else if outcome.writer_busy {
                "Regtest peer Sync found an active writer. Wait for it to finish, then press Sync again.".to_string()
            } else {
                format!("Regtest peer Sync ended with {} at #{} ({}). No blocks were adopted; if behind, check the configured peer and press Sync again.",
                    outcome.terminal, outcome.after_height, shorten_hash(&outcome.after_tip_hash))
            }
        } else if outcome.progressed {
            format!(
                "QUB Core catch-up progressed #{} -> #{} ({}); refreshing the live wallet and Recent Blocks view.",
                outcome.before_height,
                outcome.after_height,
                shorten_hash(&outcome.after_tip_hash)
            )
        } else if outcome.fresh_at_tip {
            format!(
                "QUB Core catch-up verified the fresh canonical tip at #{}; refreshing the live wallet and Recent Blocks view.",
                outcome.after_height
            )
        } else if outcome.writer_busy {
            format!("Catch-up is waiting for the current sync worker: {}. This request checked no blocks; automatic retry remains scheduled.",
                p2p::hf134_sync_writer_status().unwrap_or_else(|| outcome.active_writer.clone()))
        } else if !outcome.error.trim().is_empty() {
            self.last_error = Some(format!(
                "QUB Core catch-up {} failed: {}",
                outcome.reason, outcome.error
            ));
            if self.snapshot.network == "regtest" {
                "Regtest peer Sync failed. Check the error and configured peer, then press Sync again.".to_string()
            } else {
                "QUB Core catch-up failed; automatic retry remains scheduled.".to_string()
            }
        } else {
            format!(
                "QUB Core catch-up ended with {} and no canonical progress; observed target #{}. Automatic retry remains scheduled.",
                outcome.terminal,
                outcome.target_height
            )
        };
        if !refresh_needed { return; }
        if self.snapshot_in_flight || hf88_snapshot_worker_running() {
            // HF106: do not abandon an existing snapshot worker. Abandoning it
            // created the HF87 repeated timeout loop and queued extra readers
            // behind the storage mutex. The next normal tick will refresh once
            // the active reader finishes.
            self.hf86_force_quick_snapshot = true;
            return;
        }
        self.start_background_snapshot_refresh();
    }

    fn poll_snapshot_refresh(&mut self) {
        let polled = self.snapshot_rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(Ok(snapshot))) => {
                let wallet_requested = self.wallet_sync_in_flight;
                self.wallet_sync_in_flight = false;
                self.snapshot_in_flight = false;
                self.snapshot_rx = None;
                self.hf88_snapshot_backoff_until = None;
                self.hf88_snapshot_timeout_count = 0;
                self.hf88_last_snapshot_success = Instant::now();
                self.last_refresh = self.hf88_last_snapshot_success.into();
                self.apply_snapshot(snapshot);
                if wallet_requested {
                    // Space automatic scans from real completion. A slow read
                    // must not make the next timer immediately start another.
                    self.last_wallet_sync = ElapsedTimer::now();
                    self.status_line = "Local wallet snapshot refreshed. Network Sync/Repair reports its verified result separately.".to_string();
                }
            }
            Some(Ok(Err(err))) => {
                self.snapshot_in_flight = false;
                self.snapshot_rx = None;
                self.hf86_force_quick_snapshot = true;
                self.hf88_snapshot_backoff_until = Some(Instant::now() + Duration::from_secs(2));
                if hf132_snapshot_read_deferred(&err) {
                    self.status_line = "Local wallet snapshot deferred while the chain owner is busy; retaining the last view and retrying.".to_string();
                    if self.initial_loading_started_at.elapsed() > Duration::from_secs(20) {
                        self.initial_loading = false;
                    }
                } else {
                    self.wallet_sync_in_flight = false;
                    self.initial_loading = false;
                    self.hf88_snapshot_backoff_until = Some(Instant::now() + Duration::from_secs(15));
                    self.last_error = Some(format!("Refresh failed: {err}"));
                }
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {
                if self.snapshot_in_flight {
                    let elapsed = self.last_refresh.elapsed().as_secs();
                    if !self.initial_loading && elapsed > 90 {
                        // HF123: keep the one real worker attached. Releasing the
                        // receiver/gate while the worker was still alive produced
                        // repeated readers and rapidly alternating status lines.
                        self.status_line = format!(
                            "Local wallet snapshot has not returned after {elapsed}s; the displayed height is the last completed read. Network progress is reported separately."
                        );
                    } else if self.initial_loading && elapsed > 20 {
                        // HF72/v1.5.8: do not keep non-mining users trapped on the
                        // splash screen. The verified startup worker continues in the
                        // background and will apply the fresh snapshot when it returns.
                        self.initial_loading = false;
                        self.status_line = "QUB Core opened while the local snapshot is still loading. Network catch-up is paused until wallet/blocks are visible.".to_string();
                    } else if self.miner.is_none() {
                        let local = self.snapshot.height;
                        let known = self.best_known_network_height();
                        if hf85_catchup_running() && known > local {
                            self.status_line = format!("QUB Core catch-up request active for {}s. Last visible local #{local}, observed #{known}; awaiting the local wallet reader.", hf85_catchup_elapsed_secs());
                        } else if known > local {
                            self.status_line = format!("Startup/background chain refresh: local #{local} -> network #{known} ({} block(s) remaining)... {elapsed}s elapsed", known.saturating_sub(local));
                        } else {
                            self.status_line = format!("Startup/background chain refresh: verifying latest tip and wallet state... {elapsed}s elapsed");
                        }
                    }
                }
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.wallet_sync_in_flight = false;
                self.snapshot_in_flight = false;
                self.snapshot_rx = None;
                self.initial_loading = false;
                self.hf86_force_quick_snapshot = true;
                self.hf88_snapshot_backoff_until = Some(Instant::now() + Duration::from_secs(2));
                self.last_error = Some("Local wallet snapshot reader disconnected; retrying.".to_string());
            }
        }
    }

    fn start_background_snapshot_refresh(&mut self) {
        if self.snapshot_in_flight { return; }
        if let Some(until) = self.hf88_snapshot_backoff_until {
            if Instant::now() < until { return; }
            self.hf88_snapshot_backoff_until = None;
        }
        let config_path = self.prefs.config_path.clone();
        let payout_address = self.prefs.payout_address.clone();
        let startup_sync = self.initial_loading;
        let startup_snapshot = startup_sync || self.snapshot.network == "not loaded";
        let spawned = hf132_spawn_snapshot_reader(Arc::clone(hf132_snapshot_reader_gate()), move || {
            if startup_snapshot {
                read_snapshot_for_payout_startup(&config_path, &payout_address)
            } else {
                read_snapshot_for_payout_quick(&config_path, &payout_address)
            }
        });
        match spawned {
            Ok(Some(rx)) => {
                self.snapshot_rx = Some(rx);
                self.snapshot_in_flight = true;
                self.hf86_force_quick_snapshot = false;
                self.last_refresh = ElapsedTimer::now();
                if startup_sync {
                    self.status_line = "Startup: loading local wallet/blocks first; network catch-up starts after the local view is visible...".to_string();
                }
            }
            Ok(None) => {
                // All refresh sources share admission. A real attached worker
                // remains responsible for its result; a timer never replaces it.
                self.hf88_snapshot_backoff_until = Some(Instant::now() + Duration::from_secs(2));
            }
            Err(err) => {
                self.wallet_sync_in_flight = false;
                self.hf86_force_quick_snapshot = true;
                self.hf88_snapshot_backoff_until = Some(Instant::now() + Duration::from_secs(2));
                self.last_error = Some(format!("Could not start wallet snapshot reader: {err:#}"));
            }
        }
    }

    fn start_tx_status_check(&mut self, txid: String) {
        if self.tx_status_in_flight || txid.trim().is_empty() { return; }
        let config_path = self.prefs.config_path.clone();
        let (tx, rx) = mpsc::channel();
        self.tx_status_rx = Some(rx);
        self.tx_status_in_flight = true;
        thread::spawn(move || {
            let id_for_result = txid.clone();
            let result = query_gui_tx_status(&config_path, &txid)
                .map(|status| (id_for_result, status))
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(result);
        });
    }

    fn poll_tx_status(&mut self) {
        let polled = self.tx_status_rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(Ok((txid, status)))) => {
                self.tx_status_in_flight = false;
                self.tx_status_rx = None;
                self.apply_tx_status_result(&txid, status);
            }
            Some(Ok(Err(err))) => {
                self.tx_status_in_flight = false;
                self.tx_status_rx = None;
                self.apply_tx_status_error(err);
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.tx_status_in_flight = false;
                self.tx_status_rx = None;
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }
    }

    fn apply_tx_status_error(&mut self, err: String) {
        let msg = format!("Status check warning: {err}");
        if self.send_dialog.status == SendDialogStatus::Pending { self.send_dialog.message = msg.clone(); }
        if self.conversion_dialog.status == SendDialogStatus::Pending { self.conversion_dialog.message = msg.clone(); }
        if self.qub_jin_dialog.status == SendDialogStatus::Pending { self.qub_jin_dialog.message = msg.clone(); }
        if self.buy_jin_dialog.status == SendDialogStatus::Pending { self.buy_jin_dialog.message = msg.clone(); }
        if self.pool_dialog.status == SendDialogStatus::Pending { self.pool_dialog.message = msg.clone(); }
        if !self.library_dialog.pending_txid.is_empty() { self.library_dialog.message = msg.clone(); }
        if self.qns_dialog.status == QnsDialogStatus::Pending { self.qns_dialog.message = msg; }
    }

    fn apply_tx_status_result(&mut self, txid: &str, status: TxUiStatus) {
        if self.send_dialog.status == SendDialogStatus::Pending && self.send_dialog.txid == txid {
            match &status {
                TxUiStatus::Confirmed { height, confirmations } => {
                    self.send_dialog.status = SendDialogStatus::Confirmed;
                    self.send_dialog.last_checked_height = *height;
                    self.send_dialog.message = format!("Confirmed in block #{} with {} confirmation(s). Receiver balance should update after sync.", height, confirmations);
                    self.last_success = Some(format!("Transaction confirmed in block #{}.", height));
                    self.start_background_snapshot_refresh();
                }
                TxUiStatus::PendingMempool => {
                    self.send_dialog.message = format!("Pending in local mempool. acknowledged_by_peers={}. Durable delivery retry remains active until confirmation.", self.send_dialog.relayed_to_peers);
                }
                TxUiStatus::NotFound => {
                    self.send_dialog.message = "Transaction is not visible in the local active chain or mempool yet. QUB Core will keep checking in the background.".to_string();
                }
            }
        }

        if self.conversion_dialog.status == SendDialogStatus::Pending && self.conversion_dialog.txid == txid {
            match &status {
                TxUiStatus::Confirmed { height, confirmations } => {
                    self.conversion_dialog.status = SendDialogStatus::Confirmed;
                    self.conversion_dialog.last_checked_height = *height;
                    self.conversion_dialog.message = format!("Conversion request included in block #{} with {} confirmation(s). The Enjin Matrixchain token claim flow is handled by the bridge service after finality.", height, confirmations);
                    self.last_success = Some(format!("JIN conversion request confirmed in block #{}.", height));
                    self.start_background_snapshot_refresh();
                }
                TxUiStatus::PendingMempool => {
                    self.conversion_dialog.message = format!("Pending in local mempool. acknowledged_by_peers={}. Durable delivery retry remains active until confirmation.", self.conversion_dialog.relayed_to_peers);
                }
                TxUiStatus::NotFound => {
                    self.conversion_dialog.message = "Conversion request is not visible in the local active chain or mempool yet. QUB Core will keep checking in the background.".to_string();
                }
            }
        }


        if self.qub_jin_dialog.status == SendDialogStatus::Pending && self.qub_jin_dialog.txid == txid {
            match &status {
                TxUiStatus::Confirmed { height, confirmations } => {
                    self.qub_jin_dialog.status = SendDialogStatus::Confirmed;
                    self.qub_jin_dialog.last_checked_height = *height;
                    self.qub_jin_dialog.message = format!("{} confirmed in block #{} with {} confirmation(s). Balances and QUB/JIN infusion metrics update after sync.", self.qub_jin_dialog.mode.pending_label(), height, confirmations);
                    self.last_success = Some(format!("{} confirmed in block #{}.", self.qub_jin_dialog.mode.pending_label(), height));
                    self.start_background_snapshot_refresh();
                }
                TxUiStatus::PendingMempool => {
                    self.qub_jin_dialog.message = format!("{} pending in local mempool. acknowledged_by_peers={}. Durable HF127 delivery retry remains active until confirmation.", self.qub_jin_dialog.mode.pending_label(), self.qub_jin_dialog.relayed_to_peers);
                }
                TxUiStatus::NotFound => {
                    self.qub_jin_dialog.message = format!("{} is not visible locally yet. QUB Core will keep checking and recovering it from wallet-pending-txs.json if it is still valid.", self.qub_jin_dialog.mode.pending_label());
                }
            }
        }


        if self.buy_jin_dialog.status == SendDialogStatus::Pending && self.buy_jin_dialog.txid == txid {
            match &status {
                TxUiStatus::Confirmed { height, confirmations } => {
                    self.buy_jin_dialog.status = SendDialogStatus::Confirmed;
                    self.buy_jin_dialog.message = format!("JIN purchase confirmed in block #{} with {} confirmation(s). Balance updates after sync.", height, confirmations);
                    self.last_success = Some(format!("JIN purchase confirmed in block #{}.", height));
                    self.buy_jin_dialog.loading = false;
                    self.buy_jin_dialog.sale = None;
                    self.buy_jin_dialog.last_refresh_key = None;
                    self.start_background_snapshot_refresh();
                }
                TxUiStatus::PendingMempool => {
                    self.buy_jin_dialog.message = format!("JIN purchase pending in local mempool. Acknowledged by {} peer(s). Durable delivery retry remains active until confirmation.", self.buy_jin_dialog.relayed_to_peers);
                }
                TxUiStatus::NotFound => {
                    self.buy_jin_dialog.message = "JIN purchase is not visible locally yet. QUB Core will keep checking in the background.".to_string();
                }
            }
        }

        if self.qns_dialog.status == QnsDialogStatus::Pending && self.qns_dialog.txid == txid {
            match &status {
                TxUiStatus::Confirmed { height, confirmations } => {
                    self.qns_dialog.status = QnsDialogStatus::Confirmed;
                    self.qns_dialog.message = format!("Confirmed in block #{} with {} confirmation(s). The name resolves after sync.", height, confirmations);
                    self.start_background_snapshot_refresh();
                }
                TxUiStatus::PendingMempool => {
                    self.qns_dialog.message = format!("Pending in local mempool. acknowledged_by_peers={}. Durable delivery retry remains active until confirmation.", self.qns_dialog.relayed_to_peers);
                }
                TxUiStatus::NotFound => {
                    self.qns_dialog.message = "Registration tx is not visible in the local active chain or mempool yet. QUB Core will keep checking in the background.".to_string();
                }
            }
        }

        if self.pool_dialog.status == SendDialogStatus::Pending && self.pool_dialog.txid == txid {
            match &status {
                TxUiStatus::Confirmed { height, confirmations } => {
                    self.pool_dialog.status = SendDialogStatus::Confirmed;
                    self.pool_dialog.last_checked_height = *height;
                    self.pool_dialog.message = format!("Pool {} confirmed in block #{} with {} confirmation(s).", self.pool_dialog.action, height, confirmations);
                    self.last_success = Some(self.pool_dialog.message.clone());
                    self.start_background_snapshot_refresh();
                }
                TxUiStatus::PendingMempool => {
                    self.pool_dialog.message = format!("Pool {} pending in local mempool. Acknowledged by {} peer(s). Durable delivery retry remains active until confirmation.", self.pool_dialog.action, self.pool_dialog.relayed_to_peers);
                }
                TxUiStatus::NotFound => {
                    self.pool_dialog.message = "Pool transaction/share is not visible in the active chain or local mempool yet. QUB Core will keep checking.".to_string();
                }
            }
        }

        if !self.library_dialog.pending_txid.is_empty() && self.library_dialog.pending_txid == txid {
            match &status {
                TxUiStatus::Confirmed { height, confirmations } => {
                    self.library_dialog.message = format!("Library transaction confirmed in block #{} with {} confirmation(s).", height, confirmations);
                    self.library_dialog.pending_txid.clear();
                    self.library_state_cache = None;
                    self.library_state_last_loaded = None;
                    self.last_success = Some(format!("Library action confirmed in block #{}.", height));
                    self.start_background_snapshot_refresh();
                }
                TxUiStatus::PendingMempool => {
                    self.library_dialog.message = format!("Library pending tx {} is in local mempool. Waiting for a miner to include it in a block.", shorten_hash(txid));
                }
                TxUiStatus::NotFound => {
                    self.library_dialog.message = format!("Library tx {} is not visible locally yet. QUB Core will keep checking in the background.", shorten_hash(txid));
                }
            }
        }
    }


    fn start_wallet_sync(&mut self, force: bool) {
        if !force {
            if self.wallet_sync_in_flight || !self.prefs.auto_sync_wallet_balances { return; }
            let interval = self.prefs.auto_sync_wallet_interval_secs.clamp(5, 600);
            if self.last_wallet_sync.elapsed() < Duration::from_secs(interval) { return; }
        }
        // A manual click queues its bounded network request even if the local
        // reader is already running. It never drops that reader's receiver or
        // starts a duplicate scan after an arbitrary 12/45-second UI timeout.
        spawn_hf85_catchup_pulse(self.prefs.config_path.clone(), force);
        if !self.wallet_sync_in_flight { self.last_wallet_sync = ElapsedTimer::now(); }
        self.wallet_sync_in_flight = true;
        if force {
            self.status_line = if self.snapshot.network == "regtest" {
                "Regtest Sync requested from configured peers; local wallet refresh shares the existing reader.".to_string()
            } else {
                "Sync/Repair requested. The local wallet reader stays attached; mining keeps its selected mode and validates its parent before hashing.".to_string()
            };
        }
        self.start_background_snapshot_refresh();
    }

    fn poll_wallet_sync(&mut self) {
        // Completion is delivered only by poll_snapshot_refresh. If admission
        // was temporarily busy, retry the same request without another reader.
        if self.wallet_sync_in_flight && !self.snapshot_in_flight {
            self.start_background_snapshot_refresh();
        }
    }

    fn handle_snapshot_tip_change(&mut self, snapshot: &ChainSnapshot) {
        if self.last_observed_tip_hash.is_empty() || snapshot.best_hash == self.last_observed_tip_hash {
            return;
        }

        let mut local_tip_is_ours = false;
        let mut play_local_confirm_sound = false;
        let mut clear_last_block_card = false;
        if let Some(card) = &mut self.last_block_card {
            if card.at.elapsed() < Duration::from_secs(LOCAL_BLOCK_ROLLBACK_WATCH_SECS) {
                if let Some(active_at_height) = snapshot.recent_blocks.iter().find(|block| block.height == card.height) {
                    if active_at_height.hash != card.hash {
                        self.last_error = Some(format!(
                            "Local candidate #{} was replaced by the active higher-work chain. This is a normal orphan/stale-block race; no reward was credited.",
                            card.height
                        ));
                        self.status_line = "Local candidate became stale; following the network-selected chain.".to_string();
                        clear_last_block_card = true;
                    } else {
                        local_tip_is_ours = true;
                        let confirmations = snapshot.height.saturating_sub(card.height).saturating_add(1).max(1);
                        card.confirmations = confirmations;
                        // Mark confirmed only after at least one later block builds on top of our candidate.
                        // This avoids playing the mined sound at local acceptance time and reduces stale-race false positives.
                        let known_network_ahead = snapshot.known_network_height > snapshot.height.saturating_add(1);
                        if confirmations >= 2 && !card.confirmed && !known_network_ahead {
                            card.confirmed = true;
                            play_local_confirm_sound = true;
                            self.last_success = Some(format!(
                                "Your mined block #{} is confirmed on the active chain with {} confirmation(s). Reward remains immature until coinbase maturity.",
                                card.height, confirmations
                            ));
                            self.status_line = format!("Your mined block #{} is confirmed on the active chain.", card.height);
                        } else if confirmations >= 2 && known_network_ahead {
                            self.status_line = format!(
                                "QUB Core finality guard: local mined block #{} has local confirmations, but known network tip is ahead (#{} vs local #{}). Keeping it Pending Decision until catch-up confirms it on the active chain.",
                                card.height, snapshot.known_network_height, snapshot.height
                            );
                        }
                    }
                }
            }
        }
        if clear_last_block_card {
            self.last_block_card = None;
        }
        if play_local_confirm_sound && self.prefs.sound_enabled {
            play_block_sound();
        }

        let Some(tip) = snapshot.recent_blocks.first() else { return; };
        let local_tip = local_tip_is_ours
            || is_local_block(tip, &self.prefs.payout_address)
            || self.last_local_mined_at.map(|t| t.elapsed() < Duration::from_secs(8)).unwrap_or(false);
        if !local_tip && self.prefs.network_sound_enabled {
            play_network_mined_sound();
        }
    }

    fn set_mining_phase(&mut self, phase: MiningPhase) {
        if self.mining_phase == phase { return; }
        self.mining_phase = phase;
        self.mining_phase_started_at = Some(Instant::now());
        if phase == MiningPhase::Mining {
            self.mining_on_next_sound_at = Some(Instant::now());
        } else {
            self.mining_on_next_sound_at = None;
        }
    }

    fn poll_mining_loop_sound(&mut self) {
        if self.mining_phase != MiningPhase::Mining || !self.prefs.mining_loop_sound_enabled {
            return;
        }
        let now = Instant::now();
        let Some(next) = self.mining_on_next_sound_at else {
            self.mining_on_next_sound_at = Some(now);
            return;
        };
        if now >= next {
            play_mining_loop_tick_sound();
            self.mining_on_next_sound_at = Some(now + Duration::from_secs(MINING_ON_SOUND_LOOP_SECS));
        }
    }

    fn update_runtime_identity(&mut self) {
        if let Ok(settings) = load_gui_settings(&self.prefs.config_path) {
            let _ = p2p::set_runtime_miner_address(&settings, self.prefs.payout_address.trim());
        }
    }

    fn complete_setup_wizard(&mut self) {
        match write_wizard_config(
            &self.prefs.setup_profile,
            &self.prefs.setup_bootnodes,
            &self.prefs.setup_advertise_addr,
            self.prefs.setup_listen_for_peers,
            self.prefs.setup_seed_node_mode,
        ) {
            Ok(path) => {
                self.prefs.config_path = path;
                self.prefs.setup_complete = true;
                self.prefs_dirty = true;
                self.status_line = format!("Setup complete: {}", self.prefs.setup_profile.label());
                self.last_success = Some("QUB Core is configured. Create/paste a payout address and start mining when ready.".to_string());
                self.start_background_snapshot_refresh();
                self.update_runtime_identity();
                // HF106: delay embedded P2P/catch-up until the first local snapshot
                // has rendered. Fresh installs must never show #0/no wallet because
                // a network worker grabbed storage before the UI reader.

            }
            Err(err) => self.last_error = Some(format!("Setup failed: {err:#}")),
        }
    }

    fn save_prefs_if_needed(&mut self) {
        if self.prefs_dirty {
            if let Err(err) = save_gui_prefs(&self.prefs) {
                self.last_error = Some(format!("Could not save GUI settings: {err:#}"));
            }
            self.prefs_dirty = false;
        }
    }

    fn ensure_p2p_node_started(&mut self) {
        // Compile-time fixture isolation; absent from production builds.
        if cfg!(feature = "hf189-review") { return; }
        if self.p2p_node_started { return; }
        match load_gui_settings(&self.prefs.config_path) {
            Ok(settings) if settings.p2p.enabled => {
                let (tx, rx) = mpsc::channel();
                thread::spawn(move || {
                    if let Err(err) = p2p::run_node(settings) {
                        let _ = tx.send(format!("Embedded P2P listener stopped: {err:#}"));
                    }
                });
                self.p2p_node_rx = Some(rx);
                self.p2p_node_started = true;
                self.status_line = "Embedded P2P node starting...".to_string();
            }
            Ok(_) => {}
            Err(err) => { self.last_error = Some(format!("Could not start embedded P2P node: {err:#}")); }
        }
    }

    fn poll_p2p_node(&mut self) {
        let polled = self.p2p_node_rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(msg)) => {
                self.last_error = Some(msg);
                self.p2p_node_rx = None;
                self.p2p_node_started = false;
                self.status_line = "QUB Core P2P listener/outbound worker stopped; QUB Core will retry after the next local snapshot.".to_string();
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {
                if self.wallet_sync_in_flight {
                    let elapsed = self.last_wallet_sync.elapsed().as_secs();
                    self.status_line = format!("Syncing wallet balances and chain state... {elapsed}s elapsed");
                }
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => { self.p2p_node_rx = None; }
        }
    }

    fn start_update_check(&mut self, force: bool) {
        // Compile-time fixture isolation; absent from production builds.
        if cfg!(feature = "hf189-review") { return; }
        if self.update_dialog.status == UpdateStatus::Installing || self.update_close_ready { return; }
        if self.update_check_in_flight {
            if force {
                self.update_dialog.open = true;
                let elapsed = self
                    .update_check_started_at
                    .map(|started| started.elapsed().as_secs())
                    .unwrap_or(0);
                self.update_dialog.message =
                    format!("An update check is already running ({elapsed}s elapsed).");
            }
            return;
        }
        self.normalize_update_prefs_for_network();
        if !force {
            if !self.prefs.setup_complete || !self.prefs.auto_check_updates || !self.prefs.auto_download_updates {
                return;
            }
        }
        let url = self.prefs.update_url.trim().to_string();
        if url.is_empty() { return; }
        self.update_check_in_flight = true;
        self.update_check_forced = force;
        self.update_check_started_at = Some(Instant::now());
        self.update_dialog.status = UpdateStatus::Checking;
        self.update_dialog.message = format!("Checking {} for QUB Core updates...", url);
        let last_sig = self.update_dialog.remote_signature.clone();
        let current_version = APP_VERSION.to_string();
        // Update trust follows the immutable build channel, just like the
        // normalized URL. The first automatic check can start before the chain
        // snapshot has loaded, when `snapshot.network` is still "not loaded".
        let allow_unsigned_update = build_channel() == "testnet"
            || (build_channel() == "mainnet"
                && ALLOW_UNSIGNED_MAINNET_UPDATES_LEGACY_POLICY);
        let (tx, rx) = mpsc::channel();
        if let Err(err) = thread::Builder::new()
            .name("qub-update-check".to_string())
            .spawn(move || {
                let event = windows_check_and_stage_update(
                    &url,
                    &current_version,
                    &last_sig,
                    allow_unsigned_update,
                )
                .unwrap_or_else(|err| UpdateEvent::Failed(format!("{err:#}")));
                let _ = tx.send(event);
            })
        {
            self.update_check_in_flight = false;
            self.update_check_forced = false;
            self.update_check_started_at = None;
            self.update_dialog.status = UpdateStatus::Failed;
            self.update_dialog.message = format!("Could not start update worker: {err}");
            self.update_dialog.open = force;
            self.last_error = Some(self.update_dialog.message.clone());
            self.last_update_check = ElapsedTimer::now();
            return;
        }
        self.update_rx = Some(rx);
        self.last_update_check = ElapsedTimer::now();
    }

    fn poll_updates(&mut self) {
        let polled = self.update_rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(UpdateEvent::UpToDate { signature, message })) => {
                self.update_check_in_flight = false;
                self.update_check_forced = false;
                self.update_check_started_at = None;
                self.update_dialog.remote_signature = signature;
                if self.update_dialog.status != UpdateStatus::Ready {
                    self.update_dialog.status = UpdateStatus::UpToDate;
                    self.update_dialog.message = message;
                }
                self.update_rx = None;
            }
            Some(Ok(UpdateEvent::Ready {
                version,
                installer_path,
                installer_sha256,
                installer_bytes,
                installer_allow_unsigned,
                signature,
                message,
            })) => {
                self.update_check_in_flight = false;
                self.update_check_forced = false;
                self.update_check_started_at = None;
                self.update_dialog.status = UpdateStatus::Ready;
                self.update_dialog.latest_version = version.clone();
                self.update_dialog.installer_path = installer_path;
                self.update_dialog.installer_sha256 = installer_sha256;
                self.update_dialog.installer_bytes = installer_bytes;
                self.update_dialog.installer_allow_unsigned = installer_allow_unsigned;
                self.update_dialog.remote_signature = signature;
                self.update_dialog.message = message;
                self.update_dialog.open = true;
                if self.prefs.stop_miner_on_update_available && self.miner.is_some() {
                    self.stop_mining();
                    self.last_error = Some(format!("QUB Core {} is ready. Mining was stopped until you install the update.", version));
                }
                self.status_line = format!("Update {} ready. Install and restart from the Updates window.", version);
                if self.prefs.auto_install_updates && !self.update_auto_install_blocked {
                    self.update_dialog.auto_install_at = Some(Instant::now() + Duration::from_secs(UPDATE_INSTALL_COUNTDOWN_SECS));
                    self.update_dialog.message = format!("{} Installing automatically in {} seconds unless you click Later.", self.update_dialog.message, UPDATE_INSTALL_COUNTDOWN_SECS);
                }
                self.update_rx = None;
            }
            Some(Ok(UpdateEvent::Failed(err))) => {
                let was_forced = self.update_check_forced;
                self.update_check_in_flight = false;
                self.update_check_forced = false;
                self.update_check_started_at = None;
                self.update_dialog.status = UpdateStatus::Failed;
                self.update_dialog.message = err.clone();
                self.last_error = Some(format!("Update check failed: {err}"));
                if was_forced { self.update_dialog.open = true; }
                self.update_rx = None;
            }

            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.update_check_in_flight = false;
                self.update_check_forced = false;
                self.update_check_started_at = None;
                self.update_dialog.status = UpdateStatus::Failed;
                self.update_dialog.message = "Update worker stopped before returning a result. Click Check now to retry.".to_string();
                self.last_error = Some(self.update_dialog.message.clone());
                self.update_rx = None;
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {
                if self.wallet_sync_in_flight {
                    let elapsed = self.last_wallet_sync.elapsed().as_secs();
                    self.status_line = format!("Syncing wallet balances and chain state... {elapsed}s elapsed");
                }
            }
        }

        if self.update_check_in_flight
            && self
                .update_check_started_at
                .map(|started| started.elapsed() >= Duration::from_secs(UPDATE_CHECK_WATCHDOG_SECS))
                .unwrap_or(false)
        {
            self.update_check_in_flight = false;
            self.update_check_forced = false;
            self.update_check_started_at = None;
            self.update_rx = None;
            self.update_dialog.status = UpdateStatus::Failed;
            self.update_dialog.message = "Update check timed out after 20 minutes. The staged file was not installed; click Check now to retry.".to_string();
            self.update_dialog.open = true;
            self.last_error = Some(self.update_dialog.message.clone());
        }

        if self.prefs.setup_complete
            && !self.update_check_in_flight
            && !matches!(self.update_dialog.status, UpdateStatus::Ready | UpdateStatus::Installing)
            && self.last_update_check.elapsed() >= Duration::from_secs(UPDATE_CHECK_INTERVAL_SECS)
        {
            self.start_update_check(false);
        }

        if self.update_dialog.status == UpdateStatus::Ready {
            if let Some(at) = self.update_dialog.auto_install_at {
                if Instant::now() >= at {
                    if let Err(err) = self.install_downloaded_update() {
                        let message = format!("Could not launch the verified update installer: {err:#}");
                        self.update_dialog.status = UpdateStatus::Failed;
                        self.update_dialog.auto_install_at = None;
                        self.update_dialog.message = message.clone();
                        self.update_dialog.open = true;
                        self.last_error = Some(message);
                    }
                }
            }
        }
    }

    fn install_downloaded_update(&mut self) -> Result<()> {
        #[cfg(not(target_os = "windows"))]
        { anyhow::bail!("Windows self-update is only available on Windows builds") }
        #[cfg(target_os = "windows")]
        {
            if self.update_handoff_rx.is_some() || self.update_close_ready { return Ok(()); }
            let request = hf134_updater::Request {
                installer: PathBuf::from(self.update_dialog.installer_path.trim()),
                sha256: self.update_dialog.installer_sha256.trim().to_ascii_lowercase(),
                bytes: self.update_dialog.installer_bytes,
                version: self.update_dialog.latest_version.clone(),
                allow_unsigned: self.update_dialog.installer_allow_unsigned,
                config: resolve_app_read_path(&self.prefs.config_path),
            };
            let (tx, rx) = mpsc::channel();
            thread::Builder::new().name("qub-update-handoff".into()).spawn(move || {
                let result = hf134_updater::prepare(request).map_err(|e| format!("{e:#}"));
                let _ = tx.send(result);
            }).context("start update handoff worker")?;
            self.update_handoff_rx = Some(rx);
            self.update_dialog.auto_install_at = None;
            self.update_dialog.status = UpdateStatus::Installing;
            self.update_dialog.message = "Verifying update and preparing restart...".into();
            self.stop_mining();
            self.save_prefs_if_needed();
            Ok(())
        }
    }

    fn poll_hf134_update_handoff(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "windows")]
        if let Some(rx) = &self.update_handoff_rx {
            let received = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("Update handoff worker stopped".into())),
            };
            if let Some(result) = received {
                self.update_handoff_rx = None;
                match result.and_then(|mut handoff| handoff.arm().map_err(|e| format!("{e:#}"))) {
                    Ok(()) => self.update_close_ready = true,
                    Err(error) => {
                        self.update_auto_install_blocked = true;
                        self.update_dialog.status = UpdateStatus::Failed;
                        self.update_dialog.message = format!("Update could not start: {error}");
                        self.last_error = Some(self.update_dialog.message.clone());
                    }
                }
            }
        }
        if self.update_close_ready {
            // Return through the native event loop instead of exiting from its
            // callback. The helper waits on our exact OS process handle.
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn create_wallet_address(&mut self) {
        if self.wallet_create_in_flight { return; }
        let config_path = self.prefs.config_path.clone();
        let accepted = self.prefs.confirm_plaintext_wallet_risk;
        let (tx, rx) = mpsc::channel();
        self.wallet_create_rx = Some(rx);
        self.wallet_create_in_flight = true;
        self.status_line = "Creating local wallet address in background...".to_string();
        thread::spawn(move || {
            let result = create_local_wallet_address(&config_path, accepted)
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(result);
        });
    }

    fn poll_wallet_create(&mut self) {
        let polled = self.wallet_create_rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(Ok(address))) => {
                self.wallet_create_in_flight = false;
                self.wallet_create_rx = None;
                self.prefs.payout_address = address.clone();
                self.prefs_dirty = true;
                self.update_runtime_identity();
                self.last_success = Some(format!("Created local mining address: {address}"));
                self.status_line = "Local v1 mining address created.".to_string();
                self.start_background_snapshot_refresh();
            }
            Some(Ok(Err(err))) => {
                self.wallet_create_in_flight = false;
                self.wallet_create_rx = None;
                self.last_error = Some(format!("Could not create address: {err}"));
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.wallet_create_in_flight = false;
                self.wallet_create_rx = None;
                self.last_error = Some("Address worker disconnected.".to_string());
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }
    }

    fn start_send_qns_resolve(&mut self, recipient: String) {
        if self.send_qns_resolve_in_flight { return; }
        let config_path = self.prefs.config_path.clone();
        let (tx, rx) = mpsc::channel();
        self.send_qns_resolve_rx = Some(rx);
        self.send_qns_resolve_in_flight = true;
        self.send_dialog.message = format!("Resolving {recipient} in background...");
        thread::spawn(move || {
            let result = resolve_recipient_for_gui(&config_path, &recipient)
                .map(|address| (recipient, address));
            let _ = tx.send(result);
        });
    }

    fn poll_send_qns_resolve(&mut self) {
        let polled = self.send_qns_resolve_rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(Ok((recipient, address)))) => {
                self.send_qns_resolve_in_flight = false;
                self.send_qns_resolve_rx = None;
                if self.send_dialog.recipient.trim().eq_ignore_ascii_case(recipient.trim()) {
                    self.send_dialog.resolved_address = address;
                    self.send_dialog.message.clear();
                } else {
                    self.send_dialog.message = format!("Resolved {recipient}, but the recipient field changed. Click Resolve QNS again if needed.");
                }
            }
            Some(Ok(Err(err))) => {
                self.send_qns_resolve_in_flight = false;
                self.send_qns_resolve_rx = None;
                self.send_dialog.message = format!("QNS resolve failed: {err}");
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.send_qns_resolve_in_flight = false;
                self.send_qns_resolve_rx = None;
                self.send_dialog.message = "QNS resolve worker disconnected.".to_string();
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }
    }

    fn start_multi_qns_resolve(&mut self, row_idx: usize, recipient: String) {
        if self.multi_qns_resolve_rx.is_some() { return; }
        if row_idx >= self.send_dialog.multi_rows.len() { return; }
        let config_path = self.prefs.config_path.clone();
        let (tx, rx) = mpsc::channel();
        self.multi_qns_resolve_rx = Some(rx);
        if let Some(row) = self.send_dialog.multi_rows.get_mut(row_idx) {
            row.resolving = true;
            row.resolve_message = format!("Resolving {}...", recipient.trim());
            row.resolved_address.clear();
        }
        thread::spawn(move || {
            let result = resolve_recipient_for_gui(&config_path, &recipient);
            let _ = tx.send((row_idx, recipient, result));
        });
    }

    fn poll_multi_qns_resolve(&mut self) {
        let polled = self.multi_qns_resolve_rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok((idx, original, Ok(address)))) => {
                self.multi_qns_resolve_rx = None;
                if let Some(row) = self.send_dialog.multi_rows.get_mut(idx) {
                    row.resolving = false;
                    if row.recipient.trim().eq_ignore_ascii_case(original.trim()) {
                        row.resolved_address = address.clone();
                        row.recipient = address;
                        row.resolve_message = "Resolved".to_string();
                    } else {
                        row.resolve_message = format!("Resolved {}, but row changed.", original.trim());
                    }
                }
            }
            Some(Ok((idx, _original, Err(err)))) => {
                self.multi_qns_resolve_rx = None;
                if let Some(row) = self.send_dialog.multi_rows.get_mut(idx) {
                    row.resolving = false;
                    row.resolve_message = format!("Resolve failed: {err}");
                }
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.multi_qns_resolve_rx = None;
                for row in &mut self.send_dialog.multi_rows {
                    if row.resolving {
                        row.resolving = false;
                        row.resolve_message = "Resolve worker disconnected.".to_string();
                    }
                }
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }
    }

    fn open_import_key_dialog(&mut self) {
        self.import_key_dialog.open = true;
        self.import_key_dialog.message.clear();
        self.import_key_dialog.success = false;
        if self.import_key_dialog.label.trim().is_empty() { self.import_key_dialog.label = "imported-gui-key".to_string(); }
    }

    fn import_private_key_from_dialog(&mut self) {

        match import_private_key_hex(&self.prefs.config_path, &self.import_key_dialog.secret_key_hex, &self.import_key_dialog.label) {
            Ok(address) => {
                self.import_key_dialog.secret_key_hex.zeroize();
                self.import_key_dialog.success = true;
                self.import_key_dialog.message = format!("Imported private key for address {address}");
                self.prefs.payout_address = address.clone();
                self.prefs_dirty = true;
                self.update_runtime_identity();
                self.start_background_snapshot_refresh();
            }
            Err(err) => {
                self.import_key_dialog.success = false;
                self.import_key_dialog.message = format!("Import failed: {err:#}");
            }
        }
    }

    fn delete_local_private_keys(&mut self) {
        if self.miner.is_some() {
            self.last_error = Some("Stop mining before deleting local private keys.".to_string());
            return;
        }
        if !self.delete_private_key_confirm {
            self.last_error = Some("Confirm the private-key deletion warning first.".to_string());
            return;
        }
        match delete_local_wallet_private_keys(&self.prefs.config_path) {
            Ok(deleted) => {
                self.delete_private_key_confirm = false;
                self.last_success = Some(format!("Deleted {deleted} local private key(s) from wallet.json. Payout address text was left unchanged."));
                self.status_line = "Local private keys deleted.".to_string();
                self.start_background_snapshot_refresh();
            }
            Err(err) => self.last_error = Some(format!("Could not delete local private keys: {err:#}")),
        }
    }

    fn start_mining(&mut self) {
        self.start_solo_mining_with_payout(self.prefs.payout_address.trim().to_string());
    }

    fn start_solo_mining_with_payout(&mut self, payout: String) {
        if self.update_dialog.status == UpdateStatus::Ready || self.update_dialog.status == UpdateStatus::Installing {
            self.last_error = Some("A newer QUB Core version is pending. Install the update before mining again.".to_string());
            self.status_line = "Update required before mining resumes.".to_string();
            return;
        }
        if self.miner.is_some() {
            return;
        }
        self.pool_mining_pool_id.clear();
        self.desired_pool_mining_pool_id.clear();
        self.manual_stop_requested = false;
        self.auto_restart_mining_at = None;
        self.mining_restart_plan = None;
        let config_path = self.prefs.config_path.clone();
        if payout.is_empty() {
            self.mining_intent = None;
            self.last_error = Some("Set a payout address first.".to_string());
            return;
        }
        let requested_mode = MinerRunMode::Solo { payout_address: payout.clone() };
        self.mining_intent = Some(requested_mode.clone());
        self.mining_plan_rejected_generation = None;
        self.update_runtime_identity();
        self.set_mining_phase(MiningPhase::Preparing);
        if let Err(message) = self.ensure_network_ready_to_mine() {
            self.last_error = Some(message);
            self.status_line = "Mining blocked until P2P is connected.".to_string();
            self.set_mining_phase(MiningPhase::Off);
            self.mining_intent = None;
            return;
        }
        if hf127_unrestricted_mining_requested(&self.prefs)
            && !self.prefs.confirm_unrestricted_mining_risk
        {
            self.last_error = Some(
                "High-power mining requires the red hardware-risk confirmation in Mining controls."
                    .to_string(),
            );
            self.status_line = "Mining blocked until high-power risk is confirmed.".to_string();
            self.set_mining_phase(MiningPhase::Off);
            self.mining_intent = None;
            return;
        }
        let cpu_percent = self.prefs.cpu_percent.clamp(1, 100);
        let gpu_percent = self.prefs.gpu_percent.clamp(0, 100);
        let cpu_worker_override = self.prefs.cpu_worker_override;
        let gpu_work_items_override = self.prefs.gpu_work_items_override;
        let gpu_device_selector = self.normalized_gpu_device_selector();
        if gpu_percent > 0 {
            self.status_line = format!("OpenCL GPU mining enabled at {}% on {}. CPU mining remains active and every GPU-found block is CPU-verified before submit.", gpu_percent, self.gpu_selector_status_label());
        }
        self.hash_rate_hps = 0.0;
        self.gpu_hash_rate_hps = 0.0;
        self.total_hashes = 0;
        self.gpu_total_hashes = 0;
        self.gpu_workers = 0;
        self.gpu_device.clear();
        self.gpu_device_rates.clear();
        // HF124/v1.8.1: retire the legacy GUI-only target-spacing/winner
        // brake. It was never consensus and could leave updated GUI miners
        // sleeping while valid work was available.
        if self.prefs.pace_to_target_spacing {
            self.prefs.pace_to_target_spacing = false;
            self.prefs_dirty = true;
        }
        let pace_to_target_spacing = false;
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let generation = self.next_miner_generation;
        self.next_miner_generation = self.next_miner_generation.saturating_add(1);
        let join = match thread::Builder::new()
            .name("qub-solo-controller".to_string())
            .spawn(move || {
                run_miner(
                    config_path,
                    payout,
                    cpu_percent,
                    gpu_percent,
                    cpu_worker_override,
                    gpu_work_items_override,
                    gpu_device_selector,
                    pace_to_target_spacing,
                    tx,
                    thread_stop,
                )
            })
        {
            Ok(join) => join,
            Err(err) => {
                self.set_mining_phase(MiningPhase::Off);
                self.mining_intent = None;
                self.last_error = Some(format!("Could not start the solo mining controller: {err}"));
                self.status_line = "Mining did not start; the operating system refused the controller thread.".to_string();
                return;
            }
        };
        self.miner = Some(MinerHandle {
            stop,
            rx,
            join: Some(join),
            generation,
            mode: requested_mode,
            cancellation_requested: false,
            exit_reason: None,
        });
        self.status_line = "Starting solo miner in background: validating the local parent, then preparing the first candidate...".to_string();
        self.last_success = None;
        self.last_error = None;
    }

    fn ensure_network_ready_to_mine(&mut self) -> std::result::Result<(), String> {
        let settings = load_gui_settings(&self.prefs.config_path)
            .map_err(|err| format!("Could not load config before mining: {err:#}"))?;
        if !settings.p2p.enabled { return Ok(()); }

        // HF51: never run slow P2P convergence on the UI thread. Start/Stop
        // buttons must stay responsive; the miner worker performs the strict
        // fork-safety guard and auto-retry in the background. This method only
        // performs cheap local checks and sets helpful status text.
        if self.prefs.allow_isolated_regtest_mining && settings.network.name.contains("regtest") {
            return Ok(());
        }

        let peers = p2p::known_peer_addrs(&settings).unwrap_or_default();
        if peers.is_empty() {
            self.status_line = "Preparing the locally validated mining parent. Peer discovery runs independently.".to_string();
        } else {
            self.status_line = format!("Preparing the locally validated mining parent; {} peer candidate(s) available for background synchronization.", peers.len());
        }
        Ok(())
    }

    fn stop_mining(&mut self) {
        self.manual_stop_requested = true;
        self.auto_restart_mining_at = None;
        self.mining_intent = None;
        self.mining_restart_plan = None;
        self.desired_pool_mining_pool_id.clear();
        if let Some(miner) = &mut self.miner {
            // Keep the controller handle until its Stopped acknowledgement.
            // The UI remains non-blocking, while a quick Start cannot overlap
            // a slow final OpenCL clFinish from the previous generation.
            miner.stop();
        }
        self.hash_rate_hps = 0.0;
        self.gpu_hash_rate_hps = 0.0;
        self.total_hashes = 0;
        self.gpu_total_hashes = 0;
        self.gpu_workers = 0;
        self.gpu_device.clear();
        self.gpu_device_rates.clear();
        self.miner_threads = 0;
        self.miner_duty = 0;
        self.miner_gpu_power = 0;
        self.target_height = self.snapshot.height.saturating_add(1);
        self.set_mining_phase(MiningPhase::Off);
        self.status_line = "Mining stop requested. Finishing the bounded CPU/GPU dispatch before another plan can start.".to_string();
    }

    fn apply_changed_mining_controls(&mut self) {
        // A manual Stop remains authoritative until the user presses Start.
        // Slider edits while the acknowledged old controller is retiring must
        // never turn Stop into an implicit reconfiguration restart.
        if self.manual_stop_requested {
            return;
        }
        let reconfigure_pending = self.mining_restart_plan.is_some();
        if self.miner.is_none() && !reconfigure_pending {
            return;
        }

        let (resume_mode, retiring_generation) = if let Some(miner) = self.miner.as_ref() {
            (miner.mode.clone(), miner.generation)
        } else if let Some(plan) = self.mining_restart_plan.as_ref() {
            (plan.mode.clone(), plan.retiring_generation)
        } else {
            return;
        };
        let wanted_pool = resume_mode.pool_id().unwrap_or("").to_string();
        if let Some(miner) = &mut self.miner {
            miner.stop();
        }
        self.hash_rate_hps = 0.0;
        self.gpu_hash_rate_hps = 0.0;
        self.total_hashes = 0;
        self.gpu_total_hashes = 0;
        self.gpu_workers = 0;
        self.gpu_device.clear();
        self.gpu_device_rates.clear();
        self.miner_threads = 0;
        self.miner_duty = 0;
        self.miner_gpu_power = 0;
        self.set_mining_phase(MiningPhase::Off);

        if hf127_unrestricted_mining_requested(&self.prefs)
            && !self.prefs.confirm_unrestricted_mining_risk
        {
            self.auto_restart_mining_at = None;
            self.desired_pool_mining_pool_id = wanted_pool;
            self.manual_stop_requested = true;
            self.mining_intent = None;
            self.mining_restart_plan = None;
            self.status_line = "Mining paused safely: confirm the high-power warning, then press Start to apply the new plan.".to_string();
            self.last_error = Some("The requested mining plan was not applied because high-power authorization is not checked. The previous workers were stopped.".to_string());
            return;
        }

        self.desired_pool_mining_pool_id = wanted_pool;
        self.manual_stop_requested = false;
        self.mining_intent = Some(resume_mode.clone());
        // The old MinerHandle remains owned until its explicit Stopped event.
        // auto-restart additionally requires self.miner == None, so no wall
        // clock guess can overlap two OpenCL plan generations.
        let restart_at = Instant::now() + Duration::from_secs(2);
        self.mining_restart_plan = Some(MiningRestartPlan {
            at: restart_at,
            mode: resume_mode,
            cause: MiningRestartCause::Reconfigure,
            retiring_generation,
        });
        self.auto_restart_mining_at = Some(restart_at);
        self.status_line = format!(
            "Applying mining plan: CPU {}%, GPU {}%. Previous workers are stopping; the acknowledged plan restarts automatically.",
            self.prefs.cpu_percent,
            self.prefs.gpu_percent
        );
    }

    fn poll_miner_events(&mut self) {
        let mut exit_reason = None;
        let mut should_refresh_snapshot = false;
        let mut phase_change: Option<MiningPhase> = None;
        let mut plan_rejected = false;
        let miner_stopping = self
            .miner
            .as_ref()
            .map(|miner| miner.cancellation_requested)
            .unwrap_or(false);

        // HF78/v1.6.0 fixed: drain miner events while borrowing only the
        // receiver, then process the events after that borrow has ended. This
        // keeps GPU aggregate/status updates free to borrow `self` normally.
        let mut pending_events = Vec::new();
        let mut controller_finished = false;
        if let Some(miner) = &mut self.miner {
            while let Ok(event) = miner.rx.try_recv() {
                pending_events.push(event);
            }
            controller_finished = miner.join.as_ref().map(|join| join.is_finished()).unwrap_or(true);
            if controller_finished {
                if let Some(join) = miner.join.take() { let _ = join.join(); }
                // Completion can race the first drain. After join, no sender in
                // this controller generation can enqueue a late rejection.
                while let Ok(event) = miner.rx.try_recv() { pending_events.push(event); }
            }
        }
        for event in pending_events {
            if miner_stopping
                && !matches!(
                    &event,
                    MinerEvent::PayoutResolved { .. }
                        | MinerEvent::PlanRejected(_)
                        | MinerEvent::Stopped { .. }
                        | MinerEvent::BlockFound { .. }
                        | MinerEvent::BlockStale { .. }
                )
            {
                continue;
            }
            match event {
                    MinerEvent::PayoutResolved { requested, address } => {
                        if let Some(miner) = self.miner.as_mut() {
                            let old_mode = miner.mode.clone();
                            if let Some(resolved_mode) = hf131_mode_with_resolved_payout(
                                &old_mode, &requested, &address,
                            ) {
                                if self.mining_intent.as_ref() == Some(&old_mode) {
                                    self.mining_intent = Some(resolved_mode.clone());
                                }
                                if let Some(plan) = self.mining_restart_plan.as_mut() {
                                    if plan.retiring_generation == miner.generation && plan.mode == old_mode {
                                        plan.mode = resolved_mode.clone();
                                    }
                                }
                                miner.mode = resolved_mode;
                            }
                        }
                        if !miner_stopping {
                            self.status_line = format!("Mining payout fixed for this run: {address}");
                        }
                    }
                    MinerEvent::Started { threads, duty, target_height } => {
                        self.miner_threads = threads;
                        self.miner_duty = duty;
                        self.target_height = target_height;
                        self.status_line = format!("Preparing block #{target_height} with {threads} CPU worker(s), duty {duty}%.");
                    }
                    MinerEvent::Hashrate { hps, total_hashes, threads, duty, target_height } => {
                        self.hash_rate_hps = hps;
                        self.total_hashes = total_hashes;
                        self.miner_threads = threads;
                        self.miner_duty = duty;
                        self.target_height = target_height;
                        if self.mining_phase == MiningPhase::Preparing { phase_change = Some(MiningPhase::Mining); }
                        let combined = hps + self.gpu_hash_rate_hps;
                        self.status_line = if self.gpu_workers > 0 {
                            format!("Mining block #{} at {} total (CPU {} + GPU {}) with {} CPU worker(s) + {} GPU lane(s).", target_height, format_hps(combined), format_hps(hps), format_hps(self.gpu_hash_rate_hps), threads, self.gpu_workers)
                        } else {
                            format!("Mining block #{} at {} with {} CPU worker(s).", target_height, format_hps(hps), threads)
                        };
                    }
                    MinerEvent::GpuStarted { device, workers, power, target_height } => {
                        if !device.is_empty() {
                            self.gpu_device_rates
                                .entry(device.clone())
                                .and_modify(|entry| {
                                    entry.0 = 0.0;
                                    entry.2 = workers;
                                })
                                .or_insert((0.0, 0, workers));
                            self.recompute_gpu_aggregate();
                        } else {
                            self.gpu_device = self.gpu_selector_status_label();
                            self.gpu_workers = workers;
                        }
                        self.miner_gpu_power = power;
                        self.target_height = target_height;
                        let active_lanes = if self.gpu_workers > 0 { self.gpu_workers } else { workers };
                        self.status_line = format!("OpenCL GPU active on {} at {}% power ({} total work item batch, high-performance full-SHA adaptive GPU auto-tune mode). CPU verification is enforced.", self.gpu_device, power, active_lanes);
                    }
                    MinerEvent::GpuHashrate { hps, total_hashes, workers, device, target_height } => {
                        if !device.is_empty() {
                            self.gpu_device_rates.insert(device, (hps, total_hashes, workers));
                            self.recompute_gpu_aggregate();
                        } else {
                            self.gpu_hash_rate_hps = hps;
                            self.gpu_total_hashes = total_hashes;
                            self.gpu_workers = workers;
                        }
                        self.target_height = target_height;
                    }
                    MinerEvent::GpuStatus(status) => {
                        self.status_line = status;
                    }
                    MinerEvent::GpuStopped { device } => {
                        if let Some(entry) = self.gpu_device_rates.get_mut(&device) {
                            entry.0 = 0.0;
                            entry.2 = 0;
                        }
                        self.recompute_gpu_aggregate();
                    }
                    MinerEvent::BlockFound { height, hash, txs, reward, mode } => {
                        if mode == "solo" {
                            let card = BlockCard { height, hash: hash.clone(), txs, reward: reward.clone(), at: Instant::now(), confirmed: false, confirmations: 0 };
                            self.last_block_card = Some(card.clone());
                            self.block_history.push_front(card);
                            while self.block_history.len() > BLOCK_HISTORY_LIMIT { self.block_history.pop_back(); }
                            self.last_local_mined_at = Some(Instant::now());
                            self.last_success = Some(format!("Your block #{height} passed local consensus and durable storage. Network delivery is acknowledged or being retried automatically. Waiting for active-chain confirmation. Reward candidate: {reward}."));
                            self.status_line = "Your block is valid locally; network delivery and confirmation are tracked separately...".to_string();
                            // mined.mp3 is intentionally played only when the solo block is confirmed on the active chain.
                        } else if mode.starts_with("pool_compat_") {
                            self.last_block_card = None;
                            self.last_local_mined_at = None;
                            let reason = if mode == "pool_compat_melt" {
                                "a QUB Melt was confirmed without invoking the legacy pool-marker fee mismatch"
                            } else {
                                "pending pool shares bootstrapped an empty confirmed PPLNS window"
                            };
                            self.last_success = Some(format!("Pool compatibility block #{} passed unchanged HF127 consensus and durable storage: {}. QUB payouts remain deterministic; normal consensus-marked pool mining resumes automatically on the next parent.", height, reason));
                            self.status_line = "HF128 pool compatibility block accepted; returning to ordinary PPLNS mode on the next parent.".to_string();
                        } else {
                            self.last_block_card = None;
                            self.last_local_mined_at = None;
                            self.last_success = Some(format!("Pool block #{} passed local consensus and durable storage. Network delivery is acknowledged or being retried automatically. Rewards are split only after active-chain confirmation; check Address Activity for your payout.", height));
                            self.status_line = "Pool block is valid locally; network delivery is tracked separately. Pool rewards remain pending until active-chain confirmation.".to_string();
                            // HF106: no success sound at pool-candidate local acceptance. The pool/payout reward
                            // may still lose the peer race, so sounds are reserved for confirmed active-chain state.
                        }
                        should_refresh_snapshot = true;
                    }
                    MinerEvent::BlockStale { height, hash, winner_hash } => {
                        self.last_error = Some(format!("Block candidate #{height} became stale immediately after sync. Local hash {} lost to active hash {}. No reward was credited.", shorten_hash(&hash), shorten_hash(&winner_hash)));
                        self.status_line = "Stale block race detected; following the network-selected chain.".to_string();
                        should_refresh_snapshot = true;
                    }
                    MinerEvent::Status(status) => self.status_line = status,
                    MinerEvent::Error(err) => {
                        // v1.5.2: worker/guard errors are not always fatal. Keep the
                        // last error visible but let the miner thread decide whether it
                        // actually stops. This prevents transient pool-candidate or
                        // peer-safety warnings from silently killing all miners.
                        self.last_error = Some(err.clone());
                        self.status_line = err;
                    }
                    MinerEvent::PlanRejected(err) => {
                        plan_rejected = true;
                        if let Some(miner) = self.miner.as_ref() {
                            self.mining_plan_rejected_generation = Some(miner.generation);
                        }
                        self.mining_intent = None;
                        self.mining_restart_plan = None;
                        self.last_error = Some(err.clone());
                        self.status_line = format!("Mining plan rejected: {err}");
                    }
                    MinerEvent::Stopped { reason } => {
                        if reason == MinerExitReason::PlanRejected {
                            plan_rejected = true;
                        }
                        if !plan_rejected {
                            self.status_line = "Miner stopped.".to_string();
                        }
                        exit_reason = Some(reason);
                    }
                }
        }
        self.update_hashrate_records();
        if let Some(phase) = phase_change {
            self.set_mining_phase(phase);
        }
        // A Stopped event can be delivered just before the controller returns.
        // Retain its handle until the actual thread has finished; on panic, the
        // round-worker guard joins CPU/GPU children during unwinding first.
        // A panic=abort build terminates instead of reaching this restart path.
        let mut completed_reason = None;
        if let Some(miner) = self.miner.as_mut() {
            if exit_reason.is_some() { miner.exit_reason = exit_reason; }
            if controller_finished {
                completed_reason = Some(miner.exit_reason.unwrap_or(MinerExitReason::UnexpectedExit));
            }
        }
        if let Some(completed_reason) = completed_reason {
            let (retiring_generation, retiring_mode) = self
                .miner
                .as_ref()
                .map(|miner| (miner.generation, miner.mode.clone()))
                .unwrap_or((0, MinerRunMode::Solo { payout_address: String::new() }));
            let generation_rejected = plan_rejected
                || completed_reason == MinerExitReason::PlanRejected
                || self.mining_plan_rejected_generation == Some(retiring_generation);
            let restart_allowed = !generation_rejected
                && !self.manual_stop_requested
                && self.update_dialog.status != UpdateStatus::Ready
                && self.update_dialog.status != UpdateStatus::Installing;
            self.miner = None;
            self.hash_rate_hps = 0.0;
            self.gpu_hash_rate_hps = 0.0;
            self.total_hashes = 0;
            self.gpu_total_hashes = 0;
            self.miner_threads = 0;
            self.gpu_workers = 0;
            self.gpu_device.clear();
            self.gpu_device_rates.clear();
            self.miner_duty = 0;
            self.miner_gpu_power = 0;
            self.set_mining_phase(MiningPhase::Off);
            self.pool_mining_pool_id.clear();

            let matching_plan = hf129_authorized_restart_plan(
                &self.mining_intent,
                self.mining_restart_plan.as_ref(),
                retiring_generation,
                &retiring_mode,
            );
            if restart_allowed
                && matching_plan.is_some()
            {
                let plan = matching_plan.expect("matching restart plan checked");
                self.auto_restart_mining_at = Some(plan.at);
                self.status_line = match &plan.mode {
                    MinerRunMode::Pool { pool_id, .. } => format!(
                        "Pool miner generation {} stopped for {:?}; resuming the same pool {} only after the acknowledged gate.",
                        retiring_generation,
                        plan.cause,
                        shorten_hash(pool_id)
                    ),
                    MinerRunMode::Solo { .. } => format!(
                        "Solo miner generation {} stopped for {:?}; resuming Solo only after the acknowledged gate.",
                        retiring_generation, plan.cause
                    ),
                };
            } else if restart_allowed
                && completed_reason == MinerExitReason::UnexpectedExit
                && self.mining_intent.as_ref() == Some(&retiring_mode)
            {
                let restart_at = Instant::now() + Duration::from_secs(3);
                self.mining_restart_plan = Some(MiningRestartPlan {
                    at: restart_at,
                    mode: retiring_mode.clone(),
                    cause: MiningRestartCause::UnexpectedExit,
                    retiring_generation,
                });
                self.auto_restart_mining_at = Some(restart_at);
                self.status_line = match &retiring_mode {
                    MinerRunMode::Pool { pool_id, .. } => format!(
                        "Pool miner stopped unexpectedly; auto-restarting the same pool {} after sync...",
                        shorten_hash(pool_id)
                    ),
                    MinerRunMode::Solo { .. } => {
                        "Solo miner stopped unexpectedly; auto-restarting Solo after sync...".to_string()
                    }
                };
            } else {
                self.pool_mining_pool_id.clear();
                self.desired_pool_mining_pool_id.clear();
                self.manual_stop_requested = false;
                self.auto_restart_mining_at = None;
                self.mining_intent = None;
                self.mining_restart_plan = None;
            }
            self.mining_plan_rejected_generation = None;
        }
        if should_refresh_snapshot {
            self.start_background_snapshot_refresh();
        }
    }

    fn start_benchmark(&mut self) {
        if self.benchmark_running {
            return;
        }
        let config_path = self.prefs.config_path.clone();
        let payout = self.prefs.payout_address.trim().to_string();
        if payout.is_empty() {
            self.last_error = Some("Set a payout address before benchmarking.".to_string());
            return;
        }
        let seconds = self.prefs.benchmark_seconds.clamp(1, 30);
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let result = benchmark_hashing(&config_path, &payout, seconds);
            let _ = match result {
                Ok((hps, elapsed)) => tx.send(BenchmarkEvent::Done { hps, seconds: elapsed }),
                Err(err) => tx.send(BenchmarkEvent::Error(format!("Benchmark failed: {err:#}"))),
            };
        });
        self.benchmark_rx = Some(rx);
        self.benchmark_running = true;
        self.benchmark_result = None;
        self.status_line = "Benchmark running...".to_string();
    }

    fn poll_benchmark(&mut self) {
        let polled = self.benchmark_rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(BenchmarkEvent::Done { hps, seconds })) => {
                self.benchmark_running = false;
                self.benchmark_rx = None;
                self.benchmark_result = Some(format!("{} over {:.1}s", format_hps(hps), seconds));
                self.status_line = "Benchmark complete.".to_string();
            }
            Some(Ok(BenchmarkEvent::Error(err))) => {
                self.benchmark_running = false;
                self.benchmark_rx = None;
                self.last_error = Some(err);
                self.status_line = "Benchmark failed.".to_string();
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {
                if self.wallet_sync_in_flight {
                    let elapsed = self.last_wallet_sync.elapsed().as_secs();
                    self.status_line = format!("Syncing wallet balances and chain state... {elapsed}s elapsed");
                }
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.benchmark_running = false;
                self.benchmark_rx = None;
                self.last_error = Some("Benchmark worker disconnected.".to_string());
            }
        }
    }

    fn open_send_dialog(&mut self) {
        self.send_dialog.open = true;
        self.send_dialog.status = SendDialogStatus::Editing;
        self.send_dialog.message.clear();
        self.send_dialog.txid.clear();
        self.send_dialog.resolved_address.clear();
        self.send_dialog.relayed_to_peers = 0;
        self.send_dialog.last_checked_height = self.snapshot.height;
        self.send_dialog.last_relay_at = None;
        if self.send_dialog.fee.trim().is_empty() || self.send_dialog.fee.trim() == "0" {
            self.send_dialog.fee = default_fee_for_config(&self.prefs.config_path).unwrap_or_else(|| "0.00001".to_string());
        }
        if self.send_dialog.amount.trim().is_empty() {
            self.send_dialog.amount = "0".to_string();
        }
        if self.send_dialog.multi_rows.is_empty() {
            self.send_dialog.multi_rows.push(MultiSendRow::default());
        }
    }

    fn open_conversion_dialog(&mut self) {
        self.conversion_dialog.open = true;
        self.conversion_dialog.status = SendDialogStatus::Editing;
        self.conversion_dialog.message.clear();
        self.conversion_dialog.txid.clear();
        self.conversion_dialog.relayed_to_peers = 0;
        if self.conversion_dialog.fee.trim().is_empty() || self.conversion_dialog.fee.trim() == "0" {
            self.conversion_dialog.fee = "0.001".to_string();
        }
        if self.conversion_dialog.fee_asset.trim().is_empty() {
            self.conversion_dialog.fee_asset = "JIN".to_string();
        }
    }

    fn start_conversion_dialog(&mut self) {
        if self.snapshot.wallet_keys == 0 {
            self.conversion_dialog.status = SendDialogStatus::Failed;
            self.conversion_dialog.message = "No local wallet key is available. Create/import a local wallet first, then retry.".to_string();
            return;
        }
        let config_path = self.prefs.config_path.clone();
        let matrix_address = self.conversion_dialog.matrix_address.trim().to_string();
        let amount = self.conversion_dialog.amount.trim().to_string();
        let fee = self.conversion_dialog.fee.trim().to_string();
        let fee_asset = self.conversion_dialog.fee_asset.trim().to_ascii_uppercase();
        if matrix_address.is_empty() || amount.is_empty() || fee.is_empty() {
            self.conversion_dialog.status = SendDialogStatus::Failed;
            self.conversion_dialog.message = "Matrix address, amount, and fee are required.".to_string();
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.conversion_rx = Some(rx);
        self.conversion_dialog.status = SendDialogStatus::Sending;
        self.conversion_dialog.message = "Creating JIN Coin -> JIN Token conversion request...".to_string();
        self.conversion_dialog.txid.clear();
        self.conversion_dialog.relayed_to_peers = 0;
        thread::spawn(move || {
            match execute_gui_jin_token_conversion(&config_path, &matrix_address, &amount, &fee, &fee_asset) {
                Ok((txid, relayed_to_peers, local_mempooltx)) => {
                    let _ = tx.send(SendEvent::Created { txid, relayed_to_peers, local_mempooltx });
                }
                Err(err) => { let _ = tx.send(SendEvent::Failed(format!("{err:#}"))); }
            }
        });
    }

    fn poll_conversion_dialog(&mut self) {
        let polled = self.conversion_rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(SendEvent::Created { txid, relayed_to_peers, local_mempooltx })) => {
                self.conversion_dialog.status = SendDialogStatus::Pending;
                self.conversion_dialog.txid = txid.clone();
                self.conversion_dialog.relayed_to_peers = relayed_to_peers;
                self.conversion_dialog.message = format!("Conversion request created, added to local mempool, and explicitly acknowledged by {relayed_to_peers} peer(s). Local mempool tx: {local_mempooltx}. Waiting for block confirmation.");
                self.status_line = "JIN Coin -> Token conversion request is pending confirmation.".to_string();
                self.last_success = Some(format!("Conversion request pending: {}", shorten_hash(&txid)));
                self.conversion_rx = None;
                self.start_background_snapshot_refresh();
            }
            Some(Ok(SendEvent::Failed(err))) => {
                self.conversion_dialog.status = SendDialogStatus::Failed;
                self.conversion_dialog.message = err.clone();
                self.last_error = Some(format!("JIN conversion failed: {err}"));
                self.conversion_rx = None;
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.conversion_dialog.status = SendDialogStatus::Failed;
                self.conversion_dialog.message = "Conversion worker disconnected.".to_string();
                self.conversion_rx = None;
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }

        if self.conversion_dialog.status == SendDialogStatus::Pending
            && !self.conversion_dialog.txid.is_empty()
            && self.last_send_status_poll.elapsed() >= Duration::from_secs(5)
        {
            self.last_send_status_poll = ElapsedTimer::now();
            self.start_tx_status_check(self.conversion_dialog.txid.clone());
        }
    }

    fn open_qub_jin_dialog(&mut self, mode: QubJinMode) {
        self.qub_jin_dialog.open = true;
        self.qub_jin_dialog.mode = mode;
        self.qub_jin_dialog.status = SendDialogStatus::Editing;
        self.qub_jin_dialog.txid.clear();
        self.qub_jin_dialog.message.clear();
        self.qub_jin_dialog.relayed_to_peers = 0;
        self.qub_jin_dialog.local_mempooltx = 0;
        self.qub_jin_dialog.last_checked_height = self.snapshot.height;
        self.qub_jin_dialog.preview_key.clear();
        self.qub_jin_dialog.preview_lines = vec!["HF119: loading QUB/JIN preview in the background...".to_string()];
        self.qub_jin_preview_rx = None;
        self.qub_jin_preview_in_flight = false;
        if self.qub_jin_dialog.fee.trim().is_empty() || self.qub_jin_dialog.fee.trim() == "0" {
            self.qub_jin_dialog.fee = default_fee_for_config(&self.prefs.config_path).unwrap_or_else(|| "0.00001".to_string());
        }
        match mode {
            QubJinMode::Infuse => {
                if self.qub_jin_dialog.amount.trim().is_empty() || self.qub_jin_dialog.amount.trim() == "0" {
                    // HF119/v1.7.8: never load/scan the chain on the UI thread just
                    // because the user pressed the Infuse button. The async preview
                    // worker below computes the exact consensus step. This immediate
                    // default keeps the window responsive even on large mainnet data.
                    self.qub_jin_dialog.amount = "0.0021".to_string();
                }
            }
            QubJinMode::Melt => {
                if self.qub_jin_dialog.amount.trim().is_empty() || self.qub_jin_dialog.amount.trim() == "0" {
                    self.qub_jin_dialog.amount = "1".to_string();
                }
                if self.qub_jin_dialog.min_jin.trim().is_empty() {
                    self.qub_jin_dialog.min_jin = "0".to_string();
                }
            }
        }
        self.request_qub_jin_preview();
    }

    fn current_qub_jin_preview_key(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}",
            match self.qub_jin_dialog.mode { QubJinMode::Infuse => "infuse", QubJinMode::Melt => "melt" },
            self.qub_jin_dialog.amount.trim(),
            self.qub_jin_dialog.fee.trim(),
            self.qub_jin_dialog.min_jin.trim(),
            self.snapshot.height,
            self.prefs.config_path
        )
    }

    fn request_qub_jin_preview(&mut self) {
        if !self.qub_jin_dialog.open { return; }
        if matches!(self.qub_jin_dialog.status, SendDialogStatus::Sending | SendDialogStatus::Pending | SendDialogStatus::Confirmed) { return; }
        let key = self.current_qub_jin_preview_key();
        if key == self.qub_jin_dialog.preview_key { return; }
        if self.qub_jin_preview_in_flight { return; }

        let config_path = self.prefs.config_path.clone();
        let mode = self.qub_jin_dialog.mode;
        let amount = self.qub_jin_dialog.amount.trim().to_string();
        let fee = self.qub_jin_dialog.fee.trim().to_string();
        let min_jin = self.qub_jin_dialog.min_jin.trim().to_string();
        let (tx, rx) = mpsc::channel();
        self.qub_jin_preview_rx = Some(rx);
        self.qub_jin_preview_in_flight = true;
        self.qub_jin_dialog.preview_key = key.clone();
        self.qub_jin_dialog.preview_lines = vec!["Calculating QUB/JIN preview without blocking the GUI...".to_string()];
        thread::spawn(move || {
            let result = qub_jin_action_preview_for_gui(&config_path, mode, &amount, &fee, &min_jin)
                .map_err(|err| format!("{err:#}"));
            let event = match result {
                Ok(lines) => QubJinPreviewEvent::Ready { key, lines },
                Err(message) => QubJinPreviewEvent::Failed { key, message },
            };
            let _ = tx.send(event);
        });
    }

    fn poll_qub_jin_preview(&mut self, ctx: &egui::Context) {
        let event = self.qub_jin_preview_rx.as_ref().and_then(|rx| match rx.try_recv() {
            Ok(event) => Some(event),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(QubJinPreviewEvent::Failed { key: self.qub_jin_dialog.preview_key.clone(), message: "QUB/JIN preview worker disconnected.".to_string() }),
        });
        let Some(event) = event else { return; };
        self.qub_jin_preview_rx = None;
        self.qub_jin_preview_in_flight = false;
        match event {
            QubJinPreviewEvent::Ready { key, lines } => {
                if key == self.qub_jin_dialog.preview_key {
                    self.qub_jin_dialog.preview_lines = lines;
                }
            }
            QubJinPreviewEvent::Failed { key, message } => {
                if key == self.qub_jin_dialog.preview_key {
                    self.qub_jin_dialog.preview_lines = vec![format!("Preview unavailable: {message}")];
                }
            }
        }
        // If the user typed while the previous worker was running, immediately queue
        // a fresh background preview after applying the stale/current result.
        self.request_qub_jin_preview();
        ctx.request_repaint();
    }

    fn start_qub_jin_dialog(&mut self) {
        if self.snapshot.wallet_keys == 0 {
            self.qub_jin_dialog.status = SendDialogStatus::Failed;
            self.qub_jin_dialog.message = "No local wallet key is available. Create/import a local wallet first, then retry.".to_string();
            return;
        }
        if !self.snapshot.qub_jin_infusion_active {
            self.qub_jin_dialog.status = SendDialogStatus::Failed;
            self.qub_jin_dialog.message = format!("QUB/JIN infusion activates at block #{}; current local height is #{}.", self.snapshot.qub_jin_infusion_activation_height, self.snapshot.height);
            return;
        }
        let config_path = self.prefs.config_path.clone();
        let mode = self.qub_jin_dialog.mode;
        let amount = self.qub_jin_dialog.amount.trim().to_string();
        let fee = self.qub_jin_dialog.fee.trim().to_string();
        let min_jin = self.qub_jin_dialog.min_jin.trim().to_string();
        if amount.is_empty() || fee.is_empty() {
            self.qub_jin_dialog.status = SendDialogStatus::Failed;
            self.qub_jin_dialog.message = "Amount and fee are required.".to_string();
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.qub_jin_rx = Some(rx);
        self.qub_jin_dialog.status = SendDialogStatus::Sending;
        self.qub_jin_dialog.txid.clear();
        self.qub_jin_dialog.relayed_to_peers = 0;
        self.qub_jin_dialog.local_mempooltx = 0;
        self.qub_jin_dialog.message = match mode {
            QubJinMode::Infuse => "Creating JIN -> QUB infusion transaction in a background worker with HF119 non-blocking preview/signing and HF117 pending-tx recovery...".to_string(),
            QubJinMode::Melt => "Creating QUB melt -> JIN transaction in a background worker with HF119 non-blocking preview/signing and HF117 pending-tx recovery...".to_string(),
        };
        thread::spawn(move || {
            let result = match mode {
                QubJinMode::Infuse => execute_gui_qub_jin_infuse(&config_path, &amount, &fee),
                QubJinMode::Melt => execute_gui_qub_jin_melt(&config_path, &amount, &fee, if min_jin.trim().is_empty() { None } else { Some(min_jin.as_str()) }),
            };
            match result {
                Ok((txid, relayed_to_peers, local_mempooltx)) => { let _ = tx.send(SendEvent::Created { txid, relayed_to_peers, local_mempooltx }); }
                Err(err) => { let _ = tx.send(SendEvent::Failed(format!("{err:#}"))); }
            }
        });
    }

    fn poll_qub_jin_dialog(&mut self) {
        let mut event = None;
        if let Some(rx) = &self.qub_jin_rx {
            match rx.try_recv() {
                Ok(ev) => event = Some(ev),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => event = Some(SendEvent::Failed("QUB/JIN worker disconnected.".to_string())),
            }
        }
        if let Some(ev) = event {
            self.qub_jin_rx = None;
            match ev {
                SendEvent::Created { txid, relayed_to_peers, local_mempooltx } => {
                    self.qub_jin_dialog.status = SendDialogStatus::Pending;
                    self.qub_jin_dialog.txid = txid.clone();
                    self.qub_jin_dialog.relayed_to_peers = relayed_to_peers;
                    self.qub_jin_dialog.local_mempooltx = local_mempooltx;
                    self.qub_jin_dialog.message = format!(
                        "{} pending. txid={} local mempool={} relayed_to_peers={}. QUB Core will keep exact-rebroadcasting from wallet-pending-txs.json until confirmed.",
                        self.qub_jin_dialog.mode.pending_label(),
                        shorten_hash(&txid),
                        local_mempooltx,
                        relayed_to_peers
                    );
                    self.last_success = Some(format!("{} created: {}", self.qub_jin_dialog.mode.pending_label(), shorten_hash(&txid)));
                    self.last_send_status_poll = ElapsedTimer::with_elapsed(Duration::from_secs(10));
                    self.start_tx_status_check(txid);
                    self.start_background_snapshot_refresh();
                }
                SendEvent::Failed(err) => {
                    self.qub_jin_dialog.status = SendDialogStatus::Failed;
                    self.qub_jin_dialog.message = err;
                }
            }
        }

        if self.qub_jin_dialog.status == SendDialogStatus::Pending
            && !self.qub_jin_dialog.txid.is_empty()
            && self.last_send_status_poll.elapsed() >= Duration::from_secs(5)
        {
            self.last_send_status_poll = ElapsedTimer::now();
            self.start_tx_status_check(self.qub_jin_dialog.txid.clone());
        }
    }

    fn open_send_dialog_for(&mut self, asset: &str) {
        self.send_dialog.asset = asset.to_ascii_uppercase();
        if self.send_dialog.asset == "JIN" {
            self.send_dialog.fee_asset = "JIN".to_string();
            if self.send_dialog.fee.trim().is_empty() || self.send_dialog.fee.trim() == "0" {
                self.send_dialog.fee = "0.001".to_string();
            }
        } else {
            self.send_dialog.fee_asset = "QUB".to_string();
            if self.send_dialog.fee.trim().is_empty() || self.send_dialog.fee.trim() == "0" {
                self.send_dialog.fee = default_fee_for_config(&self.prefs.config_path).unwrap_or_else(|| "0.00001".to_string());
            }
        }
        self.open_send_dialog();
    }

    fn start_send_dialog(&mut self) {
        if self.snapshot.wallet_keys == 0 {
            self.send_dialog.status = SendDialogStatus::Failed;
            self.send_dialog.message = "No local wallet key is available. Create/import a local wallet first, then retry.".to_string();
            return;
        }
        let mode = self.send_dialog.send_mode;
        let config_path = self.prefs.config_path.clone();
        let fee = self.send_dialog.fee.trim().to_string();
        let asset = self.send_dialog.asset.trim().to_ascii_uppercase();
        let fee_asset = self.send_dialog.fee_asset.trim().to_ascii_uppercase();

        let work = match mode {
            SendMode::Single => {
                let recipient = self.send_dialog.recipient.trim().to_string();
                let amount = self.send_dialog.amount.trim().to_string();
                if recipient.is_empty() || amount.is_empty() || fee.is_empty() {
                    self.send_dialog.status = SendDialogStatus::Failed;
                    self.send_dialog.message = "Recipient, amount, and fee are required.".to_string();
                    return;
                }
                SendWork::Single { recipient, amount, fee, asset, fee_asset }
            }
            SendMode::Multi => {
                let entries = self.send_dialog.multi_rows.iter()
                    .map(|row| (row.recipient.trim(), row.amount.trim()))
                    .filter(|(recipient, amount)| !recipient.is_empty() || !amount.is_empty())
                    .map(|(recipient, amount)| format!("{recipient},{amount}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                self.send_dialog.multi_entries = entries.clone();
                if entries.trim().is_empty() || fee.is_empty() {
                    self.send_dialog.status = SendDialogStatus::Failed;
                    self.send_dialog.message = "Add at least one multi-send row with recipient and amount, and set a fee.".to_string();
                    return;
                }
                if self.send_dialog.multi_rows.iter().filter(|row| !row.recipient.trim().is_empty() || !row.amount.trim().is_empty()).count() > MAX_SEND_ENTRIES_PER_TX {
                    self.send_dialog.status = SendDialogStatus::Failed;
                    self.send_dialog.message = format!("Multi-send supports at most {} entries.", MAX_SEND_ENTRIES_PER_TX);
                    return;
                }
                SendWork::Multi { entries, fee, asset, fee_asset }
            }
            SendMode::Blast => {
                if self.send_dialog.blast_create_mode {
                    let total = self.send_dialog.blast_total.trim().to_string();
                    let per_claim = self.send_dialog.blast_per_claim.trim().to_string();
                    let mut private_code = self.send_dialog.blast_private_code.trim().to_string();
                    if total.is_empty() || per_claim.is_empty() || fee.is_empty() {
                        self.send_dialog.status = SendDialogStatus::Failed;
                        self.send_dialog.message = "Blast total, per-claim amount, and fee are required.".to_string();
                        return;
                    }
                    let max_claims = match compute_blast_max_claims_text(&total, &per_claim) {
                        Ok(v) => v,
                        Err(err) => {
                            self.send_dialog.status = SendDialogStatus::Failed;
                            self.send_dialog.message = format!("Invalid Blast amounts: {err:#}");
                            return;
                        }
                    };
                    private_code = generate_gui_blast_code();
                    self.send_dialog.blast_private_code = private_code.clone();
                    self.send_dialog.blast_last_claim_payload.clear();
                    self.send_dialog.blast_show_qr = false;
                    SendWork::BlastCreate { total, per_claim, max_claims, private_code, fee }
                } else {
                    let claim_code = self.send_dialog.blast_claim_code.trim().to_string();
                    let claimant = self.send_dialog.blast_claimant_address.trim().to_string();
                    if claim_code.is_empty() {
                        self.send_dialog.status = SendDialogStatus::Failed;
                        self.send_dialog.message = "Blast claim code is required.".to_string();
                        return;
                    }
                    SendWork::BlastClaim { claim_code, claimant }
                }
            }
        };

        self.send_dialog.resolved_address.clear();
        let (tx, rx) = mpsc::channel();
        self.send_rx = Some(rx);
        self.send_dialog.status = SendDialogStatus::Sending;
        self.send_dialog.message = match mode {
            SendMode::Single => "Creating, signing, adding to local mempool, and relaying transaction...".to_string(),
            SendMode::Multi => "Creating multi-send transaction, signing locally, and relaying...".to_string(),
            SendMode::Blast => if self.send_dialog.blast_create_mode { "Creating Blast vault and private claim code...".to_string() } else { "Claiming Blast with the local wallet...".to_string() },
        };
        self.send_dialog.txid.clear();
        self.send_dialog.relayed_to_peers = 0;
        thread::spawn(move || {
            let result = match work {
                SendWork::Single { recipient, amount, fee, asset, fee_asset } => execute_gui_send_transaction(&config_path, &recipient, &amount, &fee, &asset, &fee_asset),
                SendWork::Multi { entries, fee, asset, fee_asset } => execute_gui_multi_send_transaction(&config_path, &entries, &fee, &asset, &fee_asset),
                SendWork::BlastCreate { total, per_claim, max_claims, private_code, fee } => execute_gui_blast_create(&config_path, &total, &per_claim, &max_claims, &private_code, &fee),
                SendWork::BlastClaim { claim_code, claimant } => execute_gui_blast_claim(&config_path, &claim_code, &claimant),
            };
            match result {
                Ok((txid, relayed_to_peers, local_mempooltx)) => { let _ = tx.send(SendEvent::Created { txid, relayed_to_peers, local_mempooltx }); }
                Err(err) => { let _ = tx.send(SendEvent::Failed(format!("{err:#}"))); }
            }
        });
    }

    fn poll_send_dialog(&mut self) {
        let mut event = None;
        if let Some(rx) = &self.send_rx {
            match rx.try_recv() {
                Ok(ev) => event = Some(ev),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => event = Some(SendEvent::Failed("Send worker disconnected.".to_string())),
            }
        }
        if let Some(ev) = event {
            self.send_rx = None;
            match ev {
                SendEvent::Created { txid, relayed_to_peers, local_mempooltx } => {
                    self.send_dialog.status = SendDialogStatus::Pending;
                    self.send_dialog.txid = txid.clone();
                    self.send_dialog.relayed_to_peers = relayed_to_peers;
                    self.send_dialog.message = if self.send_dialog.send_mode == SendMode::Blast && self.send_dialog.blast_create_mode {
                        let claim_payload = Hash256::from_hex(&txid)
                            .ok()
                            .and_then(|h| make_blast_code_payload(h, 0, &self.send_dialog.blast_private_code).ok())
                            .unwrap_or_default();
                        if !claim_payload.is_empty() {
                            self.send_dialog.blast_last_claim_payload = claim_payload.clone();
                            self.send_dialog.blast_show_qr = false;
                            if let Err(err) = save_blast_code_record_for_gui(&self.prefs.config_path, &txid, &self.send_dialog.blast_private_code, &claim_payload) {
                                self.last_error = Some(format!("Blast code save warning: {err:#}"));
                            }
                        }
                        let claim_note = if claim_payload.is_empty() { String::new() } else { format!("\nPRIVATE CLAIM CODE / QR PAYLOAD: {claim_payload}") };
                        format!(
                            "Blast vault pending confirmation. txid={}; local mempool={}, relayed_to_peers={}. Keep this private code visible only to the Blast creator.{}",
                            shorten_hash(&txid), local_mempooltx, relayed_to_peers, claim_note
                        )
                    } else {
                        format!(
                            "Pending confirmation. txid={}; local mempool={}, relayed_to_peers={}. Keep QUB Core open until a block includes it.",
                            shorten_hash(&txid), local_mempooltx, relayed_to_peers
                        )
                    };
                    self.last_success = Some(format!("Transaction created: {}", shorten_hash(&txid)));
                    self.last_send_status_poll = ElapsedTimer::with_elapsed(Duration::from_secs(10));
                    self.start_background_snapshot_refresh();
                }
                SendEvent::Failed(err) => {
                    self.send_dialog.status = SendDialogStatus::Failed;
                    self.send_dialog.message = err;
                }
            }
        }

        if self.send_dialog.status == SendDialogStatus::Pending
            && !self.send_dialog.txid.is_empty()
            && self.last_send_status_poll.elapsed() >= Duration::from_secs(5)
        {
            self.last_send_status_poll = ElapsedTimer::now();
            self.start_tx_status_check(self.send_dialog.txid.clone());
        }
    }



    fn open_buy_jin_dialog(&mut self, ctx: &egui::Context) {
        self.buy_jin_dialog.open = true;
        if !matches!(self.buy_jin_dialog.status, SendDialogStatus::Pending | SendDialogStatus::Confirmed) {
            self.buy_jin_dialog.message.clear();
        }
        if self.buy_jin_dialog.fee.trim().is_empty() || self.buy_jin_dialog.fee.trim() == "0" {
            self.buy_jin_dialog.fee = default_fee_for_config(&self.prefs.config_path).unwrap_or_else(|| "0.00001".to_string());
        }
        self.request_buy_jin_listings(ctx, true);
    }

    fn request_buy_jin_listings(&mut self, ctx: &egui::Context, force: bool) {
        // Never replace the purchase receiver or start overlapping index reads.
        if self.buy_jin_rx.is_some() || self.buy_jin_dialog.status == SendDialogStatus::Sending { return; }
        let refresh_key = (self.prefs.config_path.clone(), self.snapshot.height, self.snapshot.best_hash.clone());
        if !force && self.buy_jin_dialog.last_refresh_key.as_ref() == Some(&refresh_key) { return; }
        self.buy_jin_dialog.last_refresh_key = Some(refresh_key);
        self.buy_jin_dialog.sale = None;
        self.buy_jin_dialog.preview_key.clear();
        let config_path = self.prefs.config_path.clone();
        let repaint = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.buy_jin_rx = Some(rx);
        self.buy_jin_dialog.loading = true;
        if !matches!(self.buy_jin_dialog.status, SendDialogStatus::Pending | SendDialogStatus::Confirmed) {
            self.buy_jin_dialog.message = "Loading JIN public sale listings in background...".to_string();
        }
        thread::spawn(move || {
            let result = jin_sale_listings_for_gui(&config_path).map_err(|err| format!("{err:#}"));
            let _ = tx.send(BuyJinEvent::Listings { config_path, result });
            repaint.request_repaint();
        });
    }

    fn start_buy_jin_purchase(&mut self) {
        if self.buy_jin_dialog.loading || self.buy_jin_rx.is_some()
            || self.buy_jin_dialog.status == SendDialogStatus::Sending { return; }
        if let Err(message) = jin_sale_buy_form_check(
            self.buy_jin_dialog.sale.as_ref(),
            self.buy_jin_dialog.selected_listing,
            &self.buy_jin_dialog.amount_jin,
            &self.buy_jin_dialog.fee,
        ) {
            self.buy_jin_dialog.status = SendDialogStatus::Failed;
            self.buy_jin_dialog.message = message;
            return;
        }
        if self.snapshot.wallet_keys == 0 {
            self.buy_jin_dialog.status = SendDialogStatus::Failed;
            self.buy_jin_dialog.message = "No local wallet key is available. Create/import a local wallet first, then retry.".to_string();
            return;
        }
        let listing_id = self.buy_jin_dialog.selected_listing.to_string();
        let amount = self.buy_jin_dialog.amount_jin.trim().to_string();
        let fee = self.buy_jin_dialog.fee.trim().to_string();
        if amount.is_empty() || fee.is_empty() {
            self.buy_jin_dialog.status = SendDialogStatus::Failed;
            self.buy_jin_dialog.message = "Amount and fee are required.".to_string();
            return;
        }
        let config_path = self.prefs.config_path.clone();
        let (tx, rx) = mpsc::channel();
        self.buy_jin_rx = Some(rx);
        self.buy_jin_dialog.status = SendDialogStatus::Sending;
        self.buy_jin_dialog.message = "Creating JIN public sale purchase in background...".to_string();
        self.buy_jin_dialog.txid.clear();
        thread::spawn(move || {
            match execute_gui_buy_jin(&config_path, &listing_id, &amount, &fee) {
                Ok((txid, relayed_to_peers, local_mempooltx)) => { let _ = tx.send(BuyJinEvent::Created { txid, relayed_to_peers, local_mempooltx }); }
                Err(err) => { let _ = tx.send(BuyJinEvent::Failed(format!("{err:#}"))); }
            }
        });
    }

    fn poll_buy_jin_dialog(&mut self, ctx: &egui::Context) {
        let polled = self.buy_jin_rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(BuyJinEvent::Listings { config_path, result })) => {
                self.buy_jin_rx = None;
                self.buy_jin_dialog.loading = false;
                if config_path != self.prefs.config_path {
                    self.buy_jin_dialog.sale = None;
                    self.buy_jin_dialog.last_refresh_key = None;
                    return;
                }
                match result {
                    Ok(sale) => {
                        if !sale.listings.iter().any(|l| l.listing_id == self.buy_jin_dialog.selected_listing && l.remaining_units > 0) {
                            self.buy_jin_dialog.selected_listing = sale.listings.iter()
                                .find(|l| l.remaining_units > 0)
                                .or_else(|| sale.listings.first())
                                .map(|l| l.listing_id)
                                .unwrap_or(u32::MAX);
                        }
                        self.buy_jin_dialog.page = self.buy_jin_dialog.page.min(sale.listings.len().saturating_sub(1) / 12);
                        if !matches!(self.buy_jin_dialog.status, SendDialogStatus::Pending | SendDialogStatus::Confirmed) {
                            self.buy_jin_dialog.message = format!("Sale availability checked at local block #{}.", sale.chain_height);
                        }
                        self.buy_jin_dialog.sale = Some(sale);
                    }
                    Err(err) => {
                        self.buy_jin_dialog.sale = None;
                        self.buy_jin_dialog.message = format!("Could not load JIN sale listings: {err}. Refresh to retry.");
                    }
                }
            }
            Some(Ok(BuyJinEvent::Created { txid, relayed_to_peers, local_mempooltx })) => {
                self.buy_jin_rx = None;
                self.buy_jin_dialog.status = SendDialogStatus::Pending;
                self.buy_jin_dialog.txid = txid.clone();
                self.buy_jin_dialog.relayed_to_peers = relayed_to_peers;
                self.buy_jin_dialog.message = format!("JIN purchase pending. txid={} local mempool={} relayed_to_peers={}. Waiting for confirmation.", shorten_hash(&txid), local_mempooltx, relayed_to_peers);
                self.last_success = Some(format!("JIN purchase created: {}", shorten_hash(&txid)));
                self.last_send_status_poll = ElapsedTimer::with_elapsed(Duration::from_secs(10));
                self.start_tx_status_check(txid);
                self.start_background_snapshot_refresh();
                self.request_buy_jin_listings(ctx, true);
            }
            Some(Ok(BuyJinEvent::Failed(err))) => {
                self.buy_jin_rx = None;
                self.buy_jin_dialog.status = SendDialogStatus::Failed;
                self.buy_jin_dialog.message = err;
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.buy_jin_rx = None;
                self.buy_jin_dialog.loading = false;
                self.buy_jin_dialog.message = "JIN sale worker disconnected.".to_string();
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }
        if self.buy_jin_dialog.status == SendDialogStatus::Pending
            && !self.buy_jin_dialog.txid.is_empty()
            && self.last_send_status_poll.elapsed() >= Duration::from_secs(5)
        {
            self.last_send_status_poll = ElapsedTimer::now();
            self.start_tx_status_check(self.buy_jin_dialog.txid.clone());
        }
    }

    fn open_qns_dialog(&mut self) {
        self.qns_dialog.open = true;
        self.qns_dialog.status = QnsDialogStatus::Editing;
        self.qns_dialog.message.clear();
        self.qns_dialog.txid.clear();
        self.qns_dialog.relayed_to_peers = 0;
        if self.qns_dialog.target_address.trim().is_empty() {
            self.qns_dialog.target_address = if !self.snapshot.default_address.is_empty() { self.snapshot.default_address.clone() } else { self.prefs.payout_address.clone() };
        }
        if self.qns_dialog.fee.trim().is_empty() || self.qns_dialog.fee.trim() == "0" {
            self.qns_dialog.fee = default_fee_for_config(&self.prefs.config_path).unwrap_or_else(|| "0.00001".to_string());
        }
        if self.qns_dialog.price.trim().is_empty() || self.qns_dialog.price == "-" {
            self.qns_dialog.price = "Click Calculate cost.".to_string();
        }
    }

    fn update_qns_price_preview(&mut self) {
        if self.qns_dialog.name.trim().is_empty() { self.qns_dialog.price = "-".to_string(); return; }
        match qns_price_for_gui(&self.prefs.config_path, &self.qns_dialog.name) {
            Ok(price) => self.qns_dialog.price = price,
            Err(err) => self.qns_dialog.price = format!("error: {err}"),
        }
    }

    fn start_qns_dialog(&mut self) {
        if self.snapshot.wallet_keys == 0 {
            self.qns_dialog.status = QnsDialogStatus::Failed;
            self.qns_dialog.message = "No local wallet key is available for paying the QNS registration.".to_string();
            return;
        }
        let config_path = self.prefs.config_path.clone();
        let name = self.qns_dialog.name.trim().to_string();
        let target = self.qns_dialog.target_address.trim().to_string();
        let fee = self.qns_dialog.fee.trim().to_string();
        let (tx, rx) = mpsc::channel();
        self.qns_rx = Some(rx);
        self.qns_dialog.status = QnsDialogStatus::Sending;
        self.qns_dialog.message = "Creating, signing, adding to local mempool, and relaying QNS registration...".to_string();
        self.qns_dialog.txid.clear();
        thread::spawn(move || {
            match execute_gui_qns_register(&config_path, &name, &target, &fee) {
                Ok((txid, relayed_to_peers, local_mempooltx)) => {
                    let _ = tx.send(QnsEvent::Created { txid, relayed_to_peers, local_mempooltx });
                }
                Err(err) => { let _ = tx.send(QnsEvent::Failed(format!("{err:#}"))); }
            }
        });
    }

    fn poll_qns_dialog(&mut self) {
        let mut event = None;
        if let Some(rx) = &self.qns_rx {
            match rx.try_recv() {
                Ok(ev) => event = Some(ev),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => event = Some(QnsEvent::Failed("QNS worker disconnected.".to_string())),
            }
        }
        if let Some(ev) = event {
            self.qns_rx = None;
            match ev {
                QnsEvent::Created { txid, relayed_to_peers, local_mempooltx } => {
                    self.qns_dialog.status = QnsDialogStatus::Pending;
                    self.qns_dialog.txid = txid.clone();
                    self.qns_dialog.relayed_to_peers = relayed_to_peers;
                    self.qns_dialog.message = format!("QNS registration pending. txid={}; local mempool={}, relayed_to_peers={}.", shorten_hash(&txid), local_mempooltx, relayed_to_peers);
                    self.start_background_snapshot_refresh();
                }
                QnsEvent::Failed(err) => {
                    self.qns_dialog.status = QnsDialogStatus::Failed;
                    self.qns_dialog.message = err;
                }
            }
        }
        if self.qns_dialog.status == QnsDialogStatus::Pending
            && !self.qns_dialog.txid.is_empty()
            && self.last_send_status_poll.elapsed() >= Duration::from_secs(5)
        {
            self.last_send_status_poll = ElapsedTimer::now();
            self.start_tx_status_check(self.qns_dialog.txid.clone());
        }
    }


    fn open_pools_window(&mut self) {
        self.pool_dialog.open = true;
        if self.pool_dialog.miner_address.trim().is_empty() {
            self.pool_dialog.miner_address = if !self.prefs.payout_address.trim().is_empty() { self.prefs.payout_address.clone() } else { self.snapshot.default_address.clone() };
        }
        self.ensure_pool_selection_from_last();
        if self.pool_dialog.create_fee.trim().is_empty() { self.pool_dialog.create_fee = "0.00001".to_string(); }
        if self.pool_dialog.manage_fee.trim().is_empty() { self.pool_dialog.manage_fee = "0.00001".to_string(); }
    }

    fn pool_by_id(&self, id: &str) -> Option<&PoolUiSummary> {
        let id = id.trim();
        if id.is_empty() { return None; }
        self.snapshot.pools.iter().find(|p| p.pool_id == id)
    }

    fn selected_pool(&self) -> Option<&PoolUiSummary> {
        self.pool_by_id(&self.pool_dialog.selected_pool_id)
    }

    fn ensure_pool_selection_from_last(&mut self) {
        if !self.pool_dialog.selected_pool_id.trim().is_empty() && self.pool_by_id(&self.pool_dialog.selected_pool_id).is_some() {
            return;
        }
        if !self.prefs.last_pool_id.trim().is_empty() {
            let last = self.prefs.last_pool_id.clone();
            if let Some(pool) = self.pool_by_id(&last).cloned() {
                self.select_pool_for_gui(&pool);
                return;
            }
        }
        self.pool_dialog.selected_pool_id.clear();
        self.pool_dialog.join_pool_id.clear();
    }

    fn remember_pool_for_user(&mut self, pool_id: &str) {
        let pool_id = pool_id.trim();
        if pool_id.is_empty() { return; }
        self.prefs.last_pool_id = pool_id.to_string();
        self.prefs_dirty = true;
        if let Some(pool) = self.pool_by_id(pool_id).cloned() {
            self.select_pool_for_gui(&pool);
        } else {
            self.pool_dialog.selected_pool_id = pool_id.to_string();
            self.pool_dialog.join_pool_id = pool_id.to_string();
        }
    }

    fn pool_activation_ready(&self) -> bool {
        self.snapshot.height.saturating_add(1) >= self.snapshot.pools_activation_height
    }

    fn apply_hf105_first_run_auto_restart_default(&mut self) {
        if self.prefs.hf105_auto_restart_default_applied { return; }
        self.prefs.start_mining_after_update_restart = true;
        self.prefs.start_mining_after_update_restart_mode = if !self.prefs.last_pool_id.trim().is_empty() {
            AutoMiningMode::Pool
        } else {
            AutoMiningMode::Solo
        };
        self.prefs.hf105_auto_restart_default_applied = true;
        self.prefs_dirty = true;
    }

    fn auto_mining_mode_label(&self, mode: AutoMiningMode) -> String {
        match mode {
            AutoMiningMode::Solo => "Solo".to_string(),
            AutoMiningMode::Pool => {
                if let Some(pool) = self.pool_by_id(&self.prefs.last_pool_id) {
                    format!("Pool ({})", pool.name)
                } else if !self.prefs.last_pool_id.trim().is_empty() {
                    format!("Pool ({})", shorten_hash(&self.prefs.last_pool_id))
                } else {
                    "Pool (select/join a pool first)".to_string()
                }
            }
        }
    }

    fn start_mining_from_auto_mode(&mut self, mode: AutoMiningMode, reason: &str) {
        match mode {
            AutoMiningMode::Solo => {
                self.pool_mining_pool_id.clear();
                self.desired_pool_mining_pool_id.clear();
                self.status_line = format!("QUB Core {}: starting Solo mining after local wallet/chain view loaded.", reason);
                self.start_mining();
            }
            AutoMiningMode::Pool => {
                self.ensure_pool_selection_from_last();
                let pool_id = self.prefs.last_pool_id.trim().to_string();
                if pool_id.is_empty() {
                    self.status_line = format!("QUB Core {}: Pool mode is selected, but no pool is selected yet. Open Pools and click Mine once.", reason);
                    return;
                }
                if !self.pool_activation_ready() {
                    self.status_line = format!("QUB Core {}: Pool mode is selected, but pool mining is not active at the current height yet.", reason);
                    return;
                }
                let label = self.auto_mining_mode_label(AutoMiningMode::Pool);
                self.status_line = format!("QUB Core {}: starting {} after local wallet/chain view loaded.", reason, label);
                self.start_pool_mining(pool_id);
            }
        }
    }

    fn select_pool_for_gui(&mut self, pool: &PoolUiSummary) {
        self.pool_dialog.selected_pool_id = pool.pool_id.clone();
        self.pool_dialog.join_pool_id = pool.pool_id.clone();
        self.pool_dialog.manage_pool_id = pool.pool_id.clone();
        self.pool_dialog.rename_name = pool.name.clone();
        self.pool_dialog.new_commission_bps = pool.commission_bps.to_string();
        if self.pool_dialog.miner_address.trim().is_empty() {
            self.pool_dialog.miner_address = if !self.prefs.payout_address.trim().is_empty() { self.prefs.payout_address.clone() } else { self.snapshot.default_address.clone() };
        }
    }

    fn start_pool_create_dialog(&mut self) {
        if self.snapshot.wallet_keys == 0 { self.pool_action_failed("No local wallet key is available for pool creation.".to_string()); return; }
        let config_path = self.prefs.config_path.clone();
        let name = self.pool_dialog.create_name.trim().to_string();
        let commission_bps = self.pool_dialog.create_commission_bps.trim().to_string();
        let capacity_slots = self.pool_dialog.create_capacity_slots;
        let manager_address = if !self.prefs.payout_address.trim().is_empty() { self.prefs.payout_address.trim().to_string() } else { self.snapshot.default_address.clone() };
        let fee = self.pool_dialog.create_fee.trim().to_string();
        let (tx, rx) = mpsc::channel();
        self.pool_rx = Some(rx);
        self.pool_dialog.status = SendDialogStatus::Sending;
        self.pool_dialog.action = "create".to_string();
        self.pool_dialog.message = "Creating pool transaction and relaying it...".to_string();
        self.pool_dialog.txid.clear();
        thread::spawn(move || {
            match execute_gui_pool_create(&config_path, &name, &commission_bps, capacity_slots, &manager_address, &fee) {
                Ok(ev) => { let _ = tx.send(ev); }
                Err(err) => { let _ = tx.send(PoolGuiEvent::Failed(format!("{err:#}"))); }
            }
        });
    }

    fn start_pool_join_dialog(&mut self, start_mining_after: bool) {
        if self.snapshot.wallet_keys == 0 { self.pool_action_failed("No local wallet private key is available for signing pool shares.".to_string()); return; }
        let pool_id = self.pool_dialog.join_pool_id.trim().to_string();
        if pool_id.is_empty() { self.pool_action_failed("Select a pool first.".to_string()); return; }
        self.remember_pool_for_user(&pool_id);
        if start_mining_after {
            self.desired_pool_mining_pool_id = pool_id.trim().to_string();
            self.manual_stop_requested = false;
            self.auto_restart_mining_at = None;
        }
        let config_path = self.prefs.config_path.clone();
        let miner_address = if !self.pool_dialog.miner_address.trim().is_empty() { self.pool_dialog.miner_address.trim().to_string() } else if !self.prefs.payout_address.trim().is_empty() { self.prefs.payout_address.trim().to_string() } else { self.snapshot.default_address.clone() };
        let pool_id_for_start = pool_id.clone();
        let (tx, rx) = mpsc::channel();
        self.pool_rx = Some(rx);
        self.pool_dialog.status = SendDialogStatus::Sending;
        self.pool_dialog.action = if start_mining_after { "join+mine".to_string() } else { "join".to_string() };
        self.pool_dialog.message = "Creating PoW share transaction for pool join...".to_string();
        self.pool_dialog.txid.clear();
        thread::spawn(move || {
            match execute_gui_pool_join(&config_path, &pool_id, &miner_address) {
                Ok(mut ev) => {
                    if start_mining_after {
                        if let PoolGuiEvent::Created { message, .. } = &mut ev {
                            message.push_str(" Start pool mining after this share confirms, or keep QUB Core open while the network confirms it.");
                        }
                    }
                    let _ = tx.send(ev);
                }
                Err(err) => { let _ = tx.send(PoolGuiEvent::Failed(format!("{err:#}"))); }
            }
        });
        if start_mining_after {
            self.pool_dialog.selected_pool_id = pool_id_for_start;
        }
    }

    fn start_pool_topup_dialog(&mut self) {
        let pool_id = self.pool_dialog.manage_pool_id.trim().to_string();
        if pool_id.is_empty() { self.pool_action_failed("Select a managed pool first.".to_string()); return; }
        let config_path = self.prefs.config_path.clone();
        let extra_slots = self.pool_dialog.extra_capacity_slots;
        let fee = self.pool_dialog.manage_fee.trim().to_string();
        let (tx, rx) = mpsc::channel();
        self.pool_rx = Some(rx);
        self.pool_dialog.status = SendDialogStatus::Sending;
        self.pool_dialog.action = "capacity top-up".to_string();
        self.pool_dialog.message = "Creating pool capacity top-up transaction...".to_string();
        self.pool_dialog.txid.clear();
        thread::spawn(move || {
            match execute_gui_pool_topup(&config_path, &pool_id, extra_slots, &fee) {
                Ok(ev) => { let _ = tx.send(ev); }
                Err(err) => { let _ = tx.send(PoolGuiEvent::Failed(format!("{err:#}"))); }
            }
        });
    }

    fn start_pool_commission_dialog(&mut self) {
        let pool_id = self.pool_dialog.manage_pool_id.trim().to_string();
        if pool_id.is_empty() { self.pool_action_failed("Select a managed pool first.".to_string()); return; }
        let config_path = self.prefs.config_path.clone();
        let new_bps = self.pool_dialog.new_commission_bps.trim().to_string();
        let fee = self.pool_dialog.manage_fee.trim().to_string();
        let (tx, rx) = mpsc::channel();
        self.pool_rx = Some(rx);
        self.pool_dialog.status = SendDialogStatus::Sending;
        self.pool_dialog.action = "commission decrease".to_string();
        self.pool_dialog.message = "Creating pool commission decrease transaction...".to_string();
        self.pool_dialog.txid.clear();
        thread::spawn(move || {
            match execute_gui_pool_set_commission(&config_path, &pool_id, &new_bps, &fee) {
                Ok(ev) => { let _ = tx.send(ev); }
                Err(err) => { let _ = tx.send(PoolGuiEvent::Failed(format!("{err:#}"))); }
            }
        });
    }

    fn start_pool_rename_dialog(&mut self) {
        let pool_id = self.pool_dialog.manage_pool_id.trim().to_string();
        if pool_id.is_empty() { self.pool_action_failed("Select a managed pool first.".to_string()); return; }
        let config_path = self.prefs.config_path.clone();
        let new_name = self.pool_dialog.rename_name.trim().to_string();
        let fee = self.pool_dialog.manage_fee.trim().to_string();
        let (tx, rx) = mpsc::channel();
        self.pool_rx = Some(rx);
        self.pool_dialog.status = SendDialogStatus::Sending;
        self.pool_dialog.action = "rename".to_string();
        self.pool_dialog.message = "Creating pool rename transaction...".to_string();
        self.pool_dialog.txid.clear();
        thread::spawn(move || {
            match execute_gui_pool_rename(&config_path, &pool_id, &new_name, &fee) {
                Ok(ev) => { let _ = tx.send(ev); }
                Err(err) => { let _ = tx.send(PoolGuiEvent::Failed(format!("{err:#}"))); }
            }
        });
    }

    fn pool_action_failed(&mut self, message: String) {
        self.pool_dialog.status = SendDialogStatus::Failed;
        self.pool_dialog.message = message.clone();
        self.last_error = Some(message);
    }

    fn poll_pool_dialog(&mut self) {
        let mut event = None;
        if let Some(rx) = &self.pool_rx {
            match rx.try_recv() {
                Ok(ev) => event = Some(ev),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => event = Some(PoolGuiEvent::Failed("Pool worker disconnected.".to_string())),
            }
        }
        if let Some(ev) = event {
            self.pool_rx = None;
            match ev {
                PoolGuiEvent::Created { action, txid, pool_id, relayed_to_peers, local_mempooltx, message } => {
                    self.pool_dialog.status = SendDialogStatus::Pending;
                    self.pool_dialog.action = action;
                    self.pool_dialog.txid = txid.clone();
                    self.pool_dialog.selected_pool_id = pool_id.clone();
                    self.pool_dialog.join_pool_id = pool_id.clone();
                    self.pool_dialog.manage_pool_id = pool_id;
                    self.pool_dialog.relayed_to_peers = relayed_to_peers;
                    self.pool_dialog.local_mempooltx = local_mempooltx;
                    self.pool_dialog.message = message;
                    self.status_line = "Pool transaction/share pending confirmation.".to_string();
                    self.start_background_snapshot_refresh();
                }
                PoolGuiEvent::Failed(err) => {
                    self.pool_dialog.status = SendDialogStatus::Failed;
                    self.pool_dialog.message = err.clone();
                    self.last_error = Some(format!("Pool action failed: {err}"));
                }
            }
        }
        if self.pool_dialog.status == SendDialogStatus::Pending
            && !self.pool_dialog.txid.is_empty()
            && self.last_send_status_poll.elapsed() >= Duration::from_secs(5)
        {
            self.last_send_status_poll = ElapsedTimer::now();
            self.start_tx_status_check(self.pool_dialog.txid.clone());
        }
    }


    fn poll_library_state(&mut self) {
        let polled = self.library_state_rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(Ok(state))) => {
                self.library_state_in_flight = false;
                self.library_state_rx = None;
                self.library_state_cache = Some(state);
                self.library_state_last_loaded = Some(Instant::now());
                self.library_state_error = None;
            }
            Some(Ok(Err(err))) => {
                self.library_state_in_flight = false;
                self.library_state_rx = None;
                self.library_state_error = Some(err);
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.library_state_in_flight = false;
                self.library_state_rx = None;
                self.library_state_error = Some("Library loader disconnected.".to_string());
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }
    }

    fn request_library_state_refresh(&mut self, ctx: &egui::Context, force: bool) {
        if self.library_state_in_flight { return; }
        if !force {
            if let Some(loaded) = self.library_state_last_loaded {
                if loaded.elapsed() < Duration::from_secs(20) { return; }
            }
            if self.library_state_cache.is_some() && self.library_state_error.is_none() { return; }
        }
        let config_path = self.prefs.config_path.clone();
        let repaint = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.library_state_rx = Some(rx);
        self.library_state_in_flight = true;
        self.library_state_last_started = ElapsedTimer::now();
        self.library_state_error = None;
        thread::spawn(move || {
            let result = library_state_for_gui(&config_path).map_err(|err| format!("{err:#}"));
            let _ = tx.send(result);
            repaint.request_repaint();
        });
    }

    fn start_pool_mining(&mut self, pool_id: String) {
        let miner_address = if !self.pool_dialog.miner_address.trim().is_empty() {
            self.pool_dialog.miner_address.trim().to_string()
        } else if !self.prefs.payout_address.trim().is_empty() {
            self.prefs.payout_address.trim().to_string()
        } else { self.snapshot.default_address.clone() };
        self.start_pool_mining_with_address(pool_id, miner_address);
    }

    fn start_pool_mining_with_address(&mut self, pool_id: String, miner_address: String) {
        if self.update_dialog.status == UpdateStatus::Ready || self.update_dialog.status == UpdateStatus::Installing {
            self.last_error = Some("A newer QUB Core version is pending. Install the update before mining again.".to_string());
            return;
        }
        if self.miner.is_some() { return; }
        if pool_id.trim().is_empty() { self.last_error = Some("Select a pool before starting pool mining.".to_string()); return; }
        let requested_mode = MinerRunMode::Pool {
            pool_id: pool_id.trim().to_string(),
            miner_address: miner_address.clone(),
        };
        self.remember_pool_for_user(&pool_id);
        self.desired_pool_mining_pool_id = pool_id.trim().to_string();
        self.manual_stop_requested = false;
        self.auto_restart_mining_at = None;
        self.mining_restart_plan = None;
        if miner_address.trim().is_empty() {
            self.mining_intent = None;
            self.last_error = Some("Create/import a local wallet key or set a miner address before pool mining.".to_string());
            return;
        }
        self.mining_intent = Some(requested_mode.clone());
        self.mining_plan_rejected_generation = None;
        self.update_runtime_identity();
        self.set_mining_phase(MiningPhase::Preparing);
        if let Err(message) = self.ensure_network_ready_to_mine() {
            self.last_error = Some(message);
            self.status_line = "Pool mining blocked until P2P is connected.".to_string();
            self.set_mining_phase(MiningPhase::Off);
            self.mining_intent = None;
            return;
        }
        let config_path = self.prefs.config_path.clone();
        if hf127_unrestricted_mining_requested(&self.prefs)
            && !self.prefs.confirm_unrestricted_mining_risk
        {
            self.last_error = Some(
                "High-power mining requires the red hardware-risk confirmation in Mining controls."
                    .to_string(),
            );
            self.status_line = "Mining blocked until high-power risk is confirmed.".to_string();
            self.set_mining_phase(MiningPhase::Off);
            self.mining_intent = None;
            return;
        }
        let cpu_percent = self.prefs.cpu_percent.clamp(1, 100);
        let gpu_percent = self.prefs.gpu_percent.clamp(0, 100);
        let cpu_worker_override = self.prefs.cpu_worker_override;
        let gpu_work_items_override = self.prefs.gpu_work_items_override;
        let gpu_device_selector = self.normalized_gpu_device_selector();
        self.hash_rate_hps = 0.0;
        self.gpu_hash_rate_hps = 0.0;
        self.total_hashes = 0;
        self.gpu_total_hashes = 0;
        self.gpu_workers = 0;
        self.gpu_device.clear();
        self.gpu_device_rates.clear();
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let generation = self.next_miner_generation;
        self.next_miner_generation = self.next_miner_generation.saturating_add(1);
        let pool_for_thread = pool_id.trim().to_string();
        let pool_for_status = pool_for_thread.clone();
        let join = match thread::Builder::new()
            .name("qub-pool-controller".to_string())
            .spawn(move || {
                run_pool_miner(
                    config_path,
                    pool_for_thread,
                    miner_address,
                    cpu_percent,
                    gpu_percent,
                    cpu_worker_override,
                    gpu_work_items_override,
                    gpu_device_selector,
                    tx,
                    thread_stop,
                )
            })
        {
            Ok(join) => join,
            Err(err) => {
                self.set_mining_phase(MiningPhase::Off);
                self.desired_pool_mining_pool_id.clear();
                self.mining_intent = None;
                self.last_error = Some(format!("Could not start the pool mining controller: {err}"));
                self.status_line = "Pool mining did not start; the operating system refused the controller thread.".to_string();
                return;
            }
        };
        self.pool_mining_pool_id = pool_for_status.clone();
        self.miner = Some(MinerHandle {
            stop,
            rx,
            join: Some(join),
            generation,
            mode: requested_mode,
            cancellation_requested: false,
            exit_reason: None,
        });
        self.status_line = format!("Pool miner starting for {}: running fork-safety sync, submitting one current-parent share, then preparing a liveness-safe candidate...", shorten_hash(&pool_for_status));
        self.last_success = None;
        self.last_error = None;
    }


    fn ui_icon(&self, ui: &mut egui::Ui, name: &str, size: f32) {
        if let Some(texture) = self.icons.get(name, ui.visuals().dark_mode) {
            let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(size, size));
            ui.add(egui::Image::from_texture(sized));
        }
    }

    fn ui_heading_icon(&self, ui: &mut egui::Ui, icon: &str, text: &str) {
        ui.horizontal(|ui| {
            self.ui_icon(ui, icon, 22.0);
            ui.heading(text);
        });
    }

    fn ui_icon_label(&self, ui: &mut egui::Ui, icon: &str, text: impl Into<String>) {
        ui.horizontal(|ui| {
            self.ui_icon(ui, icon, 16.0);
            ui.label(text.into());
        });
    }

    fn ui_weak_icon_label(&self, ui: &mut egui::Ui, icon: &str, text: impl Into<String>) {
        ui.horizontal(|ui| {
            self.ui_icon(ui, icon, 15.0);
            ui.label(egui::RichText::new(text.into()).weak());
        });
    }

    fn ui_icon_button(&self, ui: &mut egui::Ui, icon: &str, text: &str) -> egui::Response {
        if let Some(texture) = self.icons.get(icon, ui.visuals().dark_mode) {
            let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(16.0, 16.0));
            ui.add(egui::Button::image_and_text(egui::Image::from_texture(sized), text))
        } else {
            ui.button(text)
        }
    }

    fn ui_icon_button_sized(&self, ui: &mut egui::Ui, icon: &str, text: &str, size: f32) -> egui::Response {
        if let Some(texture) = self.icons.get(icon, ui.visuals().dark_mode) {
            let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(size, size));
            ui.add(egui::Button::image_and_text(egui::Image::from_texture(sized), text))
        } else {
            ui.button(text)
        }
    }

    fn ui_info_tip(&self, ui: &mut egui::Ui, text: &'static str) {
        if let Some(texture) = self.icons.get("i", ui.visuals().dark_mode) {
            let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(13.0, 13.0));
            ui.add(egui::Image::from_texture(sized)).on_hover_text(text);
        } else {
            ui.label(egui::RichText::new("i").weak()).on_hover_text(text);
        }
    }

    fn ui_icon_button_enabled(&self, ui: &mut egui::Ui, enabled: bool, icon: &str, text: &str) -> egui::Response {
        if let Some(texture) = self.icons.get(icon, ui.visuals().dark_mode) {
            let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(16.0, 16.0));
            ui.add_enabled(enabled, egui::Button::image_and_text(egui::Image::from_texture(sized), text))
        } else {
            ui.add_enabled(enabled, egui::Button::new(text))
        }
    }

    fn ui_icon_only_button_enabled(&self, ui: &mut egui::Ui, enabled: bool, icon: &str, tooltip: &str) -> egui::Response {
        let response = if let Some(texture) = self.icons.get(icon, ui.visuals().dark_mode) {
            let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(18.0, 18.0));
            ui.add_enabled(enabled, egui::Button::image_and_text(egui::Image::from_texture(sized), "").min_size(egui::vec2(34.0, 30.0)))
        } else {
            let fallback = tooltip.chars().next().unwrap_or('?').to_string();
            ui.add_enabled(enabled, egui::Button::new(fallback).min_size(egui::vec2(34.0, 30.0)))
        };
        response.on_hover_text(tooltip)
    }


    fn ui_explorer_url_button(&self, ui: &mut egui::Ui, url: &str, tooltip: &str) -> egui::Response {
        // HF118: compact square explorer button. The icon is no longer circular,
        // uses only light corner rounding, and almost fills the button while
        // staying centered in the same footprint everywhere in the GUI.
        let old_padding = ui.spacing().button_padding;
        ui.spacing_mut().button_padding = egui::vec2(1.5, 1.5);
        let response = if let Some(texture) = self.icons.get("qub-explorer", ui.visuals().dark_mode) {
            let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(27.0, 27.0));
            ui.add_sized(
                [31.0, 31.0],
                egui::Button::image_and_text(egui::Image::from_texture(sized).corner_radius(4), "").min_size(egui::vec2(31.0, 31.0)),
            )
        } else {
            ui.add_sized([31.0, 31.0], egui::Button::new("↗").min_size(egui::vec2(31.0, 31.0)))
        };
        ui.spacing_mut().button_padding = old_padding;
        let clicked = response.clicked();
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tooltip);
        if clicked { let _ = webbrowser::open(url); }
        response
    }

    fn ui_explorer_route_button(&self, ui: &mut egui::Ui, route: &str, tooltip: &str) -> egui::Response {
        let url = qub_explorer_route_url(route);
        self.ui_explorer_url_button(ui, &url, tooltip)
    }

    fn ui_explorer_entity_button(&self, ui: &mut egui::Ui, kind: &str, id: &str, tooltip: &str) -> egui::Response {
        let url = qub_explorer_entity_url(kind, id);
        self.ui_explorer_url_button(ui, &url, tooltip)
    }

    fn ui_tall_icon_button(&self, ui: &mut egui::Ui, icon: &str, fallback: &str, tooltip: &str, height: f32) -> egui::Response {
        let response = if let Some(texture) = self.icons.get(icon, ui.visuals().dark_mode) {
            let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(20.0, height.min(54.0)));
            ui.add_sized([28.0, height.min(62.0)], egui::Button::image_and_text(egui::Image::from_texture(sized), ""))
        } else {
            ui.add_sized([28.0, height.min(62.0)], egui::Button::new(fallback))
        };
        response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tooltip)
    }

    fn ui_icon_selectable_button(&self, ui: &mut egui::Ui, selected: bool, icon: &str, text: &str) -> egui::Response {
        if let Some(texture) = self.icons.get(icon, ui.visuals().dark_mode) {
            let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(16.0, 16.0));
            ui.add(egui::Button::image_and_text(egui::Image::from_texture(sized), text).selected(selected))
        } else {
            ui.add(egui::Button::new(text).selected(selected))
        }
    }

    fn metric_icon(&self, ui: &mut egui::Ui, icon: &str, label: &str, value: impl Into<String>) {
        self.ui_weak_icon_label(ui, icon, label);
        ui.label(egui::RichText::new(value.into()).strong());
        ui.end_row();
    }

    fn metric_info(&self, ui: &mut egui::Ui, icon: &str, label: &'static str, value: impl Into<String>, tip: &'static str) {
        ui.horizontal(|ui| {
            self.ui_icon(ui, icon, 15.0);
            ui.label(egui::RichText::new(self.tr(label, label)).weak());
            self.ui_info_tip(ui, tip);
        });
        ui.label(egui::RichText::new(value.into()).strong());
        ui.end_row();
    }

    fn ui_central_section_header(ui: &mut egui::Ui, title: &str, summary: impl Into<String>, expanded: &mut bool) {
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let arrow = if *expanded { "v" } else { ">" };
                if ui.button(arrow).on_hover_text("Collapse / expand section").clicked() { *expanded = !*expanded; }
                ui.label(egui::RichText::new(title).size(18.0).strong());
                ui.separator();
                ui.label(egui::RichText::new(summary.into()).weak());
            });
        });
    }

    fn metric_qub_jin(&self, ui: &mut egui::Ui, icon: &str, label: &str, qub_value: &str) {
        self.ui_weak_icon_label(ui, icon, label);
        ui.horizontal(|ui| {
            self.ui_icon(ui, "qub", 16.0);
            ui.label(egui::RichText::new(format!("{qub_value} QUB")).strong());
            ui.separator();
            self.ui_icon(ui, "jin", 16.0);
            ui.label(egui::RichText::new(format!("{} JIN", self.snapshot.jin_total)).strong());
        });
        ui.end_row();
    }


    fn qr_texture_for_address(&mut self, ctx: &egui::Context, address: &str) -> Option<egui::TextureHandle> {
        let address = address.trim();
        if address.is_empty() { return None; }
        if self.qr_cache_address == address {
            return self.qr_cache_texture.clone();
        }
        let Ok(code) = QrCode::new(address.as_bytes()) else { return None; };
        let modules = code.to_colors();
        let width = code.width();
        let border = 4usize;
        let scale = 5usize;
        let pixels_w = (width + border * 2) * scale;
        let mut image = egui::ColorImage::new([pixels_w, pixels_w], vec![egui::Color32::WHITE; pixels_w * pixels_w]);
        for y in 0..width {
            for x in 0..width {
                let idx = y * width + x;
                let color = if modules.get(idx) == Some(&QrColor::Dark) { egui::Color32::BLACK } else { egui::Color32::WHITE };
                for yy in 0..scale {
                    for xx in 0..scale {
                        let px = (x + border) * scale + xx;
                        let py = (y + border) * scale + yy;
                        image.pixels[py * pixels_w + px] = color;
                    }
                }
            }
        }
        let tex = ctx.load_texture(format!("qr-address-{}", stable_hash64(address)), image, egui::TextureOptions::NEAREST);
        self.qr_cache_address = address.to_string();
        self.qr_cache_texture = Some(tex.clone());
        Some(tex)
    }

    fn ui_address_qr_hover(&mut self, ctx: &egui::Context, address: &str) {
        let Some(until) = self.qr_hover_until else { return; };
        if Instant::now() > until {
            self.qr_hover_until = None;
            self.qr_hover_address.clear();
            return;
        }
        let target = if !self.qr_hover_address.trim().is_empty() { self.qr_hover_address.trim().to_string() } else { address.trim().to_string() };
        if target.is_empty() { return; }
        if let Some(tex) = self.qr_texture_for_address(ctx, &target) {
            egui::Window::new("Address QR")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::LEFT_TOP, egui::vec2(390.0, 145.0))
                .show(ctx, |ui| {
                    let sized = egui::load::SizedTexture::new(tex.id(), egui::vec2(220.0, 220.0));
                    ui.add(egui::Image::from_texture(sized));
                    ui.monospace(shorten_hash(&target));
                    ui.small("QR encodes this public address only. Never share private keys.");
                });
        }
    }

    fn ui_qr_scan_window(&mut self, ctx: &egui::Context) {
        if !self.qr_scan_dialog_open { return; }
        let mut open = self.qr_scan_dialog_open;
        egui::Window::new("Scan recipient QR")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(460.0)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("QR camera scanner").strong());
                ui.small("Camera device selection is prepared here. Full live QR decoding is not enabled in this build; paste the scanned address into Recipient address if your camera app decodes it.");
                if self.qr_camera_devices.is_empty() {
                    ui.colored_label(egui::Color32::from_rgb(255, 170, 90), "No camera devices detected by Windows.");
                    if ui.button("Refresh cameras").clicked() { self.qr_camera_devices = detect_camera_devices(); self.qr_camera_selected = 0; }
                } else {
                    let current = self.qr_camera_devices.get(self.qr_camera_selected).cloned().unwrap_or_else(|| "Camera".to_string());
                    egui::ComboBox::from_label("Camera")
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            for (idx, name) in self.qr_camera_devices.iter().enumerate() {
                                ui.selectable_value(&mut self.qr_camera_selected, idx, name);
                            }
                        });
                    ui.horizontal(|ui| {
                        if self.ui_icon_button(ui, "qr-scan", "Open camera app").clicked() {
                            open_windows_camera_app();
                            self.qr_scan_message = "Camera app opened. Paste the decoded address into Recipient address.".to_string();
                        }
                        if ui.button("Refresh cameras").clicked() { self.qr_camera_devices = detect_camera_devices(); self.qr_camera_selected = 0; }
                    });
                }
                if !self.qr_scan_message.is_empty() { ui.small(&self.qr_scan_message); }
            });
        self.qr_scan_dialog_open = open;
    }

    fn ui_import_key_window(&mut self, ctx: &egui::Context) {
        if !self.import_key_dialog.open { return; }
        let mut open = self.import_key_dialog.open;
        let mut want_close = false;
        egui::Window::new("Import private key")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .show(ctx, |ui| {
                self.ui_icon_label(ui, "import-private-key", "Import private key");
                ui.small("Paste a 32-byte hex private key. Encrypt and unlock the QUB wallet in Wallet security first.");
                ui.add_space(8.0);
                ui.label("Label");
                ui.text_edit_singleline(&mut self.import_key_dialog.label);
                ui.label("secret_key_hex");
                secret_edit(ui,&mut self.import_key_dialog.secret_key_hex,500.0);
                ui.small("Do not import keys you use anywhere else. Create a fresh encrypted backup after importing.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if self.ui_icon_button(ui, "import-private-key", "Import").clicked() { self.import_private_key_from_dialog(); }
                    if ui.button("Close").clicked() { want_close = true; }
                });
                if !self.import_key_dialog.message.is_empty() {
                    if self.import_key_dialog.success { ui.colored_label(egui::Color32::from_rgb(66, 220, 120), &self.import_key_dialog.message); }
                    else { ui.colored_label(egui::Color32::from_rgb(255, 120, 120), &self.import_key_dialog.message); }
                }
            });
        if want_close { open = false; }
        if !open { self.import_key_dialog.secret_key_hex.zeroize(); }
        self.import_key_dialog.open = open;
    }

    fn ui_pools_window(&mut self, ctx: &egui::Context) {
        if !self.pool_dialog.open { return; }
        let mut open = self.pool_dialog.open;
        let mut want_close = false;
        egui::Window::new("Pools")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(1180.0)
            .default_height(620.0)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    self.ui_icon(ui, "pools", 20.0);
                    ui.label(egui::RichText::new("Browse / Join pools").strong());
                    ui.separator();
                    let pool_state = if self.pool_activation_ready() { "active".to_string() } else { format!("activates at #{}", self.snapshot.pools_activation_height) };
                    ui.small(format!("Network: {} | height #{} | pools {} | {} pool(s)", self.snapshot.network, self.snapshot.height, pool_state, self.snapshot.pools_count));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.ui_icon_button(ui, "create-pool", "Create pool").clicked() {
                            self.pool_dialog.create_open = true;
                        }
                        self.ui_explorer_route_button(ui, "pools", "Open pools in QUB Explorer");
                    });
                });
                if !self.pool_activation_ready() {
                    ui.colored_label(egui::Color32::from_rgb(255, 170, 90), format!("Pools are not active yet on this chain. Create/join/manage actions unlock at block #{}.", self.snapshot.pools_activation_height));
                }
                ui.small(format!("Protocol: pools.qub -> {}. Pool share window is fixed at 360 blocks; after switching pools, old confirmed shares age out naturally before new rewards are fully weighted.", self.snapshot.pools_protocol_address));
                ui.add_space(8.0);
                self.ui_pools_browse_section(ui);
                ui.add_space(10.0);
                self.ui_pool_action_status(ui);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Refresh").clicked() { self.start_wallet_sync(true); }
                    if ui.button("Close").clicked() { want_close = true; }
                });
            });
        if want_close { open = false; }
        self.pool_dialog.open = open;
    }

    fn ui_pools_browse_section(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Search");
            ui.text_edit_singleline(&mut self.pool_dialog.search);
            ui.checkbox(&mut self.pool_dialog.open_only, "Open only");
        });
        ui.add_space(6.0);
        let search = self.pool_dialog.search.trim().to_ascii_lowercase();
        let mut pools = self.snapshot.pools.clone();
        pools.sort_by(|a, b| a.commission_bps.cmp(&b.commission_bps).then(b.open_slots.cmp(&a.open_slots)).then(b.recent_shares.cmp(&a.recent_shares)));
        pools.retain(|p| {
            let matches_search = search.is_empty() || p.name.to_ascii_lowercase().contains(&search) || p.pool_id.to_ascii_lowercase().contains(&search) || p.manager_address.to_ascii_lowercase().contains(&search);
            let matches_open = !self.pool_dialog.open_only || p.open_slots > 0 || p.your_active;
            matches_search && matches_open
        });
        if pools.is_empty() {
            ui.small("No pools match the current filters yet.");
            return;
        }

        const POOL_NAME_W: f32 = 210.0;
        const POOL_ID_W: f32 = 132.0;
        const COMMISSION_W: f32 = 92.0;
        const MINERS_W: f32 = 78.0;
        const SHARES_W: f32 = 78.0;
        const YOU_W: f32 = 116.0;
        const MANAGER_W: f32 = 152.0;
        const PAID_W: f32 = 92.0;
        const ACTIONS_W: f32 = 154.0;
        const ROW_H: f32 = 30.0;

        let header_cell = |ui: &mut egui::Ui, w: f32, text: &str| {
            ui.add_sized([w, 22.0], egui::Label::new(egui::RichText::new(text).weak()));
        };

        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                header_cell(ui, POOL_NAME_W, "Pool");
                header_cell(ui, POOL_ID_W, "ID");
                header_cell(ui, COMMISSION_W, "Commission");
                header_cell(ui, MINERS_W, "Miners");
                header_cell(ui, SHARES_W, "Shares");
                header_cell(ui, YOU_W, "You");
                header_cell(ui, MANAGER_W, "Manager");
                header_cell(ui, PAID_W, "Paid");
                header_cell(ui, ACTIONS_W, "Actions");
            });
            ui.add_space(4.0);

            for pool in pools {
                let is_last = self.prefs.last_pool_id.trim() == pool.pool_id;
                let is_pool_mining = self
                    .miner
                    .as_ref()
                    .and_then(|miner| miner.mode.pool_id())
                    == Some(pool.pool_id.as_str());
                let fill = if is_pool_mining {
                    egui::Color32::from_rgba_unmultiplied(40, 92, 62, 150)
                } else if is_last {
                    egui::Color32::from_rgba_unmultiplied(54, 70, 92, 115)
                } else {
                    ui.visuals().faint_bg_color
                };
                egui::Frame::group(ui.style()).fill(fill).inner_margin(egui::Margin::same(7)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_sized([POOL_NAME_W, ROW_H], egui::Label::new(egui::RichText::new(&pool.name).strong()));
                        ui.add_sized([POOL_ID_W, ROW_H], egui::Label::new(egui::RichText::new(shorten_hash(&pool.pool_id)).monospace()));
                        ui.add_sized([COMMISSION_W, ROW_H], egui::Label::new(format!("{:.2}%", pool.commission_bps as f64 / 100.0)));
                        ui.add_sized([MINERS_W, ROW_H], egui::Label::new(format!("{} / {}", pool.active_miners, pool.capacity_slots)));
                        ui.add_sized([SHARES_W, ROW_H], egui::Label::new(pool.recent_shares.to_string()));
                        let you = if pool.your_active { format!("active: {}", pool.your_shares) } else if is_last { "selected".to_string() } else { "-".to_string() };
                        ui.add_sized([YOU_W, ROW_H], egui::Label::new(you));
                        ui.add_sized([MANAGER_W, ROW_H], egui::Label::new(egui::RichText::new(shorten_hash(&pool.manager_address)).monospace()));
                        ui.add_sized([PAID_W, ROW_H], egui::Label::new(format!("{} QUB", pool.total_paid_qub)));
                        ui.allocate_ui_with_layout(egui::vec2(ACTIONS_W, ROW_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            self.ui_explorer_entity_button(ui, "pool", &pool.pool_id, "Open pool in QUB Explorer");
                            if is_pool_mining {
                                if self.ui_icon_button_enabled(ui, true, "stop-mining", "Stop").clicked() { self.stop_mining(); }
                            } else {
                                let can_mine = self.pool_activation_ready() && self.snapshot.wallet_keys > 0 && self.miner.is_none() && (pool.open_slots > 0 || pool.your_active || is_last);
                                let icon = if is_last { "start-mining" } else { "join-pool" };
                                if self.ui_icon_button_enabled(ui, can_mine, icon, "Mine").clicked() {
                                    self.select_pool_for_gui(&pool);
                                    self.start_pool_mining(pool.pool_id.clone());
                                }
                            }
                            ui.menu_button("More", |ui| {
                                let can_join = self.pool_activation_ready() && self.snapshot.wallet_keys > 0 && (pool.open_slots > 0 || pool.your_active || is_last);
                                if ui.add_enabled(can_join, egui::Button::new("Join")).clicked() {
                                    self.select_pool_for_gui(&pool);
                                    self.pool_dialog.join_pool_id = pool.pool_id.clone();
                                    self.start_pool_join_dialog(false);
                                    ui.close();
                                }
                                if ui.add_enabled(pool.is_manager, egui::Button::new("Manage")).clicked() {
                                    self.select_pool_for_gui(&pool);
                                    self.pool_dialog.manage_open = true;
                                    ui.close();
                                }
                            });
                        });
                    });
                });
                ui.add_space(5.0);
            }
        });
    }

    fn ui_pool_create_window(&mut self, ctx: &egui::Context) {
        if !self.pool_dialog.create_open { return; }
        let mut open = self.pool_dialog.create_open;
        let mut want_close = false;
        egui::Window::new("Create pool")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(620.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| { self.ui_icon(ui, "create-pool", 20.0); ui.label(egui::RichText::new("Create deterministic non-custodial pool").strong()); });
                ui.small("Pool creation is a permanent on-chain action. The payment is non-refundable and split 50/50 between pools.qub and the miner who confirms the transaction.");
                ui.small("Pool names are not unique. Users should verify the Pool ID. Commission can only decrease later; capacity can only increase.");
                ui.add_space(8.0);
                self.ui_pools_create_section(ui);
                ui.add_space(8.0);
                self.ui_pool_action_status(ui);
                ui.horizontal(|ui| { if ui.button("Close").clicked() { want_close = true; } });
            });
        if want_close { open = false; }
        self.pool_dialog.create_open = open;
    }

    fn ui_pool_manage_window(&mut self, ctx: &egui::Context) {
        if !self.pool_dialog.manage_open { return; }
        let mut open = self.pool_dialog.manage_open;
        let mut want_close = false;
        egui::Window::new("Manage pool")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(660.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| { self.ui_icon(ui, "pool-capacity", 20.0); ui.label(egui::RichText::new("Manage your pool").strong()); });
                ui.small("Manager actions are signed locally and confirmed on-chain. Rename is visible after confirmation. Commission can only decrease; capacity top-up can only increase capacity.");
                ui.small("The PPLNS share window is fixed at 360 blocks. Miners who switch pools do not instantly transfer old share weight; it ages out deterministically.");
                ui.add_space(8.0);
                self.ui_pools_manage_section(ui);
                ui.add_space(8.0);
                self.ui_pool_action_status(ui);
                ui.horizontal(|ui| { if ui.button("Close").clicked() { want_close = true; } });
            });
        if want_close { open = false; }
        self.pool_dialog.manage_open = open;
    }

    fn ui_pools_create_section(&mut self, ui: &mut egui::Ui) {
        let locked = matches!(self.pool_dialog.status, SendDialogStatus::Sending | SendDialogStatus::Pending);
        ui.small("Pool names are not unique. The pool ID is the real identity. Emoji are allowed; invisible/control/bidi characters are rejected by the protocol.");
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label("Name");
                ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.pool_dialog.create_name).desired_width(260.0));
            });
            ui.vertical(|ui| {
                ui.label("Commission bps");
                ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.pool_dialog.create_commission_bps).desired_width(110.0));
                ui.small("500 = 5.00%, max 2000");
            });
            ui.vertical(|ui| {
                ui.label("Capacity slots");
                ui.add_enabled_ui(!locked, |ui| { ui.add(egui::DragValue::new(&mut self.pool_dialog.create_capacity_slots).range(8..=128).speed(8)); });
                ui.small("8-slot steps");
            });
            ui.vertical(|ui| {
                ui.label("Fee QUB");
                ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.pool_dialog.create_fee).desired_width(110.0));
            });
        });
        if self.pool_dialog.create_price_preview.is_empty() || self.pool_dialog.create_price_capacity_slots != self.pool_dialog.create_capacity_slots {
            self.pool_dialog.create_price_capacity_slots = self.pool_dialog.create_capacity_slots;
            self.pool_dialog.create_price_preview = pool_create_price_preview(&self.prefs.config_path, self.pool_dialog.create_capacity_slots);
        }
        ui.small(&self.pool_dialog.create_price_preview);
        ui.small("Non-refundable split: 50% to pools.qub protocol address, 50% to the miner as block fee. Commission can only decrease later.");
        let can_create = self.pool_activation_ready() && self.snapshot.wallet_keys > 0 && !locked;
        if self.ui_icon_button_enabled(ui, can_create, "create-pool", "Create pool").clicked() {
            self.start_pool_create_dialog();
        }
        if self.snapshot.wallet_keys == 0 { ui.colored_label(egui::Color32::from_rgb(255, 170, 90), "Create pool requires a local wallet key with spendable QUB."); }
    }

    fn ui_pools_manage_section(&mut self, ui: &mut egui::Ui) {
        let managed = self.snapshot.pools.iter().filter(|p| p.is_manager).cloned().collect::<Vec<_>>();
        if managed.is_empty() {
            ui.small("No pool managed by a local wallet key was found. Import the manager key or create a pool first.");
            return;
        }
        let selected = managed.iter().find(|p| p.pool_id == self.pool_dialog.manage_pool_id).cloned().or_else(|| managed.first().cloned());
        let Some(pool) = selected else { return; };
        if self.pool_dialog.manage_pool_id.is_empty() { self.select_pool_for_gui(&pool); }
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Attached pool:").weak());
            ui.label(egui::RichText::new(&pool.name).strong());
            ui.monospace(shorten_hash(&pool.pool_id));
            self.ui_explorer_entity_button(ui, "pool", &pool.pool_id, "Open managed pool in QUB Explorer");
        });
        ui.small(format!("Current: commission {:.2}% | capacity {} | active {} | open {}", pool.commission_bps as f64 / 100.0, pool.capacity_slots, pool.active_miners, pool.open_slots));
        let locked = matches!(self.pool_dialog.status, SendDialogStatus::Sending | SendDialogStatus::Pending);
        ui.separator();
        ui.label("Edit pool name");
        ui.horizontal(|ui| {
            ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.pool_dialog.rename_name).desired_width(320.0));
            let can_rename = self.pool_activation_ready() && !locked && !self.pool_dialog.rename_name.trim().is_empty();
            if ui.add_enabled(can_rename, egui::Button::new("Submit rename")).clicked() { self.start_pool_rename_dialog(); }
        });
        ui.label("Decrease commission");
        ui.horizontal(|ui| {
            ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.pool_dialog.new_commission_bps).desired_width(110.0));
            let parsed = self.pool_dialog.new_commission_bps.trim().parse::<u16>().ok();
            let can_decrease = self.pool_activation_ready() && !locked && parsed.map(|bps| bps <= pool.commission_bps).unwrap_or(false);
            if ui.add_enabled(can_decrease, egui::Button::new("Decrease commission")).clicked() { self.start_pool_commission_dialog(); }
        });
        ui.small("Commission cannot increase. The button is disabled unless the new bps is <= current bps.");
        ui.label("Pay extra for capacity increase");
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!locked, |ui| { ui.add(egui::DragValue::new(&mut self.pool_dialog.extra_capacity_slots).range(8..=128).speed(8)); });
            ui.label(pool_topup_price_preview(&self.prefs.config_path, self.pool_dialog.extra_capacity_slots));
            let can_topup = self.pool_activation_ready() && !locked && pool.capacity_slots.saturating_add(self.pool_dialog.extra_capacity_slots) <= 128;
            if ui.add_enabled(can_topup, egui::Button::new("Pay capacity top-up")).clicked() { self.start_pool_topup_dialog(); }
        });
        ui.horizontal(|ui| {
            ui.label("Action fee QUB");
            ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.pool_dialog.manage_fee).desired_width(120.0));
        });
    }

    fn ui_pools_mining_section(&mut self, ui: &mut egui::Ui) {
        let selected = self.selected_pool().cloned();
        if selected.is_none() {
            ui.small("Select a pool in Browse first.");
        }
        if let Some(pool) = selected {
            ui.small(format!("Selected pool: {} ({})", pool.name, shorten_hash(&pool.pool_id)));
            ui.small(format!("Your confirmed shares in window: {} | active: {}", pool.your_shares, if pool.your_active { "yes" } else { "no" }));
        }
        ui.horizontal(|ui| {
            ui.label("Miner address");
            ui.text_edit_singleline(&mut self.pool_dialog.miner_address);
        });
        ui.small("Join submits a zero-fee PoW-gated share. HF128 can confirm and deterministically pay the first pending share in a markerless compatibility block; subsequent blocks use ordinary consensus-marked PPLNS.");
        ui.horizontal_wrapped(|ui| {
            let can_join = self.pool_activation_ready() && self.snapshot.wallet_keys > 0 && !self.pool_dialog.selected_pool_id.trim().is_empty();
            if self.ui_icon_button_enabled(ui, can_join, "join-pool", "Join / submit share").clicked() {
                self.pool_dialog.join_pool_id = self.pool_dialog.selected_pool_id.clone();
                self.start_pool_join_dialog(false);
            }
            let can_start = can_join && self.miner.is_none();
            if self.ui_icon_button_enabled(ui, can_start, "start-mining", "Start pool mining").clicked() {
                self.start_pool_mining(self.pool_dialog.selected_pool_id.clone());
            }
            if self.miner.is_some() {
                if self.ui_icon_button(ui, "stop-mining", "Stop mining").clicked() { self.stop_mining(); }
            }
        });
        if let Some(pool_id) = self.miner.as_ref().and_then(|miner| miner.mode.pool_id()) {
            ui.colored_label(egui::Color32::from_rgb(66, 220, 120), format!("Currently pool mining {}", shorten_hash(pool_id)));
        }
        if self.snapshot.wallet_keys == 0 {
            ui.colored_label(egui::Color32::from_rgb(255, 170, 90), "Pool join/mining is disabled because this Core has no local private key.");
        }
    }

    fn ui_pool_action_status(&mut self, ui: &mut egui::Ui) {
        match self.pool_dialog.status {
            SendDialogStatus::Editing => {
                if !self.pool_dialog.message.is_empty() { ui.label(&self.pool_dialog.message); }
            }
            SendDialogStatus::Sending => { ui.spinner(); ui.label(&self.pool_dialog.message); }
            SendDialogStatus::Pending => {
                ui.spinner();
                ui.label(egui::RichText::new(format!("Pool {} pending", self.pool_dialog.action)).strong());
                ui.horizontal(|ui| {
                    ui.monospace(&self.pool_dialog.txid);
                    self.ui_explorer_entity_button(ui, "tx", &self.pool_dialog.txid, "Open pending pool transaction in QUB Explorer");
                });
                ui.label(&self.pool_dialog.message);
            }
            SendDialogStatus::Failed => {
                ui.horizontal(|ui| { self.ui_icon(ui, "failed", 18.0); ui.colored_label(egui::Color32::from_rgb(255,105,105), "Pool action failed"); });
                ui.label(&self.pool_dialog.message);
                if ui.button("Reset pool action").clicked() { self.pool_dialog.status = SendDialogStatus::Editing; self.pool_dialog.message.clear(); self.pool_dialog.txid.clear(); }
            }
            SendDialogStatus::Confirmed => {
                ui.horizontal(|ui| { self.ui_icon(ui, "success", 18.0); ui.colored_label(egui::Color32::from_rgb(66,220,120), "Confirmed"); });
                ui.horizontal(|ui| {
                    ui.monospace(&self.pool_dialog.txid);
                    self.ui_explorer_entity_button(ui, "tx", &self.pool_dialog.txid, "Open confirmed pool transaction in QUB Explorer");
                });
                ui.label(&self.pool_dialog.message);
                if ui.button("New pool action").clicked() { self.pool_dialog.status = SendDialogStatus::Editing; self.pool_dialog.message.clear(); self.pool_dialog.txid.clear(); }
            }
        }
    }


    fn ui_qub_jin_window(&mut self, ctx: &egui::Context) {
        if !self.qub_jin_dialog.open { return; }
        self.request_qub_jin_preview();
        let mut open = self.qub_jin_dialog.open;
        let mut want_close = false;
        let mut switch_mode: Option<QubJinMode> = None;
        let mode = self.qub_jin_dialog.mode;
        let locked = matches!(self.qub_jin_dialog.status, SendDialogStatus::Sending | SendDialogStatus::Pending | SendDialogStatus::Confirmed);
        egui::Window::new(mode.title())
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(620.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    self.ui_icon(ui, mode.icon(), 22.0);
                    ui.label(egui::RichText::new(mode.title()).strong());
                    self.ui_explorer_route_button(ui, "assets/jin", "Open JIN asset view in QUB Explorer");
                    self.ui_explorer_route_button(ui, "assets/qub", "Open QUB asset view in QUB Explorer");
                    self.ui_explorer_route_button(ui, "activity", "Open global activity in QUB Explorer");
                });
                ui.small("HF119 keeps the already-active HF116 QUB/JIN mechanics enabled with non-blocking previews, worker-thread signing, wallet-pending-txs.json recovery, and exact rebroadcast until confirmation.");
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Local height #{}", self.snapshot.height));
                    ui.separator();
                    ui.label(format!("Activation #{}", self.snapshot.qub_jin_infusion_activation_height));
                    ui.separator();
                    if self.snapshot.qub_jin_infusion_active {
                        ui.colored_label(egui::Color32::from_rgb(80, 220, 130), "Active on mainnet");
                    } else {
                        ui.colored_label(egui::Color32::from_rgb(255, 170, 90), "Not active yet");
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.small(format!("Active JIN inside QUB: {}", self.snapshot.active_jin_infused_into_qub));
                    ui.separator();
                    ui.small(format!("Per QUB: {}", self.snapshot.jin_per_qub_infusion));
                    ui.separator();
                    ui.small(format!("True max QUB: {}", self.snapshot.true_max_qub_supply));
                });
                ui.add_space(8.0);

                ui.horizontal_wrapped(|ui| {
                    if self.ui_icon_selectable_button(ui, mode == QubJinMode::Infuse, "infuse", "Infuse JIN").clicked() && !locked {
                        switch_mode = Some(QubJinMode::Infuse);
                    }
                    if self.ui_icon_selectable_button(ui, mode == QubJinMode::Melt, "melt", "Melt QUB").clicked() && !locked {
                        switch_mode = Some(QubJinMode::Melt);
                    }
                });
                ui.separator();

                match self.qub_jin_dialog.status {
                    SendDialogStatus::Editing | SendDialogStatus::Failed => {
                        if self.qub_jin_dialog.status == SendDialogStatus::Failed && !self.qub_jin_dialog.message.is_empty() {
                            ui.colored_label(egui::Color32::from_rgb(255, 105, 105), &self.qub_jin_dialog.message);
                            ui.add_space(6.0);
                        }
                        match mode {
                            QubJinMode::Infuse => {
                                ui.label("Amount of native JIN Coin to infuse into QUB");
                                ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.qub_jin_dialog.amount).hint_text("e.g. 0.0021 or 1"));
                                ui.small("The amount must be a valid exact consensus step so every current true QUB atom receives the same additional JIN backing.");
                            }
                            QubJinMode::Melt => {
                                ui.label("Amount of QUB to melt permanently");
                                ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.qub_jin_dialog.amount).hint_text("e.g. 1"));
                                ui.label("Minimum JIN payout / slippage guard");
                                ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.qub_jin_dialog.min_jin).hint_text("0 or expected JIN amount"));
                                ui.small("Melt burns QUB from true max supply and releases the current proportional native JIN Coin backing. Set minimum JIN to protect against stale local preview.");
                            }
                        }
                        ui.add_space(6.0);
                        ui.label("Extra QUB miner fee");
                        ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.qub_jin_dialog.fee).hint_text("0.00001"));
                        ui.add_space(8.0);
                        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                            ui.horizontal(|ui| { self.ui_icon(ui, "i", 16.0); ui.label(egui::RichText::new("Preview / safety checks").strong()); });
                            if self.qub_jin_dialog.preview_lines.is_empty() {
                                ui.small("Enter an amount to calculate the on-chain preview.");
                            } else {
                                for line in &self.qub_jin_dialog.preview_lines { ui.small(line); }
                            }
                        });
                        ui.add_space(8.0);
                        let can_submit = self.snapshot.wallet_keys > 0 && self.snapshot.qub_jin_infusion_active && self.qub_jin_dialog.status != SendDialogStatus::Sending;
                        if self.ui_icon_button_enabled(ui, can_submit, mode.icon(), mode.action_label()).clicked() {
                            self.start_qub_jin_dialog();
                        }
                        if ui.button("Close").clicked() { want_close = true; }
                        if !self.snapshot.qub_jin_infusion_active {
                            ui.small(format!("Disabled until block #{} on mainnet.", self.snapshot.qub_jin_infusion_activation_height));
                        }
                    }
                    SendDialogStatus::Sending => {
                        ui.horizontal(|ui| { ui.spinner(); ui.label(&self.qub_jin_dialog.message); });
                    }
                    SendDialogStatus::Pending => {
                        ui.horizontal(|ui| { self.ui_icon(ui, mode.icon(), 18.0); ui.label(egui::RichText::new(format!("{} pending", mode.pending_label())).strong()); });
                        ui.label(&self.qub_jin_dialog.message);
                        ui.horizontal(|ui| {
                            ui.monospace(shorten_hash(&self.qub_jin_dialog.txid));
                            self.ui_explorer_entity_button(ui, "tx", &self.qub_jin_dialog.txid, "Open pending QUB/JIN transaction in QUB Explorer");
                        });
                        ui.small(format!("Local mempool txs: {} | Acknowledged peers: {}", self.qub_jin_dialog.local_mempooltx, self.qub_jin_dialog.relayed_to_peers));
                        if ui.button("Keep open / refresh status").clicked() {
                            self.last_send_status_poll = ElapsedTimer::with_elapsed(Duration::from_secs(10));
                        }
                    }
                    SendDialogStatus::Confirmed => {
                        ui.horizontal(|ui| { self.ui_icon(ui, "success", 18.0); ui.colored_label(egui::Color32::from_rgb(80, 220, 130), format!("{} confirmed", mode.pending_label())); });
                        ui.label(&self.qub_jin_dialog.message);
                        self.ui_explorer_entity_button(ui, "tx", &self.qub_jin_dialog.txid, "Open confirmed QUB/JIN transaction in QUB Explorer");
                        ui.horizontal(|ui| {
                            if ui.button("New action").clicked() {
                                self.qub_jin_dialog.status = SendDialogStatus::Editing;
                                self.qub_jin_dialog.txid.clear();
                                self.qub_jin_dialog.message.clear();
                                self.qub_jin_dialog.preview_key.clear();
                            }
                            if ui.button("Close").clicked() { want_close = true; }
                        });
                    }
                }
            });
        if let Some(mode) = switch_mode { self.open_qub_jin_dialog(mode); }
        if want_close { open = false; }
        self.qub_jin_dialog.open = open;
    }

    fn ui_buy_jin_window(&mut self, ctx: &egui::Context) {
        if !self.buy_jin_dialog.open { return; }
        // Refresh on every observed local tip/config change, including reorgs.
        // The request remembers its key, so an error does not create a retry loop.
        self.request_buy_jin_listings(ctx, false);
        let mut open = self.buy_jin_dialog.open;
        let mut want_close = false;
        egui::Window::new("Buy JIN")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(980.0)
            .default_height(720.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    self.ui_icon(ui, "jin", 26.0);
                    ui.label(egui::RichText::new("JIN Public Protocol Sale").size(22.0).strong());
                    self.ui_explorer_route_button(ui, "assets", "Open JIN asset view in QUB Explorer");
                    self.ui_explorer_route_button(ui, "activity", "Open JIN activity in QUB Explorer");
                    if ui.add_enabled(self.buy_jin_rx.is_none(), egui::Button::new("Refresh listings")).clicked() {
                        self.request_buy_jin_listings(ctx, true);
                    }
                });
                ui.small("Payments are in QUB only. Each purchase pays a deterministic 0.1% protocol fee split 50/50: 0.05% as miner fee and 0.05% to the JIN protocol address.");
                ui.small("JIN Token bridge conversion is disabled until the Enjin Matrixchain bridge is live. Do not manually send funds to bridge addresses.");
                ui.separator();
                if self.buy_jin_dialog.loading {
                    ui.horizontal(|ui| { ui.spinner(); ui.label("Checking sale availability..."); });
                }
                if !self.buy_jin_dialog.message.is_empty() {
                    ui.label(&self.buy_jin_dialog.message);
                    if !self.buy_jin_dialog.txid.trim().is_empty() {
                        ui.horizontal(|ui| {
                            ui.monospace(&self.buy_jin_dialog.txid);
                            self.ui_explorer_entity_button(ui, "tx", &self.buy_jin_dialog.txid, "Open JIN buy transaction in QUB Explorer");
                        });
                    }
                }
                let Some(sale) = self.buy_jin_dialog.sale.clone() else {
                    if !self.buy_jin_dialog.loading {
                        ui.small("Current sale availability is not loaded. Refresh listings to retry.");
                    }
                    return;
                };
                ui.small(format!("Public sale allocation: {} JIN across {} batches.", format_jin_amount(sale.offered_units), sale.listings.len()));
                if sale.reserved_batches > 0 {
                    ui.small(format!("{} batches ({} JIN) are reserved for the QUB infusion bootstrap and are excluded from this sale.", sale.reserved_batches, format_jin_amount(sale.reserved_units)));
                }
                if !sale.active { ui.label(format!("The public sale opens at block #{}.", sale.activation_height)); }
                let listings = sale.listings.clone();
                if listings.is_empty() {
                    ui.label("No public sale batches are available at this chain height.");
                    return;
                }
                let total_remaining: u128 = listings.iter().map(|l| l.remaining_units).sum();
                if total_remaining == 0 { ui.label("All public sale batches are sold out."); }
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(format!("{} listing(s)", listings.len())).strong());
                    ui.separator();
                    ui.label(format!("Remaining: {} JIN", format_jin_amount(total_remaining)));
                    ui.separator();
                    if let Some(first) = listings.iter().find(|l| l.remaining_units > 0) {
                        ui.label(format!("Current floor: {} QUB / JIN", first.price_qub_per_jin));
                    }
                });

                ui.add_space(8.0);
                ui.label(egui::RichText::new("Price curve / remaining volume").strong());
                let max_remaining = listings.iter().map(|l| l.remaining_units).max().unwrap_or(1).max(1);
                let chart_height = 110.0;
                let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(200.0), chart_height), egui::Sense::hover());
                let painter = ui.painter_at(rect);
                painter.rect_stroke(rect, 4.0, egui::Stroke::new(1.0, egui::Color32::from_gray(70)), egui::StrokeKind::Inside);
                let visible = listings.iter().collect::<Vec<_>>();
                let bar_w = (rect.width() / visible.len().max(1) as f32).max(2.0);
                for (idx, listing) in visible.iter().enumerate() {
                    let frac = (listing.remaining_units as f64 / max_remaining as f64).clamp(0.0, 1.0) as f32;
                    let h = (rect.height() - 14.0) * frac;
                    let x0 = rect.left() + idx as f32 * bar_w;
                    let r = egui::Rect::from_min_max(
                        egui::pos2(x0, rect.bottom() - h - 4.0),
                        egui::pos2((x0 + bar_w - 1.0).min(rect.right()), rect.bottom() - 4.0)
                    );
                    let color = if listing.listing_id == self.buy_jin_dialog.selected_listing { egui::Color32::from_rgb(0, 170, 255) } else { egui::Color32::from_rgb(46, 130, 190) };
                    painter.rect_filled(r, 1.0, color);
                    let hit_rect = egui::Rect::from_min_max(egui::pos2(x0, rect.top()), egui::pos2((x0 + bar_w).min(rect.right()), rect.bottom()));
                    let response = ui.interact(hit_rect, ui.id().with(("jin-sale-bar", listing.listing_id)), egui::Sense::click());
                    if response.clicked() && listing.remaining_units > 0 && self.buy_jin_dialog.status != SendDialogStatus::Sending {
                        self.buy_jin_dialog.selected_listing = listing.listing_id;
                    }
                    response.on_hover_text(format!("Batch #{}\n{} QUB / JIN\nRemaining: {} JIN", listing.listing_id + 1, listing.price_qub_per_jin, listing.remaining_jin));
                }

                ui.add_space(8.0);
                ui.columns(2, |cols| {
                    cols[0].vertical(|ui| {
                        ui.label(egui::RichText::new("Listings").strong());
                        let per_page = 12usize;
                        let pages = (listings.len() + per_page - 1) / per_page;
                        self.buy_jin_dialog.page = self.buy_jin_dialog.page.min(pages.saturating_sub(1));
                        ui.horizontal(|ui| {
                            if ui.button("< Prev").clicked() { self.buy_jin_dialog.page = self.buy_jin_dialog.page.saturating_sub(1); }
                            ui.label(format!("Page {} / {}", self.buy_jin_dialog.page + 1, pages.max(1)));
                            if ui.button("Next >").clicked() && self.buy_jin_dialog.page + 1 < pages { self.buy_jin_dialog.page += 1; }
                        });
                        ui.separator();
                        let start = self.buy_jin_dialog.page * per_page;
                        let end = (start + per_page).min(listings.len());
                        egui::ScrollArea::vertical().max_height(330.0).show(ui, |ui| {
                            for listing in &listings[start..end] {
                                let selected = listing.listing_id == self.buy_jin_dialog.selected_listing;
                                egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.selectable_label(selected, format!("Batch #{}", listing.listing_id + 1)).clicked()
                                            && self.buy_jin_dialog.status != SendDialogStatus::Sending {
                                            self.buy_jin_dialog.selected_listing = listing.listing_id;
                                        }
                                        ui.label(format!("{} QUB/JIN", listing.price_qub_per_jin));
                                    });
                                    ui.small(format!("Remaining {} / total {}", listing.remaining_jin, listing.total_jin));
                                    ui.small(format!("Sold {}", listing.sold_jin));
                                    if listing.remaining_units == 0 { ui.small("Sold out"); }
                                });
                                ui.add_space(4.0);
                            }
                        });
                    });
                    cols[1].vertical(|ui| {
                        ui.label(egui::RichText::new("Buy selected listing").strong());
                        let selected = listings.iter().find(|l| l.listing_id == self.buy_jin_dialog.selected_listing).cloned();
                        if let Some(listing) = selected {
                            ui.small(format!("Selected batch #{} at {} QUB per JIN", listing.listing_id + 1, listing.price_qub_per_jin));
                            ui.small(format!("Remaining: {}", listing.remaining_jin));
                        }
                        ui.add_space(6.0);
                        let editable = self.buy_jin_dialog.status != SendDialogStatus::Sending;
                        ui.horizontal(|ui| { ui.label("Amount JIN"); ui.add_enabled(editable, egui::TextEdit::singleline(&mut self.buy_jin_dialog.amount_jin)); });
                        ui.horizontal(|ui| { ui.label("Extra QUB fee"); ui.add_enabled(editable, egui::TextEdit::singleline(&mut self.buy_jin_dialog.fee)); });
                        if let Some(listing) = listings.iter().find(|l| l.listing_id == self.buy_jin_dialog.selected_listing) {
                            let preview_key = format!("{}|{}|{}", listing.listing_id, self.buy_jin_dialog.amount_jin.trim(), self.prefs.config_path);
                            if preview_key != self.buy_jin_dialog.preview_key {
                                self.buy_jin_dialog.preview_key = preview_key;
                                self.buy_jin_dialog.preview_lines.clear();
                                match parse_jin_amount(self.buy_jin_dialog.amount_jin.trim()) {
                                    Ok(units) => match jin_swap_sale_price_atoms_for_ui(&self.prefs.config_path, listing.listing_id, units) {
                                        Ok(price_atoms) => {
                                            let price = Amount::from_atoms(price_atoms).map(|a| a.to_string()).unwrap_or_else(|_| price_atoms.to_string());
                                            self.buy_jin_dialog.preview_lines.push(format!("Base price: {price} QUB"));
                                            if let Ok((protocol_fee, miner_fee)) = jin_swap_fee_split_for_ui(&self.prefs.config_path, price_atoms) {
                                                self.buy_jin_dialog.preview_lines.push(format!("0.1% fee split: {} QUB to JIN protocol + {} QUB to miner fee", Amount::from_atoms(protocol_fee).map(|a| a.to_string()).unwrap_or_default(), Amount::from_atoms(miner_fee).map(|a| a.to_string()).unwrap_or_default()));
                                            }
                                        }
                                        Err(err) => self.buy_jin_dialog.preview_lines.push(format!("Preview unavailable: {err:#}")),
                                    },
                                    Err(err) => self.buy_jin_dialog.preview_lines.push(format!("Invalid JIN amount: {err:#}")),
                                }
                            }
                            for line in &self.buy_jin_dialog.preview_lines { ui.small(line); }
                        }
                        ui.add_space(8.0);
                        let form_check = jin_sale_buy_form_check(Some(&sale), self.buy_jin_dialog.selected_listing,
                            &self.buy_jin_dialog.amount_jin, &self.buy_jin_dialog.fee);
                        if let Err(message) = &form_check { ui.small(message); }
                        let can_buy = self.snapshot.wallet_keys > 0 && !self.buy_jin_dialog.loading
                            && self.buy_jin_rx.is_none() && self.buy_jin_dialog.status != SendDialogStatus::Sending
                            && form_check.is_ok();
                        if ui.add_enabled(can_buy, egui::Button::new(egui::RichText::new("Buy JIN").strong().color(egui::Color32::WHITE)).fill(egui::Color32::from_rgb(0, 150, 220))).clicked() {
                            self.start_buy_jin_purchase();
                        }
                        if ui.button("Close").clicked() { want_close = true; }
                    });
                });
            });
        if want_close { open = false; }
        self.buy_jin_dialog.open = open;
    }

    fn ui_qns_window(&mut self, ctx: &egui::Context) {
        if !self.qns_dialog.open { return; }
        let mut open = self.qns_dialog.open;
        let mut want_close = false;
        egui::Window::new("Register QNS name")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Permanent .qub registration").strong());
                    self.ui_explorer_route_button(ui, "qns", "Open QNS in QUB Explorer");
                });
                ui.small(format!("Network: {} - Registered names: {} - Pools: {}", self.snapshot.network, self.snapshot.qns_count, self.snapshot.pools_count));
                ui.add_space(8.0);
                let locked = matches!(self.qns_dialog.status, QnsDialogStatus::Sending | QnsDialogStatus::Pending | QnsDialogStatus::Confirmed);
                ui.label("Name");
                if ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.qns_dialog.name).hint_text("example.qub")).changed() {
                    self.qns_dialog.price = "Click Calculate cost.".to_string();
                }
                ui.label("Target address");
                ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.qns_dialog.target_address).hint_text("qub1..."));
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| { self.ui_icon(ui, "qub", 16.0); ui.label("Fee QUB"); });
                        ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.qns_dialog.fee).desired_width(150.0));
                    });
                    ui.add_space(16.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| { self.ui_icon(ui, "qub", 16.0); ui.label("Deterministic QNS price"); });
                        let price_ready = self.qns_dialog.price.contains(" QUB") || self.qns_dialog.price.starts_with("error:");
                        if price_ready {
                            ui.monospace(&self.qns_dialog.price);
                            if !locked && ui.small_button("Recalculate cost").clicked() {
                                self.update_qns_price_preview();
                            }
                        } else {
                            let can_calculate = !locked && !self.qns_dialog.name.trim().is_empty();
                            if self.ui_icon_button_enabled(ui, can_calculate, "qub", "Calculate cost").clicked() {
                                self.update_qns_price_preview();
                            }
                        }
                    });
                });
                ui.small(format!("Protocol: {} -> {}", self.snapshot.qns_protocol_name, self.snapshot.qns_protocol_address));
                ui.add_space(10.0);
                match self.qns_dialog.status {
                    QnsDialogStatus::Editing => {
                        ui.small("Names are permanent on the target address. Only latin letters a-z and digits 0-9 are accepted; max 32 label chars. QUB Core does not block on a full sync before registration; the network rejects invalid/stale attempts.");
                        if self.miner.is_some() { ui.colored_label(egui::Color32::from_rgb(255, 170, 90), "Mining is running. Registration can briefly make the GUI feel heavier while the local chain and mempool update."); }
                        ui.horizontal(|ui| {
                            if self.ui_icon_button_enabled(ui, self.snapshot.wallet_keys > 0, "register-qub", "Register").clicked() { self.start_qns_dialog(); }
                            if ui.button("Cancel").clicked() { want_close = true; }
                        });
                    }
                    QnsDialogStatus::Sending => { ui.spinner(); ui.label(&self.qns_dialog.message); }
                    QnsDialogStatus::Pending => {
                        ui.spinner();
                        ui.label("Pending confirmation");
                        ui.horizontal(|ui| {
                            ui.monospace(&self.qns_dialog.txid);
                            self.ui_explorer_entity_button(ui, "tx", &self.qns_dialog.txid, "Open pending QNS transaction in QUB Explorer");
                        });
                        if !self.qns_dialog.name.trim().is_empty() {
                            ui.horizontal(|ui| {
                                ui.label("Name");
                                self.ui_explorer_entity_button(ui, "qns", self.qns_dialog.name.trim(), "Open QNS name in QUB Explorer");
                            });
                        }
                        ui.label(&self.qns_dialog.message);
                        if ui.button("Close").clicked() { want_close = true; }
                    }
                    QnsDialogStatus::Failed => { ui.horizontal(|ui| { self.ui_icon(ui, "failed", 18.0); ui.colored_label(egui::Color32::from_rgb(255,105,105), "Failed"); }); ui.label(&self.qns_dialog.message); ui.horizontal(|ui| { if ui.button("Close").clicked() { want_close = true; } if ui.button("Retry").clicked() { self.qns_dialog.status = QnsDialogStatus::Editing; self.qns_dialog.message.clear(); self.qns_dialog.txid.clear(); } }); }
                    QnsDialogStatus::Confirmed => {
                        ui.horizontal(|ui| { self.ui_icon(ui, "success", 18.0); ui.colored_label(egui::Color32::from_rgb(66,220,120), "Success"); });
                        ui.horizontal(|ui| {
                            ui.monospace(&self.qns_dialog.txid);
                            self.ui_explorer_entity_button(ui, "tx", &self.qns_dialog.txid, "Open confirmed QNS transaction in QUB Explorer");
                        });
                        if !self.qns_dialog.name.trim().is_empty() {
                            ui.horizontal(|ui| {
                                ui.label("Name");
                                self.ui_explorer_entity_button(ui, "qns", self.qns_dialog.name.trim(), "Open QNS name in QUB Explorer");
                            });
                        }
                        ui.label(&self.qns_dialog.message);
                        if ui.button("Close").clicked() { want_close = true; }
                    }
                }
            });
        if want_close { open = false; }
        self.qns_dialog.open = open;
    }

    fn ui_conversion_window(&mut self, ctx: &egui::Context) {
        if !self.conversion_dialog.open { return; }
        let mut open = self.conversion_dialog.open;
        let mut want_close = false;
        egui::Window::new("Convert JIN Coin to JIN Token")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| { self.ui_icon(ui, "convert", 18.0); ui.label(egui::RichText::new("JIN Coin -> JIN Token conversion request").strong()); });
                ui.small("This burns/locks native JIN Coin on QUB chain and creates an on-chain bridge request for 1:1 JIN Token payout on Enjin Matrixchain. JIN Token is integer-only, so the amount must be whole JIN.");
                ui.add_space(8.0);
                let locked = matches!(self.conversion_dialog.status, SendDialogStatus::Sending | SendDialogStatus::Pending | SendDialogStatus::Confirmed);
                ui.label("Enjin Matrixchain address / account id");
                ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.conversion_dialog.matrix_address).desired_width(500.0));
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| { self.ui_icon(ui, "jin", 16.0); ui.label("Amount JIN Coin"); });
                        ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.conversion_dialog.amount).desired_width(160.0));
                    });
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.label("Fee asset");
                        egui::ComboBox::from_id_salt("conversion_fee_asset_combo")
                            .selected_text(&self.conversion_dialog.fee_asset)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.conversion_dialog.fee_asset, "JIN".to_string(), "JIN");
                                ui.selectable_value(&mut self.conversion_dialog.fee_asset, "QUB".to_string(), "QUB");
                            });
                    });
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        let fee_is_jin = self.conversion_dialog.fee_asset.eq_ignore_ascii_case("JIN");
                        ui.horizontal(|ui| { self.ui_icon(ui, if fee_is_jin { "jin" } else { "qub" }, 16.0); ui.label(format!("Fee {}", if fee_is_jin { "JIN" } else { "QUB" })); });
                        ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.conversion_dialog.fee).desired_width(160.0));
                    });
                });
                ui.add_space(10.0);
                match self.conversion_dialog.status {
                    SendDialogStatus::Editing => {
                        ui.small("The request is signed locally and relayed like any other QUB transaction. Do not use this until the Enjin-side claim flow is live unless you are testing.");
                        ui.horizontal(|ui| {
                            if self.ui_icon_button_enabled(ui, self.snapshot.wallet_keys > 0, "convert", "Create conversion request").clicked() { self.start_conversion_dialog(); }
                            if ui.button("Cancel").clicked() { want_close = true; }
                        });
                    }
                    SendDialogStatus::Sending => { ui.spinner(); ui.label(&self.conversion_dialog.message); }
                    SendDialogStatus::Pending => {
                        ui.spinner();
                        ui.label("Pending confirmation");
                        ui.horizontal(|ui| {
                            ui.monospace(&self.conversion_dialog.txid);
                            self.ui_explorer_entity_button(ui, "tx", &self.conversion_dialog.txid, "Open conversion transaction in QUB Explorer");
                        });
                        ui.label(&self.conversion_dialog.message);
                        if ui.button("Close").clicked() { want_close = true; }
                    }
                    SendDialogStatus::Failed => { ui.horizontal(|ui| { self.ui_icon(ui, "failed", 18.0); ui.colored_label(egui::Color32::from_rgb(255,105,105), "Failed"); }); ui.label(&self.conversion_dialog.message); ui.horizontal(|ui| { if ui.button("Close").clicked() { want_close = true; } if ui.button("Retry").clicked() { self.conversion_dialog.status = SendDialogStatus::Editing; self.conversion_dialog.message.clear(); self.conversion_dialog.txid.clear(); } }); }
                    SendDialogStatus::Confirmed => {
                        ui.horizontal(|ui| { self.ui_icon(ui, "success", 18.0); ui.colored_label(egui::Color32::from_rgb(66,220,120), "Confirmed"); });
                        ui.horizontal(|ui| {
                            ui.monospace(&self.conversion_dialog.txid);
                            self.ui_explorer_entity_button(ui, "tx", &self.conversion_dialog.txid, "Open conversion transaction in QUB Explorer");
                        });
                        ui.label(&self.conversion_dialog.message);
                        if ui.button("Close").clicked() { want_close = true; }
                    }
                }
            });
        if want_close { open = false; }
        self.conversion_dialog.open = open;
    }

    fn ui_send_window(&mut self, ctx: &egui::Context) {
        if !self.send_dialog.open { return; }
        let mut open = self.send_dialog.open;
        let mut want_close = false;
        egui::Window::new("Send QUB")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(520.0)
            .show(ctx, |ui| {
                self.ui_send_dialog_contents(ui, &mut want_close);
            });
        if want_close { open = false; }
        self.send_dialog.open = open;
    }

    fn ui_send_status_and_actions(&mut self, ui: &mut egui::Ui, want_close: &mut bool) {
        if matches!(self.send_dialog.status, SendDialogStatus::Editing) && !self.send_dialog.message.is_empty() {
            ui.colored_label(egui::Color32::from_rgb(255, 170, 90), &self.send_dialog.message);
        }
        ui.add_space(10.0);
        match self.send_dialog.status {
            SendDialogStatus::Editing => {
                if self.miner.is_some() {
                    ui.colored_label(egui::Color32::from_rgb(255, 170, 90), "Mining is running. Send/Blast can briefly make the GUI feel heavier while local chain and mempool update.");
                }
                ui.horizontal(|ui| {
                    let label = match self.send_dialog.send_mode { SendMode::Single => "Send", SendMode::Multi => "Create multi-send", SendMode::Blast => if self.send_dialog.blast_create_mode { "Create Blast" } else { "Claim Blast" } };
                    if self.ui_icon_button_enabled(ui, self.snapshot.wallet_keys > 0, "send", label).clicked() { self.start_send_dialog(); }
                    if ui.button("Cancel").clicked() { *want_close = true; }
                });
                if self.snapshot.wallet_keys == 0 { ui.colored_label(egui::Color32::from_rgb(255, 170, 90), "Send is disabled because this QUB Core has no local private key wallet."); }
            }
            SendDialogStatus::Sending => { ui.spinner(); ui.label(&self.send_dialog.message); if ui.button("Cancel view").clicked() { *want_close = true; } }
            SendDialogStatus::Pending => {
                ui.spinner();
                ui.label(egui::RichText::new("Pending confirmation").strong());
                ui.horizontal(|ui| {
                    ui.monospace(&self.send_dialog.txid);
                    self.ui_explorer_entity_button(ui, "tx", &self.send_dialog.txid, "Open pending transaction in QUB Explorer");
                });
                ui.label(&self.send_dialog.message);
                if ui.button("Close").clicked() { *want_close = true; }
            }
            SendDialogStatus::Failed => { ui.horizontal(|ui| { self.ui_icon(ui, "failed", 18.0); ui.colored_label(egui::Color32::from_rgb(255, 105, 105), "Failed"); }); ui.label(&self.send_dialog.message); ui.horizontal(|ui| { if ui.button("Close").clicked() { *want_close = true; } if ui.button("Retry").clicked() { self.send_dialog.status = SendDialogStatus::Editing; self.send_dialog.message.clear(); self.send_dialog.txid.clear(); } }); }
            SendDialogStatus::Confirmed => {
                ui.horizontal(|ui| { self.ui_icon(ui, "success", 18.0); ui.colored_label(egui::Color32::from_rgb(66, 220, 120), "Success"); });
                ui.horizontal(|ui| {
                    ui.monospace(&self.send_dialog.txid);
                    self.ui_explorer_entity_button(ui, "tx", &self.send_dialog.txid, "Open confirmed transaction in QUB Explorer");
                });
                ui.label(&self.send_dialog.message);
                if ui.button("Close").clicked() { *want_close = true; }
            }
        }
    }

    fn ui_send_dialog_contents(&mut self, ui: &mut egui::Ui, want_close: &mut bool) {
        ui.label(egui::RichText::new("Wallet transfer").strong());
        ui.small(format!("Network: {} - Spendable: {} QUB | {} JIN", self.snapshot.network, self.snapshot.spendable, self.snapshot.jin_total));
        ui.add_space(8.0);

        let locked = matches!(self.send_dialog.status, SendDialogStatus::Sending | SendDialogStatus::Pending | SendDialogStatus::Confirmed);

        ui.horizontal(|ui| {
            let single = ui.selectable_label(self.send_dialog.send_mode == SendMode::Single, egui::RichText::new("Single").strong());
            let multi = ui.selectable_label(self.send_dialog.send_mode == SendMode::Multi, egui::RichText::new("Multi").strong());
            let blast = ui.selectable_label(self.send_dialog.send_mode == SendMode::Blast, egui::RichText::new("Blast").strong());
            if !locked && single.clicked() { self.send_dialog.send_mode = SendMode::Single; self.send_dialog.message.clear(); }
            if !locked && multi.clicked() { self.send_dialog.send_mode = SendMode::Multi; self.send_dialog.message.clear(); }
            if !locked && blast.clicked() { self.send_dialog.send_mode = SendMode::Blast; self.send_dialog.message.clear(); }
        });
        ui.small(match self.send_dialog.send_mode {
            SendMode::Single => "Single: one asset to one recipient.",
            SendMode::Multi => "Multi: up to 256 recipients, one entry per line: address_or_qns,amount.",
            SendMode::Blast => "Blast: creator locks a QUB vault and receives a private claim code / QR payload. Claimants can claim without QUB fee.",
        });
        ui.add_space(8.0);

        if self.send_dialog.send_mode == SendMode::Multi {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label("Asset");
                    egui::ComboBox::from_id_salt("send_multi_asset_combo").selected_text(&self.send_dialog.asset).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.send_dialog.asset, "QUB".to_string(), "QUB");
                        ui.selectable_value(&mut self.send_dialog.asset, "JIN".to_string(), "JIN");
                    });
                });
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.label("Fee");
                    ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.send_dialog.fee).desired_width(120.0));
                });
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.label("Fee asset");
                    ui.add_enabled_ui(!locked && self.send_dialog.asset.eq_ignore_ascii_case("JIN"), |ui| {
                        egui::ComboBox::from_id_salt("send_multi_fee_asset_combo").selected_text(&self.send_dialog.fee_asset).show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.send_dialog.fee_asset, "JIN".to_string(), "JIN");
                            ui.selectable_value(&mut self.send_dialog.fee_asset, "QUB".to_string(), "QUB");
                        });
                    });
                    if !self.send_dialog.asset.eq_ignore_ascii_case("JIN") { self.send_dialog.fee_asset = "QUB".to_string(); }
                });
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Recipients").strong());
                ui.small(format!("{} / {} entries", self.send_dialog.multi_rows.iter().filter(|r| !r.recipient.trim().is_empty() || !r.amount.trim().is_empty()).count(), MAX_SEND_ENTRIES_PER_TX));
                if ui.add_enabled(!locked && self.send_dialog.multi_rows.len() < MAX_SEND_ENTRIES_PER_TX, egui::Button::new("+ Add row")).clicked() {
                    self.send_dialog.multi_rows.push(MultiSendRow::default());
                }
            });

            if self.send_dialog.multi_rows.is_empty() { self.send_dialog.multi_rows.push(MultiSendRow::default()); }
            let mut remove_row: Option<usize> = None;
            let mut resolve_row: Option<(usize, String)> = None;
            let multi_resolve_idle = self.multi_qns_resolve_rx.is_none();
            egui::Grid::new("multi_send_rows_grid")
                .num_columns(5)
                .striped(true)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.small("#");
                    ui.small("Recipient address or .qub name");
                    ui.small(format!("Amount ({})", self.send_dialog.asset));
                    ui.small("Resolve");
                    ui.small("");
                    ui.end_row();

                    let can_remove_rows = self.send_dialog.multi_rows.len() > 1;
                    let amount_hint = if self.send_dialog.asset.eq_ignore_ascii_case("JIN") { "1 JIN" } else { "1 QUB" };
                    for (idx, row) in self.send_dialog.multi_rows.iter_mut().enumerate() {
                        ui.small(format!("{}", idx + 1));
                        let response = ui.add_enabled(!locked, egui::TextEdit::singleline(&mut row.recipient).hint_text("qub1... or recipient.qub").desired_width(260.0));
                        if response.changed() {
                            row.resolved_address.clear();
                            row.resolve_message.clear();
                        }
                        ui.add_enabled(!locked, egui::TextEdit::singleline(&mut row.amount).hint_text(amount_hint).desired_width(120.0));
                        let qns_input = row.recipient.trim().to_ascii_lowercase().ends_with(".qub");
                        if row.resolving {
                            ui.spinner();
                        } else if ui.add_enabled(!locked && qns_input && multi_resolve_idle, egui::Button::new("Resolve")).clicked() {
                            resolve_row = Some((idx, row.recipient.trim().to_string()));
                        } else {
                            ui.add_enabled(false, egui::Button::new("Resolve"));
                        }
                        if ui.add_enabled(!locked && can_remove_rows, egui::Button::new("Remove")).clicked() {
                            remove_row = Some(idx);
                        }
                        ui.end_row();
                        if !row.resolve_message.trim().is_empty() {
                            ui.small("");
                            ui.small(&row.resolve_message);
                            ui.small("");
                            ui.small("");
                            ui.small("");
                            ui.end_row();
                        }
                    }
                });
            if let Some(idx) = remove_row {
                if idx < self.send_dialog.multi_rows.len() { self.send_dialog.multi_rows.remove(idx); }
                if self.send_dialog.multi_rows.is_empty() { self.send_dialog.multi_rows.push(MultiSendRow::default()); }
            }
            if let Some((idx, recipient)) = resolve_row {
                if idx < self.send_dialog.multi_rows.len() {
                    self.start_multi_qns_resolve(idx, recipient);
                }
            }
            self.send_dialog.multi_entries = self.send_dialog.multi_rows.iter()
                .map(|row| (row.recipient.trim(), row.amount.trim()))
                .filter(|(recipient, amount)| !recipient.is_empty() || !amount.is_empty())
                .map(|(recipient, amount)| format!("{recipient},{amount}"))
                .collect::<Vec<_>>()
                .join("\n");
            ui.small("Hard cap: 256 entries. QNS names are resolved before signing. Amount is the asset amount, not part of the name.");
            if self.send_dialog.asset.eq_ignore_ascii_case("JIN") {
                ui.small("Safety: JIN sends are authorized by the source address. QUB Core auto-selects a wallet address that has enough JIN and spendable QUB marker dust; if it fails, send a tiny QUB amount to that same JIN address and retry.");
            }
            self.ui_send_status_and_actions(ui, want_close);
            return;
        }

        if self.send_dialog.send_mode == SendMode::Blast {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.send_dialog.blast_create_mode, true, "Create Blast");
                ui.selectable_value(&mut self.send_dialog.blast_create_mode, false, "Claim Blast");
            });
            if self.send_dialog.blast_create_mode {
                ui.small(format!("Blast activates at mainnet #{}. QUB Core keeps Blast v1 QUB-only: creator pays the QUB lock + fee; claimants do not need QUB for the claim fee.", MAINNET_BLAST_ACTIVATION_HEIGHT));
                ui.horizontal(|ui| {
                    ui.vertical(|ui| { ui.label("Total QUB to lock"); ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.send_dialog.blast_total).desired_width(150.0)); });
                    ui.vertical(|ui| { ui.label("QUB per claim"); ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.send_dialog.blast_per_claim).desired_width(150.0)); });
                    let max_claims_preview = compute_blast_max_claims_text(&self.send_dialog.blast_total, &self.send_dialog.blast_per_claim).unwrap_or_else(|_| "-".to_string());
                    self.send_dialog.blast_max_claims = max_claims_preview.clone();
                    ui.vertical(|ui| { ui.label("Max claims"); ui.add_enabled(false, egui::TextEdit::singleline(&mut self.send_dialog.blast_max_claims).desired_width(100.0)); });
                    ui.vertical(|ui| { ui.label("Fee QUB"); ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.send_dialog.fee).desired_width(100.0)); });
                });

                ui.label("Private code");
                ui.horizontal(|ui| {
                    ui.add_enabled(false, egui::TextEdit::singleline(&mut self.send_dialog.blast_private_code).desired_width(f32::INFINITY));
                    if ui.add_enabled(!self.send_dialog.blast_private_code.trim().is_empty(), egui::Button::new("Copy")).clicked() {
                        ui.ctx().copy_text(self.send_dialog.blast_private_code.clone());
                    }
                });
                if self.send_dialog.blast_private_code.trim().is_empty() {
                    ui.small("Generated locally when you create the Blast vault, then saved in your local blast-codes.json history.");
                }

                if !self.send_dialog.blast_last_claim_payload.trim().is_empty() {
                    ui.add_space(4.0);
                    ui.label("Claim code / QR payload");
                    let payload = self.send_dialog.blast_last_claim_payload.clone();
                    ui.horizontal(|ui| {
                        ui.add_enabled(false, egui::TextEdit::singleline(&mut self.send_dialog.blast_last_claim_payload).desired_width(f32::INFINITY));
                        if ui.button("Copy").clicked() { ui.ctx().copy_text(payload.clone()); }
                        if ui.button(if self.send_dialog.blast_show_qr { "Hide QR code" } else { "View QR code" }).clicked() {
                            self.send_dialog.blast_show_qr = !self.send_dialog.blast_show_qr;
                        }
                    });
                    if self.send_dialog.blast_show_qr {
                        if let Some(tex) = self.qr_texture_for_address(ui.ctx(), &payload) {
                            let sized = egui::load::SizedTexture::new(tex.id(), egui::vec2(220.0, 220.0));
                            ui.add(egui::Image::from_texture(sized));
                        }
                    }
                }

                let saved_codes = load_blast_code_records_for_gui(&self.prefs.config_path);
                if !saved_codes.is_empty() {
                    ui.separator();
                    ui.label(egui::RichText::new("Saved Blast codes on this device").strong());
                    ui.small("Stored locally in data/mainnet/blast-codes.json. Back up this file if you create unpublished Blast codes.");
                    egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                        for rec in saved_codes.iter().rev().take(12) {
                            ui.group(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.small(format!("tx {}", shorten_hash(&rec.txid)));
                                    if ui.button("Copy code").clicked() { ui.ctx().copy_text(rec.private_code.clone()); }
                                    if ui.button("Copy claim payload").clicked() { ui.ctx().copy_text(rec.claim_payload.clone()); }
                                    if ui.button("Load").clicked() {
                                        self.send_dialog.blast_private_code = rec.private_code.clone();
                                        self.send_dialog.blast_last_claim_payload = rec.claim_payload.clone();
                                        self.send_dialog.blast_show_qr = false;
                                    }
                                });
                                ui.monospace(&rec.claim_payload);
                            });
                        }
                    });
                }
            } else {
                ui.label("Blast claim code / QR payload");
                ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.send_dialog.blast_claim_code).hint_text("QUBBLAST1|txid|vout|code").desired_width(f32::INFINITY));
                ui.label("Claim to address (optional; blank = default wallet address)");
                ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.send_dialog.blast_claimant_address).desired_width(f32::INFINITY));
            }
            self.ui_send_status_and_actions(ui, want_close);
            return;
        }

        ui.label("Recipient address");
        ui.horizontal(|ui| {
            let recipient_response = ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.send_dialog.recipient).hint_text("qub1... or name.qub"));
            if recipient_response.changed() {
                self.send_dialog.resolved_address.clear();
                if matches!(self.send_dialog.status, SendDialogStatus::Editing) {
                    self.send_dialog.message.clear();
                }
            }
            let scan_resp = if let Some(texture) = self.icons.get("qr-scan", ui.visuals().dark_mode) {
                let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(16.0, 16.0));
                ui.add_enabled(!locked, egui::Button::image_and_text(egui::Image::from_texture(sized), ""))
            } else {
                ui.add_enabled(!locked, egui::Button::new("Scan"))
            };
            if scan_resp.clicked() {
                if self.qr_camera_devices.is_empty() { self.qr_camera_devices = detect_camera_devices(); self.qr_camera_selected = 0; }
                self.qr_scan_dialog_open = true;
            }
        });
        let recipient_trimmed = self.send_dialog.recipient.trim().to_string();
        let looks_like_qns = recipient_trimmed.to_ascii_lowercase().ends_with(".qub");
        if !self.send_dialog.resolved_address.is_empty() {
            ui.horizontal_wrapped(|ui| {
                self.ui_icon(ui, "success", 14.0);
                ui.small("Resolved address");
                ui.monospace(&self.send_dialog.resolved_address);
            });
        } else {
            let can_resolve = !locked && looks_like_qns && !self.send_qns_resolve_in_flight;
            let resolve_label = if self.send_qns_resolve_in_flight { "Resolving..." } else { "Resolve QNS" };
            if self.ui_icon_button_enabled(ui, can_resolve, "qns", resolve_label).clicked() {
                self.start_send_qns_resolve(recipient_trimmed.clone());
            }
            if !recipient_trimmed.is_empty() && !looks_like_qns {
                ui.small("Direct QUB address detected. QNS resolve is only needed for .qub names.");
            }
        }
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label("Asset");
                egui::ComboBox::from_id_salt("send_asset_combo").selected_text(&self.send_dialog.asset).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.send_dialog.asset, "QUB".to_string(), "QUB");
                    ui.selectable_value(&mut self.send_dialog.asset, "JIN".to_string(), "JIN");
                });
            });
            ui.add_space(10.0);
            ui.vertical(|ui| {
                let is_jin = self.send_dialog.asset.eq_ignore_ascii_case("JIN");
                ui.horizontal(|ui| { self.ui_icon(ui, if is_jin { "jin" } else { "qub" }, 16.0); ui.label(format!("Amount {}", if is_jin { "JIN" } else { "QUB" })); });
                ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.send_dialog.amount).desired_width(150.0));
            });
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.label("Fee asset");
                let fee_combo_enabled = !locked && self.send_dialog.asset.eq_ignore_ascii_case("JIN");
                ui.add_enabled_ui(fee_combo_enabled, |ui| {
                    egui::ComboBox::from_id_salt("send_fee_asset_combo").selected_text(&self.send_dialog.fee_asset).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.send_dialog.fee_asset, "JIN".to_string(), "JIN");
                        ui.selectable_value(&mut self.send_dialog.fee_asset, "QUB".to_string(), "QUB");
                    });
                });
                if !self.send_dialog.asset.eq_ignore_ascii_case("JIN") { self.send_dialog.fee_asset = "QUB".to_string(); }
            });
            ui.add_space(10.0);
            ui.vertical(|ui| {
                let fee_is_jin = self.send_dialog.asset.eq_ignore_ascii_case("JIN") && self.send_dialog.fee_asset.eq_ignore_ascii_case("JIN");
                ui.horizontal(|ui| { self.ui_icon(ui, if fee_is_jin { "jin" } else { "qub" }, 16.0); ui.label(format!("Fee {}", if fee_is_jin { "JIN" } else { "QUB" })); });
                ui.add_enabled(!locked, egui::TextEdit::singleline(&mut self.send_dialog.fee).desired_width(150.0));
            });
        });

        if matches!(self.send_dialog.status, SendDialogStatus::Editing) && !self.send_dialog.message.is_empty() {
            ui.colored_label(egui::Color32::from_rgb(255, 170, 90), &self.send_dialog.message);
        }

        ui.add_space(10.0);
        match self.send_dialog.status {
            SendDialogStatus::Editing => {
                ui.small("The transaction will be signed locally, added to your mempool, submitted with explicit peer acknowledgements, then tracked until confirmed. If you type a .qub name, use Resolve QNS first to verify the destination address before sending.");
                if self.send_dialog.asset.eq_ignore_ascii_case("JIN") {
                    ui.small("Safety: JIN transfer source is selected by address, not by total-wallet balance. The source address must have enough JIN plus tiny spendable QUB dust for the marker/authorization. JIN fee asset remains supported when enabled.");
                }
                if self.miner.is_some() {
                    ui.colored_label(egui::Color32::from_rgb(255, 170, 90), "Mining is running. Send/Register can briefly make the GUI feel heavier while the local chain and mempool update.");
                }
                ui.horizontal(|ui| {
                    if self.ui_icon_button_enabled(ui, self.snapshot.wallet_keys > 0, "send", "Send").clicked() {
                        self.start_send_dialog();
                    }
                    if ui.button("Cancel").clicked() { *want_close = true; }
                });
                if self.snapshot.wallet_keys == 0 {
                    ui.colored_label(egui::Color32::from_rgb(255, 170, 90), "Send is disabled because this QUB Core has no local private key wallet.");
                }
            }
            SendDialogStatus::Sending => {
                ui.spinner();
                ui.label(&self.send_dialog.message);
                if ui.button("Cancel view").clicked() { *want_close = true; }
            }
            SendDialogStatus::Pending => {
                ui.spinner();
                ui.label(egui::RichText::new("Pending confirmation").strong());
                ui.horizontal(|ui| {
                    ui.monospace(&self.send_dialog.txid);
                    self.ui_explorer_entity_button(ui, "tx", &self.send_dialog.txid, "Open pending transaction in QUB Explorer");
                });
                ui.label(&self.send_dialog.message);
                ui.horizontal(|ui| {
                    if ui.button("Close").clicked() { *want_close = true; }
                });
            }
            SendDialogStatus::Failed => {
                ui.horizontal(|ui| { self.ui_icon(ui, "failed", 18.0); ui.colored_label(egui::Color32::from_rgb(255, 105, 105), "Failed"); });
                ui.label(&self.send_dialog.message);
                ui.horizontal(|ui| {
                    if ui.button("Close").clicked() { *want_close = true; }
                    if ui.button("Retry").clicked() {
                        self.send_dialog.status = SendDialogStatus::Editing;
                        self.send_dialog.message.clear();
                        self.send_dialog.txid.clear();
                    }
                });
            }
            SendDialogStatus::Confirmed => {
                ui.horizontal(|ui| { self.ui_icon(ui, "success", 18.0); ui.colored_label(egui::Color32::from_rgb(66, 220, 120), "Success"); });
                ui.horizontal(|ui| {
                    ui.monospace(&self.send_dialog.txid);
                    self.ui_explorer_entity_button(ui, "tx", &self.send_dialog.txid, "Open confirmed transaction in QUB Explorer");
                });
                ui.label(&self.send_dialog.message);
                if ui.button("Close").clicked() { *want_close = true; }
            }
        }
    }


    fn ui_library_window(&mut self, ctx: &egui::Context) {
        if !self.library_dialog.open { return; }
        let mut open = self.library_dialog.open;
        let mut action: Option<LibraryGuiAction> = None;
        egui::Window::new("Library")
            .open(&mut open)
            .default_width(980.0)
            .default_height(720.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.selectable_label(self.library_dialog.tab == LibraryTab::Browse, "Browse global library").clicked() { self.library_dialog.tab = LibraryTab::Browse; }
                    if ui.selectable_label(self.library_dialog.tab == LibraryTab::Read, "Read").clicked() { self.library_dialog.tab = LibraryTab::Read; }
                    if ui.selectable_label(self.library_dialog.tab == LibraryTab::Create, "Create post").clicked() { self.library_dialog.tab = LibraryTab::Create; }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Create post").clicked() { self.library_dialog.tab = LibraryTab::Create; }
                        self.ui_explorer_route_button(ui, "library", "Open Library in QUB Explorer");
                    });
                });
                ui.separator();
                if !self.library_dialog.message.trim().is_empty() {
                    ui.colored_label(egui::Color32::from_rgb(255, 190, 80), &self.library_dialog.message);
                    if !self.library_dialog.pending_txid.trim().is_empty() {
                        ui.horizontal(|ui| {
                            ui.monospace(shorten_hash(&self.library_dialog.pending_txid));
                            self.ui_explorer_entity_button(ui, "tx", &self.library_dialog.pending_txid, "Open pending Library transaction in QUB Explorer");
                        });
                    }
                    ui.separator();
                }
                self.request_library_state_refresh(ctx, false);
                ui.horizontal_wrapped(|ui| {
                    if self.library_state_in_flight {
                        ui.spinner();
                        ui.small("Loading Library from local chain in the background...");
                    }
                    if ui.button("Refresh").clicked() {
                        self.request_library_state_refresh(ctx, true);
                    }
                    if let Some(loaded) = self.library_state_last_loaded {
                        ui.small(format!("Loaded {}s ago", loaded.elapsed().as_secs()));
                    }
                });
                if let Some(err) = &self.library_state_error {
                    ui.colored_label(egui::Color32::from_rgb(255, 170, 90), format!("Library loading warning: {err}"));
                }
                let Some(state) = self.library_state_cache.clone() else {
                    ui.separator();
                    ui.spinner();
                    ui.label("Preparing Library index. The GUI remains responsive while this loads.");
                    return;
                };
                match self.library_dialog.tab {
                    LibraryTab::Browse => {
                        ui.small("Public on-chain posts. Delete is a tombstone in the current view; historical chain bytes are immutable.");
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            egui::Grid::new("library_posts_grid").striped(true).num_columns(9).spacing([12.0, 6.0]).show(ui, |ui| {
                                ui.strong("Height"); ui.strong("Category"); ui.strong("Title"); ui.strong("Author"); ui.strong("Votes"); ui.strong("Comments"); ui.strong("Explorer"); ui.strong("Read"); ui.strong("More"); ui.end_row();
                                for post in state.posts.iter().filter(|p| !p.deleted).take(200) {
                                    ui.label(format!("#{}", post.created_height));
                                    ui.label(&post.category);
                                    ui.label(&post.title);
                                    ui.monospace(shorten_hash(&post.author));
                                    ui.label(format!("+{} / -{}", post.upvotes, post.downvotes));
                                    ui.label(post.comment_count.to_string());
                                    self.ui_explorer_entity_button(ui, "library", &post.id, "Open Library post in QUB Explorer");
                                    if ui.button("Read").clicked() { self.library_dialog.selected_post_id = post.id.clone(); self.library_dialog.tab = LibraryTab::Read; }
                                    ui.menu_button("More", |ui| {
                                        if ui.button("Edit").clicked() { action = Some(LibraryGuiAction::Edit { kind: "post".to_string(), id: post.id.clone() }); ui.close_menu(); }
                                        if ui.button("Delete").clicked() { action = Some(LibraryGuiAction::Delete { kind: "post".to_string(), id: post.id.clone() }); ui.close_menu(); }
                                    });
                                    ui.end_row();
                                }
                            });
                        });
                    }
                    LibraryTab::Read => {
                        let selected = self.library_dialog.selected_post_id.clone();
                        let Some(post) = state.posts.iter().find(|p| p.id == selected && !p.deleted).or_else(|| state.posts.iter().find(|p| !p.deleted)) else { ui.label("No Library posts yet."); return; };
                        self.library_dialog.selected_post_id = post.id.clone();
                        ui.heading(&post.title);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("Category: {}", post.category));
                            ui.label(format!("Created at #{}", post.created_height));
                            if let Some(h) = post.edited_height { ui.colored_label(egui::Color32::YELLOW, format!("Edited at #{}", h)); }
                            ui.label(format!("Votes +{} / -{}", post.upvotes, post.downvotes));
                        });
                        ui.horizontal(|ui| {
                            ui.monospace(format!("post id: {}", post.id));
                            self.ui_explorer_entity_button(ui, "library", &post.id, "Open this Library post in QUB Explorer");
                        });
                        ui.separator();
                        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            egui::ScrollArea::vertical()
                                .id_salt("library_read_post_body_scroll")
                                .auto_shrink([false, false])
                                .max_height(260.0)
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.add(egui::Label::new(post.body.as_str()).wrap());
                                });
                        });
                        ui.horizontal(|ui| {
                            if ui.button("Upvote").clicked() { action = Some(LibraryGuiAction::Vote { kind: "post".to_string(), id: post.id.clone(), up: true }); }
                            if ui.button("Downvote").clicked() { action = Some(LibraryGuiAction::Vote { kind: "post".to_string(), id: post.id.clone(), up: false }); }
                            if ui.button("Edit").clicked() { action = Some(LibraryGuiAction::Edit { kind: "post".to_string(), id: post.id.clone() }); }
                            if ui.button("Delete").clicked() { action = Some(LibraryGuiAction::Delete { kind: "post".to_string(), id: post.id.clone() }); }
                        });
                        ui.separator();
                        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                            ui.label(egui::RichText::new("Comment").strong());
                            ui.horizontal(|ui| {
                                ui.label("Parent comment id (optional)");
                                ui.add(egui::TextEdit::singleline(&mut self.library_dialog.comment_parent_id).desired_width(360.0));
                            });
                            ui.add(egui::TextEdit::multiline(&mut self.library_dialog.comment_body).desired_rows(4).desired_width(f32::INFINITY));
                            if ui.button("Post comment").clicked() {
                                let parent = if self.library_dialog.comment_parent_id.trim().is_empty() { None } else { Some(self.library_dialog.comment_parent_id.trim().to_string()) };
                                action = Some(LibraryGuiAction::Comment { post_id: post.id.clone(), parent });
                            }
                        });
                        ui.separator();
                        ui.label(egui::RichText::new("Comments").strong());
                        egui::ScrollArea::vertical()
                            .id_salt("library_read_comments_scroll")
                            .auto_shrink([false, false])
                            .max_height(360.0)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                let mut any_comments = false;
                                for c in state.comments.iter().filter(|c| c.post_id == post.id && !c.deleted) {
                                    any_comments = true;
                                    egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.horizontal_wrapped(|ui| {
                                            ui.add_space((c.depth as f32) * 14.0);
                                            ui.monospace(shorten_hash(&c.author));
                                            ui.small(format!("#{}", c.created_height));
                                            if let Some(h) = c.edited_height { ui.colored_label(egui::Color32::YELLOW, format!("edited #{}", h)); }
                                            ui.small(format!("+{} / -{}", c.upvotes, c.downvotes));
                                            self.ui_explorer_entity_button(ui, "library", &c.id, "Open Library comment in QUB Explorer");
                                        });
                                        ui.add_space(4.0);
                                        ui.add(egui::Label::new(c.body.as_str()).wrap());
                                        ui.horizontal_wrapped(|ui| {
                                            if ui.button("Reply").clicked() { self.library_dialog.comment_parent_id = c.id.clone(); }
                                            if ui.button("Upvote").clicked() { action = Some(LibraryGuiAction::Vote { kind: "comment".to_string(), id: c.id.clone(), up: true }); }
                                            if ui.button("Downvote").clicked() { action = Some(LibraryGuiAction::Vote { kind: "comment".to_string(), id: c.id.clone(), up: false }); }
                                            if ui.button("Edit").clicked() { action = Some(LibraryGuiAction::Edit { kind: "comment".to_string(), id: c.id.clone() }); }
                                            if ui.button("Delete").clicked() { action = Some(LibraryGuiAction::Delete { kind: "comment".to_string(), id: c.id.clone() }); }
                                        });
                                    });
                                    ui.add_space(6.0);
                                }
                                if !any_comments { ui.small("No comments yet."); }
                            });
                    }
                    LibraryTab::Create => {
                        ui.label("Title / subject");
                        ui.text_edit_singleline(&mut self.library_dialog.create_title);
                        ui.label("Category");
                        ui.text_edit_singleline(&mut self.library_dialog.create_category);
                        ui.label("Body");
                        ui.add(egui::TextEdit::multiline(&mut self.library_dialog.create_body).desired_rows(14).desired_width(f32::INFINITY));
                        ui.horizontal(|ui| { ui.label("Normal tx fee"); ui.text_edit_singleline(&mut self.library_dialog.fee); });
                        let body_sig = self.library_dialog.create_body.as_bytes().iter().fold(0u64, |acc, b| acc.wrapping_mul(131).wrapping_add(*b as u64));
                        let price_key = format!("{}|{}|{}|{}|{}", self.prefs.config_path, self.library_dialog.create_title, self.library_dialog.create_category, self.library_dialog.create_body.len(), body_sig);
                        if self.library_dialog.create_price_preview_key != price_key {
                            self.library_dialog.create_price_preview_key = price_key;
                            self.library_dialog.create_price_preview = match library_post_price_preview_for_gui(&self.prefs.config_path, &self.library_dialog.create_title, &self.library_dialog.create_category, &self.library_dialog.create_body) {
                                Ok(s) => s,
                                Err(err) => format!("Library price warning: {err}"),
                            };
                        }
                        let preview = self.library_dialog.create_price_preview.clone();
                        if preview.to_ascii_lowercase().contains("warning") {
                            ui.colored_label(egui::Color32::YELLOW, preview);
                        } else {
                            ui.small(preview);
                        }
                        if ui.button("Create post").clicked() { action = Some(LibraryGuiAction::Create); }
                        if !self.library_dialog.edit_target_id.trim().is_empty() {
                            ui.separator();
                            ui.colored_label(egui::Color32::YELLOW, format!("Editing {} {}", self.library_dialog.edit_target_kind, shorten_hash(&self.library_dialog.edit_target_id)));
                            if ui.button("Save edit").clicked() {
                                action = Some(LibraryGuiAction::Edit { kind: self.library_dialog.edit_target_kind.clone(), id: self.library_dialog.edit_target_id.clone() });
                            }
                            if ui.button("Cancel edit").clicked() { self.library_dialog.edit_target_id.clear(); }
                        }
                    }
                }
            });
        self.library_dialog.open = open;
        if let Some(action) = action { self.run_library_action(ctx, action); }
    }

    fn run_library_action(&mut self, ctx: &egui::Context, action: LibraryGuiAction) {
        if self.library_action_in_flight {
            self.library_dialog.message = "Library action already running in the background...".to_string();
            return;
        }

        let config = self.prefs.config_path.clone();
        let fee = self.library_dialog.fee.clone();

        enum LibraryWork {
            Create { title: String, category: String, body: String },
            Comment { post_id: String, parent: Option<String>, body: String },
            Vote { kind: String, id: String, up: bool },
            Edit { kind: String, id: String, title: String, category: String, body: String },
            Delete { kind: String, id: String },
        }

        let work = match action {
            LibraryGuiAction::Create => Some(("Publishing Library post in the background...".to_string(), LibraryWork::Create {
                title: self.library_dialog.create_title.clone(),
                category: self.library_dialog.create_category.clone(),
                body: self.library_dialog.create_body.clone(),
            })),
            LibraryGuiAction::Comment { post_id, parent } => Some(("Publishing Library comment in the background...".to_string(), LibraryWork::Comment {
                post_id,
                parent,
                body: self.library_dialog.comment_body.clone(),
            })),
            LibraryGuiAction::Vote { kind, id, up } => Some(("Publishing Library vote in the background...".to_string(), LibraryWork::Vote { kind, id, up })),
            LibraryGuiAction::Delete { kind, id } => Some(("Publishing Library delete/tombstone marker in the background...".to_string(), LibraryWork::Delete { kind, id })),
            LibraryGuiAction::Edit { kind, id } => {
                if self.library_dialog.edit_target_id == id {
                    let work = LibraryWork::Edit {
                        kind,
                        id,
                        title: self.library_dialog.create_title.clone(),
                        category: self.library_dialog.create_category.clone(),
                        body: self.library_dialog.create_body.clone(),
                    };
                    self.library_dialog.edit_target_id.clear();
                    Some(("Publishing Library edit in the background...".to_string(), work))
                } else {
                    self.library_dialog.edit_target_kind = kind.clone();
                    self.library_dialog.edit_target_id = id.clone();
                    if let Some(state) = self.library_state_cache.clone() {
                        if kind == "post" {
                            if let Some(p) = state.posts.iter().find(|p| p.id == id) {
                                self.library_dialog.create_title = p.title.clone();
                                self.library_dialog.create_category = p.category.clone();
                                self.library_dialog.create_body = p.body.clone();
                            }
                        } else if let Some(c) = state.comments.iter().find(|c| c.id == id) {
                            self.library_dialog.create_title.clear();
                            self.library_dialog.create_category.clear();
                            self.library_dialog.create_body = c.body.clone();
                        }
                        self.library_dialog.tab = LibraryTab::Create;
                        self.library_dialog.message = "Edit loaded into the fields below. Press Save edit to publish an edit marker.".to_string();
                    } else {
                        self.library_dialog.message = "Library index is still loading; try Edit again after it finishes.".to_string();
                        self.request_library_state_refresh(ctx, true);
                    }
                    None
                }
            }
        };

        let Some((message, work)) = work else { return; };
        let (tx, rx) = mpsc::channel();
        self.library_action_rx = Some(rx);
        self.library_action_in_flight = true;
        self.library_dialog.message = message;
        let repaint = ctx.clone();
        thread::spawn(move || {
            let result = match work {
                LibraryWork::Create { title, category, body } => execute_gui_library_create(&config, &title, &category, &body, &fee),
                LibraryWork::Comment { post_id, parent, body } => execute_gui_library_comment(&config, &post_id, parent.as_deref(), &body, &fee),
                LibraryWork::Vote { kind, id, up } => execute_gui_library_vote(&config, &kind, &id, up, &fee),
                LibraryWork::Edit { kind, id, title, category, body } => execute_gui_library_edit(&config, &kind, &id, &title, &category, &body, &fee),
                LibraryWork::Delete { kind, id } => execute_gui_library_delete(&config, &kind, &id, &fee),
            };
            match result {
                Ok((txid, relayed_to_peers, local_mempooltx)) => { let _ = tx.send(LibraryActionEvent::Created { txid, relayed_to_peers, local_mempooltx }); }
                Err(err) => { let _ = tx.send(LibraryActionEvent::Failed(format!("{err:#}"))); }
            }
            repaint.request_repaint();
        });
    }

    fn poll_library_action(&mut self, ctx: &egui::Context) {
        let polled = self.library_action_rx.as_ref().map(|rx| rx.try_recv());
        match polled {
            Some(Ok(LibraryActionEvent::Created { txid, relayed_to_peers, local_mempooltx })) => {
                self.library_action_rx = None;
                self.library_action_in_flight = false;
                self.library_dialog.pending_txid = txid.clone();
                self.library_dialog.message = format!("Library pending tx: {} relayed_to_peers={} local_mempool={}. It will clear after confirmation.", shorten_hash(&txid), relayed_to_peers, local_mempooltx);
                self.last_send_status_poll = ElapsedTimer::with_elapsed(Duration::from_secs(10));
                self.start_tx_status_check(txid);
                self.start_background_snapshot_refresh();
            }
            Some(Ok(LibraryActionEvent::Failed(err))) => {
                self.library_action_rx = None;
                self.library_action_in_flight = false;
                self.library_dialog.message = format!("Library action failed: {err}");
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.library_action_rx = None;
                self.library_action_in_flight = false;
                self.library_dialog.message = "Library worker disconnected.".to_string();
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }
        if !self.library_dialog.pending_txid.is_empty()
            && self.last_send_status_poll.elapsed() >= Duration::from_secs(5)
        {
            self.last_send_status_poll = ElapsedTimer::now();
            self.start_tx_status_check(self.library_dialog.pending_txid.clone());
        }
    }

    fn ui_update_window(&mut self, ctx: &egui::Context) {
        if !self.update_dialog.open { return; }
        let mut open = self.update_dialog.open;
        let mut want_close = false;
        egui::Window::new("Updates")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new("QUB Core updater").strong());
                ui.small(format!("Current version: {}", APP_VERSION));
                if !self.update_dialog.latest_version.trim().is_empty() {
                    ui.small(format!("Latest downloaded version: {}", self.update_dialog.latest_version));
                }
                ui.add_space(8.0);
                if ui.checkbox(&mut self.prefs.auto_check_updates, "Auto check for updates").changed() { self.prefs_dirty = true; }
                if ui.checkbox(&mut self.prefs.auto_download_updates, "Auto download updates").changed() { self.prefs_dirty = true; }
                if ui.checkbox(&mut self.prefs.auto_install_updates, "Auto install downloaded updates").changed() {
                    self.prefs_dirty = true;
                    if !self.prefs.auto_install_updates {
                        // An opt-out is immediate, including while the Ready
                        // countdown is already visible.
                        self.update_dialog.auto_install_at = None;
                    }
                }
                if ui.checkbox(&mut self.prefs.stop_miner_on_update_available, "Stop miner when update is ready").changed() { self.prefs_dirty = true; }
                if ui.checkbox(&mut self.prefs.start_mining_after_update_restart, "After update restart: start mining automatically").changed() { self.prefs_dirty = true; }
                ui.indent("after_update_restart_mining_mode", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Restart mining mode");
                        if ui.radio_value(&mut self.prefs.start_mining_after_update_restart_mode, AutoMiningMode::Solo, "Solo").changed() { self.prefs_dirty = true; }
                        let pool_label = self.auto_mining_mode_label(AutoMiningMode::Pool);
                        if ui.radio_value(&mut self.prefs.start_mining_after_update_restart_mode, AutoMiningMode::Pool, pool_label).changed() { self.prefs_dirty = true; }
                    });
                    ui.small("This setting applies only to the automatic relaunch immediately after installing an update. QUB Core first-run default is On + Pool if you have a selected/joined pool, otherwise Solo. After that, QUB Core keeps your choice.");
                });
                ui.add_space(8.0);
                ui.label("Update URL");
                if ui.text_edit_singleline(&mut self.prefs.update_url).changed() { self.prefs_dirty = true; }
                ui.add_space(10.0);
                ui.label(&self.update_dialog.message);
                if let Some(at) = self.update_dialog.auto_install_at {
                    if self.update_dialog.status == UpdateStatus::Ready {
                        let secs = at.saturating_duration_since(Instant::now()).as_secs();
                        ui.small(format!("Automatic install countdown: {}s", secs));
                    }
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if self.ui_icon_button(ui, "check-now", "Check now").clicked() {
                        self.start_update_check(true);
                    }
                    if self.update_dialog.status == UpdateStatus::Ready && self.ui_icon_button(ui, "install-and-restart", "Install & restart").clicked() {
                        if let Err(err) = self.install_downloaded_update() {
                            let message = format!("Could not launch the verified update installer: {err:#}");
                            self.update_dialog.status = UpdateStatus::Failed;
                            self.update_dialog.auto_install_at = None;
                            self.update_dialog.message = message.clone();
                            self.last_error = Some(message);
                        }
                    }
                    if self.update_dialog.status == UpdateStatus::Ready && ui.button("Later").clicked() {
                        self.update_dialog.auto_install_at = None;
                        want_close = true;
                    }
                    if ui.button("Close").clicked() {
                        self.update_dialog.auto_install_at = None;
                        want_close = true;
                    }
                });
            });
        if want_close { open = false; }
        self.update_dialog.open = open;
    }

    fn set_auto_start(&mut self, enabled: bool) {
        match set_windows_autostart(enabled) {
            Ok(()) => {
                self.prefs.auto_start_windows = enabled;
                self.prefs_dirty = true;
                self.last_success = Some(if enabled { "Windows autostart enabled." } else { "Windows autostart disabled." }.to_string());
            }
            Err(err) => {
                self.last_error = Some(format!("Could not update Windows autostart: {err:#}"));
            }
        }
    }
}

impl eframe::App for QubCoreApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_wallet_security();
        self.poll_miner_events();
        self.poll_benchmark();
        self.poll_p2p_node();
        self.poll_send_dialog();
        self.poll_ethereum_wallet_events();
        self.poll_conversion_dialog();
        self.poll_qub_jin_dialog();
        self.poll_qub_jin_preview(ctx);
        self.poll_buy_jin_dialog(ctx);
        self.poll_qns_dialog();
        self.poll_pool_dialog();
        self.poll_library_state();
        self.poll_library_action(ctx);
        self.poll_tx_status();
        self.poll_updates();
        self.poll_hf134_update_handoff(ctx);
        self.poll_wallet_sync();
        self.poll_wallet_create();
        self.poll_send_qns_resolve();
        self.poll_multi_qns_resolve();
        self.poll_snapshot_refresh();
        self.poll_enjin_matrix_metrics();
        self.poll_mining_loop_sound();
        self.maybe_start_hf85_auto_catchup_sync();
        self.poll_hf85_catchup_completion();
        self.hf134_record_sync_status();

        if !self.initial_loading && self.pending_start_mining_on_open {
            self.pending_start_mining_on_open = false;
            if self.miner.is_none() && !self.prefs.payout_address.trim().is_empty() {
                let mode = self.pending_start_mining_mode;
                self.start_mining_from_auto_mode(mode, "startup auto-mining");
            }
        }

        if !self.initial_loading {
            if let Some(plan) = self.mining_restart_plan.clone() {
                if Instant::now() >= plan.at
                    && self.miner.is_none()
                    && !self.manual_stop_requested
                    && self.update_dialog.status != UpdateStatus::Ready
                    && self.update_dialog.status != UpdateStatus::Installing
                    && self.mining_intent.as_ref() == Some(&plan.mode)
                {
                    // HF131: only controller ownership, explicit user intent,
                    // and update state gate a restart here. A cached peer height
                    // or a background probe is not a mining veto. The new
                    // controller obtains the canonical writer and runs all
                    // network/template/submit guards before it can hash.
                    self.mining_restart_plan = None;
                    self.auto_restart_mining_at = None;
                    match plan.mode {
                        MinerRunMode::Solo { payout_address } => self.start_solo_mining_with_payout(payout_address),
                        MinerRunMode::Pool { pool_id, miner_address } if !pool_id.trim().is_empty() => {
                            self.start_pool_mining_with_address(pool_id, miner_address)
                        }
                        MinerRunMode::Pool { .. } => {
                            self.mining_intent = None;
                            self.desired_pool_mining_pool_id.clear();
                            self.last_error = Some(
                                "Pool resume was cancelled because its typed Pool intent had no valid pool ID. QUB Core did not fall back to Solo."
                                    .to_string(),
                            );
                        }
                    }
                }
            }
        }

        // Keep mining performance first: address-activity scans are expensive on mainnet.
        // The UI stays responsive by refreshing snapshots less aggressively and doing tx-status checks in a worker thread.
        let refresh_every = if self.miner.is_some() || matches!(self.mining_phase, MiningPhase::Preparing | MiningPhase::Mining) {
            // HF72/v1.5.8: snapshot refresh can scan wallet/activity/pool state.
            // Do not steal cycles from active hashing every few seconds.
            Duration::from_secs(20)
        } else if self.send_dialog.status == SendDialogStatus::Pending || self.qns_dialog.status == QnsDialogStatus::Pending || self.conversion_dialog.status == SendDialogStatus::Pending || self.pool_dialog.status == SendDialogStatus::Pending {
            Duration::from_secs(8)
        } else {
            Duration::from_secs(15)
        };
        if self.hf86_force_quick_snapshot || self.last_refresh.elapsed() >= refresh_every {
            self.start_background_snapshot_refresh();
        }
        if self.last_enjin_metrics_refresh.elapsed() >= Duration::from_secs(ENJIN_MATRIX_METRICS_REFRESH_SECS) {
            self.start_enjin_matrix_metrics_fetch();
        }
        if !self.eth_wallets.wallets.is_empty() && !self.eth_balance_in_flight {
            let refresh_due = self.eth_balances.updated_at.map(|t| t.elapsed() >= Duration::from_secs(45)).unwrap_or(true);
            if refresh_due { self.start_ethereum_balance_refresh(); }
        }
        if self.prefs.auto_sync_wallet_balances && !self.wallet_sync_in_flight {
            let interval = self.prefs.auto_sync_wallet_interval_secs.clamp(5, 600);
            if self.last_wallet_sync.elapsed() >= Duration::from_secs(interval) {
                self.start_wallet_sync(false);
            }
        }

        if self.last_theme_applied != self.prefs.theme {
            apply_theme(ctx, &self.prefs.theme);
            apply_visual_tuning(ctx);
            self.last_theme_applied = self.prefs.theme.clone();
        }
        self.record_status_history();
        self.save_prefs_if_needed();

        let active_ui = self.initial_loading
            || self.miner.is_some()
            || matches!(self.mining_phase, MiningPhase::Preparing | MiningPhase::Mining)
            || self.benchmark_running
            || self.update_check_in_flight
            || self.tx_status_in_flight
            || self.eth_balance_in_flight
            || self.eth_send_rx.is_some()
            || self.wallet_create_in_flight
            || self.send_qns_resolve_in_flight
            || self.pool_rx.is_some()
            || self.library_state_in_flight
            || matches!(self.update_dialog.status, UpdateStatus::Ready | UpdateStatus::Installing | UpdateStatus::Checking);
        let repaint_ms = if active_ui { 160 } else { 900 };
        ctx.request_repaint_after(Duration::from_millis(repaint_ms));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.initial_loading {
            egui::CentralPanel::default()
                .frame(egui::Frame::default().fill(egui::Color32::BLACK))
                .show_inside(ui, |ui| self.ui_opening_splash(ui));
            return;
        }
        egui::Panel::top("top_bar").show_inside(ui, |ui| self.ui_header(ui));
        egui::Panel::bottom("status_bar").show_inside(ui, |ui| self.ui_status(ui));
        self.ui_wallet_security(ui.ctx());
        if !self.prefs.setup_complete {
            egui::CentralPanel::default().show_inside(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.ui_setup_wizard(ui));
            });
            return;
        }
        egui::Panel::left("settings_panel")
            .resizable(false)
            .default_size(360.0)
            .show_inside(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.ui_controls(ui));
            });
        let balances_w = if self.right_balances_collapsed { 172.0 } else { 290.0 };
        let activity_w = if self.right_activity_collapsed { 184.0 } else { 430.0 };
        let edge_w = 34.0 * 3.0 + 18.0;
        let right_width: f32 = f32::clamp(balances_w + activity_w + edge_w, 390.0_f32, 860.0_f32);
        egui::Panel::right("wallet_activity_panel")
            .resizable(false)
            .default_size(right_width)
            .width_range(right_width..=right_width)
            .show_inside(ui, |ui| {
                let max_h = ui.available_height();
                let spacing = ui.spacing().item_spacing.x;
                ui.horizontal_top(|ui| {
                    let balance_icon = if self.right_balances_collapsed { "to-left" } else { "to-right" };
                    let balance_fallback = if self.right_balances_collapsed { "<" } else { ">" };
                    let resp = self.ui_tall_icon_button(ui, balance_icon, balance_fallback, "Collapse/expand Address balances only", max_h.min(62.0));
                    if resp.clicked() {
                        self.right_balances_collapsed = !self.right_balances_collapsed;
                    }

                    ui.allocate_ui_with_layout(
                        egui::vec2(balances_w, max_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("address_balances_scroll")
                                .auto_shrink([false, false])
                                .max_height(max_h)
                                .show(ui, |ui| {
                                    ui.set_min_width(balances_w - 10.0);
                                    if self.right_balances_collapsed { self.ui_address_balances_compact(ui); }
                                    else { self.ui_address_balances(ui); }
                                });
                        },
                    );

                    ui.add_space(spacing * 0.5);
                    let activity_icon = if self.right_activity_collapsed { "to-left" } else { "to-right" };
                    let activity_fallback = if self.right_activity_collapsed { "<" } else { ">" };
                    let resp = self.ui_tall_icon_button(ui, activity_icon, activity_fallback, "Collapse/expand Address Activity only", max_h.min(62.0));
                    if resp.clicked() { self.right_activity_collapsed = !self.right_activity_collapsed; }
                    ui.add_space(spacing * 0.5);

                    ui.allocate_ui_with_layout(
                        egui::vec2(activity_w, max_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("address_activity_scroll")
                                .auto_shrink([false, false])
                                .max_height(max_h)
                                .show(ui, |ui| {
                                    ui.set_min_width(activity_w - 10.0);
                                    if self.right_activity_collapsed { self.ui_address_activity_compact(ui); }
                                    else { self.ui_address_activity(ui); }
                                });
                        },
                    );

                    ui.add_space(spacing * 0.5);
                    let full_collapsed = self.right_balances_collapsed && self.right_activity_collapsed;
                    let full_icon = if full_collapsed { "full-to-left" } else { "full-to-right" };
                    let full_fallback = if full_collapsed { "<<" } else { ">>" };
                    let resp = self.ui_tall_icon_button(ui, full_icon, full_fallback, "Full collapse/expand both right panels", max_h.min(62.0));
                    if resp.clicked() {
                        if full_collapsed {
                            self.right_balances_collapsed = false;
                            self.right_activity_collapsed = false;
                        } else {
                            self.right_balances_collapsed = true;
                            self.right_activity_collapsed = true;
                        }
                    }
                });
            });
        egui::CentralPanel::default().show_inside(ui, |ui| {
            egui::ScrollArea::both()
                .id_salt("main_dashboard_scroll_both")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_width(980.0);
                    self.ui_dashboard(ui);
                });
        });
        self.ui_send_window(ui.ctx());
        self.ui_conversion_window(ui.ctx());
        self.ui_qub_jin_window(ui.ctx());
        self.ui_buy_jin_window(ui.ctx());
        self.ui_ethereum_send_dialog_window(ui.ctx());
        self.ui_usdj_vault_dialog_window_hf107(ui.ctx());
        self.ui_qr_scan_window(ui.ctx());
        self.ui_import_key_window(ui.ctx());
        self.ui_qns_window(ui.ctx());
        self.ui_pools_window(ui.ctx());
        self.ui_pool_create_window(ui.ctx());
        self.ui_pool_manage_window(ui.ctx());
        self.ui_library_window(ui.ctx());
        self.ui_update_window(ui.ctx());
    }
}

impl QubCoreApp {
    fn tr(&self, en: &'static str, _el: &'static str) -> &'static str {
        // v1.5.2 safety: localization is temporarily disabled.
        // The v1.2.2 language layer rendered mojibake on some Windows systems.
        en
    }

    fn ui_language_combo(&mut self, ui: &mut egui::Ui) {
        let before = self.prefs.language;
        let selected = format!("{} ({})", self.prefs.language.label(), self.prefs.language.code());
        egui::ComboBox::from_label(self.tr("Language", "Language"))
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for lang in UiLanguage::ALL {
                    let selected = self.prefs.language == lang;
                    let resp = ui.horizontal(|ui| {
                        self.ui_icon(ui, lang.flag_icon(), 16.0);
                        ui.selectable_label(selected, format!("{} ({})", lang.label(), lang.code()))
                    }).inner;
                    if resp.clicked() { self.prefs.language = lang; }
                }
            });
        if self.prefs.language != before { self.prefs_dirty = true; }
        ui.small("Language is auto-selected only during fresh setup and then kept in settings.");
    }


    fn ui_opening_splash(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let progress = self.sync_progress_fraction();
        let percent = (progress * 100.0).round() as u32;
        let local = self.snapshot.height;
        let known = self.best_known_network_height();
        let rate = hf132_recent_sync_rate(self.sync_progress_rate_bps, self.sync_progress_last_sample.elapsed());
        let progress_detail = if known > local {
            let remaining = known.saturating_sub(local);
            let rate_extra = if rate > 0.01 {
                let bpm = rate * 60.0;
                let eta_secs = (remaining as f32 / rate).max(1.0);
                let eta = if eta_secs < 90.0 { format!("{:.0}s", eta_secs) } else { format!("{:.1}m", eta_secs / 60.0) };
                format!(" | {:.1} block(s)/min | ETA {eta}", bpm)
            } else {
                " | measuring live rate".to_string()
            };
            format!("local #{local} -> known #{known} | {remaining} block(s) remaining{rate_extra}")
        } else if known > 0 {
            if self.same_height_network_tip_conflict() {
                format!("local #{local} matches observed height; tip hash differs | canonical verification pending")
            } else {
                format!("local #{local} matches last observed height | checking peer freshness")
            }
        } else {
            "discovering official/peer tip".to_string()
        };
        let message = if !self.status_line.trim().is_empty() && self.status_line != "Ready." {
            self.status_line.as_str()
        } else {
            "Loading the local wallet and chain view; waiting for the first completed read."
        };

        ui.allocate_ui_at_rect(rect, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((rect.height() * 0.06).max(24.0));
                // Render the brand as text; legacy installations can still contain
                // an opening-banner.png with the former name baked into its pixels.
                if let Some(texture) = &self.logo {
                    let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(118.0, 118.0));
                    ui.add(egui::Image::from_texture(sized).corner_radius(16));
                }
                ui.add_space(20.0);
                ui.label(egui::RichText::new(app_title()).size(72.0).strong().color(egui::Color32::WHITE));
                ui.add_space(12.0);
                ui.label(egui::RichText::new(APP_VERSION).size(30.0).strong().color(egui::Color32::WHITE));
                ui.add_space(32.0);
                ui.label(egui::RichText::new(message).size(17.0).color(egui::Color32::WHITE));
                ui.add_space(28.0);

                let bar_w = (rect.width() * 0.86).min(1500.0);
                let bar_h = 38.0;
                let (bar_rect, _) = ui.allocate_exact_size(egui::vec2(bar_w, bar_h), egui::Sense::hover());
                let painter = ui.painter();
                let orange = egui::Color32::from_rgb(255, 148, 20);
                painter.rect_stroke(bar_rect, 0.0, egui::Stroke::new(4.0, orange), egui::StrokeKind::Inside);
                let fill_w = (bar_rect.width() * progress).clamp(0.0, bar_rect.width());
                let fill_rect = egui::Rect::from_min_size(bar_rect.min, egui::vec2(fill_w, bar_rect.height()));
                if fill_w > 8.0 { painter.rect_filled(fill_rect.shrink(4.0), 0.0, orange); }
                painter.text(bar_rect.center(), egui::Align2::CENTER_CENTER, format!("{}%", percent), egui::FontId::proportional(30.0), egui::Color32::WHITE);
                ui.add_space(10.0);
                ui.label(egui::RichText::new(progress_detail).size(15.0).color(egui::Color32::WHITE));
            });
        });
    }

    fn ui_header(&mut self, ui: &mut egui::Ui) {
        egui::Frame::default().inner_margin(egui::Margin::same(14)).show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(texture) = &self.logo {
                    let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(54.0, 54.0));
                    ui.add(egui::Image::from_texture(sized).corner_radius(10));
                } else {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(54.0, 54.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 25.0, ui.visuals().selection.bg_fill);
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "Q", egui::FontId::proportional(26.0), ui.visuals().strong_text_color());
                }
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(APP_TITLE).size(32.0).strong().italics());
                        ui.add_space(10.0);
                        ui.label(egui::RichText::new(self.version_network_label()).size(16.0).weak());
                    });
                    ui.small("Local wallet protection • QUB mainnet");
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Wallet security").clicked() { self.wallet_security.open = true; }
                    let (status, color) = self.mining_header_status();
                    ui.label(
                        egui::RichText::new(status)
                            .size(16.0)
                            .strong()
                            .color(color),
                    );
                    ui.add_space(12.0);
                    let button_text = update_button_caption(&self.update_dialog);
                    let update_response = if matches!(self.update_dialog.status, UpdateStatus::Ready) {
                        self.ui_icon_button(ui, "updates-available", &button_text)
                    } else {
                        ui.button(button_text)
                    };
                    if update_response.clicked() {
                        self.update_dialog.open = true;
                    }
                    ui.add_space(8.0);
                    self.ui_explorer_url_button(ui, QUB_EXPLORER_URL, "Open QUB Explorer main page");
                });
            });
        });
    }

    fn ui_setup_wizard(&mut self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
        ui.vertical_centered(|ui| {
            ui.label(egui::RichText::new("QUB Core setup").size(34.0).strong().italics());
            ui.label(egui::RichText::new("Full node and solo miner. The installer handles normal setup.").size(15.0).weak());
        });
        ui.add_space(18.0);
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(18)).show(ui, |ui| {
            ui.heading("1. Network channel");
            ui.add_space(8.0);
            self.prefs.setup_profile = default_setup_profile();
            ui.label(format!("This installer is configured for {}.", if build_channel() == "testnet" { "Testnet" } else { "Mainnet" }));
            ui.small("Mainnet and Testnet are separate apps. Switching networks inside one app is disabled to prevent accidental cross-network mistakes.");
            ui.add_space(14.0);

            ui.heading("2. Automatic peer discovery");
            ui.add_space(8.0);
            ui.label("No IP addresses, no bootstrap mode, no command files.");
            ui.small(match self.prefs.setup_profile {
                SetupProfile::RegtestLan => "LAN rehearsal uses automatic UDP peer discovery. Start QUB-Core.exe on every mini-PC; they find each other on the same LAN.",
                SetupProfile::Testnet => "Testnet uses built-in public DNS seed domains plus peer exchange. Users do not enter seed IPs.",
                SetupProfile::Mainnet => "Mainnet uses built-in official DNS seed domains plus peer exchange. Users do not enter seed IPs.",
            });
            ui.add_space(8.0);
            self.prefs.setup_listen_for_peers = true;
            ui.label("Peer connections: enabled automatically");
            ui.small("QUB Core runs an embedded full P2P node in the background while the GUI is open.");
            ui.add_space(14.0);

            ui.heading("3. Ready-to-run Windows app");
            ui.add_space(8.0);
            ui.label("The installer creates the normal QUB Core entry point.");
            ui.small("Advanced CLI tools stay available under tools\\ for operators only.");
            ui.add_space(14.0);

            ui.horizontal(|ui| {
                if ui.button(egui::RichText::new("Start QUB Core").strong()).clicked() {
                    self.complete_setup_wizard();
                }
                if ui.button("Reset setup").clicked() {
                    self.prefs.setup_complete = false;
                    self.prefs_dirty = true;
                    self.status_line = "Setup wizard reset.".to_string();
                }
            });
        });
    }

    fn ui_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let arrow = if self.prefs.left_mining_controls_expanded { "v" } else { ">" };
            if ui.small_button(arrow).on_hover_text("Expand/collapse Mining controls").clicked() {
                self.prefs.left_mining_controls_expanded = !self.prefs.left_mining_controls_expanded;
                self.prefs_dirty = true;
            }
            let label_response = ui.horizontal(|ui| {
                self.ui_mining_controls_header_hf99(ui);
            }).response;
            if label_response.clicked() {
                self.prefs.left_mining_controls_expanded = !self.prefs.left_mining_controls_expanded;
                self.prefs_dirty = true;
            }
        });
        if self.prefs.left_mining_controls_expanded {
            ui.add_space(4.0);
            let mining = self.miner.is_some();
            let resume_pending = self.mining_restart_plan.is_some();
            let pool_mining = matches!(
                self.miner
                    .as_ref()
                    .map(|miner| &miner.mode)
                    .or_else(|| self.mining_restart_plan.as_ref().map(|plan| &plan.mode)),
                Some(MinerRunMode::Pool { .. })
            );
            if resume_pending {
                self.ui_icon_button_enabled(
                    ui,
                    false,
                    "start-mining",
                    self.tr("Start solo mining", "Start solo mining"),
                );
                ui.small(if pool_mining {
                    "Pool mining is paused for Sync/Repair; the same Pool resume is pending. Stop mining cancels the resume."
                } else {
                    "Solo mining is paused for Sync/Repair; its acknowledged resume is pending. Stop mining cancels the resume."
                });
                if self
                    .ui_icon_button_sized(
                        ui,
                        "stop-mining",
                        self.tr("Cancel mining resume", "Cancel mining resume"),
                        22.0,
                    )
                    .clicked()
                {
                    self.stop_mining();
                }
            } else if !mining {
                if self.ui_icon_button_sized(ui, "start-mining", self.tr("Start solo mining", "Start solo mining"), 22.0).clicked() {
                    self.start_mining();
                }
            } else if !pool_mining {
                if self.ui_icon_button_sized(ui, "stop-mining", self.tr("Stop mining", "Stop mining"), 22.0).clicked() {
                    self.stop_mining();
                }
            } else {
                self.ui_icon_button_enabled(ui, false, "start-mining", self.tr("Start solo mining", "Start solo mining"));
                ui.small("Solo mining is disabled while pool mining is running.");
            }

            ui.add_space(10.0);
            ui.label(self.tr("Payout address", "Payout address"));
            ui.horizontal(|ui| {
                if ui.text_edit_singleline(&mut self.prefs.payout_address).changed() {
                    self.prefs_dirty = true;
                    self.update_runtime_identity();
                    self.qr_cache_address.clear();
                    self.qr_cache_texture = None;
                }
                let qr_resp = if let Some(texture) = self.icons.get("qr", ui.visuals().dark_mode) {
                    let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(16.0, 16.0));
                    ui.add(egui::Button::image_and_text(egui::Image::from_texture(sized), ""))
                } else {
                    ui.button("QR")
                };
                if qr_resp.hovered() {
                    self.qr_hover_until = Some(Instant::now() + Duration::from_secs(1));
                    self.qr_hover_address = self.prefs.payout_address.clone();
                }
                if self.ui_icon_button(ui, "sync", "Sync").clicked() {
                    self.start_wallet_sync(true);
                }
                if ui.add_enabled(matches!(self.snapshot.network.as_str(), "mainnet" | "testnet"), egui::Button::new("Repair from official seed")).clicked() {
                    self.status_line = "Repairing from official seed snapshot/tail with HF110 deep official repair...".to_string();
                    self.start_wallet_sync(true);
                }
            });
            let payout_for_qr = self.prefs.payout_address.clone();
            self.ui_address_qr_hover(ui.ctx(), &payout_for_qr);
            if let Some(warning) = qub_payout_address_warning(self.prefs.payout_address.trim(), &self.snapshot.address_prefix) {
                ui.colored_label(egui::Color32::from_rgb(255, 95, 95), warning);
            }
            if self.initial_loading || self.wallet_sync_in_flight || self.snapshot_in_flight {
                self.ui_sync_progress_bar_rows(ui, "Loading wallet, balances and chain tip", 2);
                ui.small("Balances may temporarily show 0 and payout address may be blank until the automatic background sync/repair finishes. No manual Sync/Repair is needed unless this stays stuck.");
            } else if self.prefs.payout_address.trim().is_empty() && self.snapshot.default_address.is_empty() {
                ui.small("No payout address is loaded yet. Create/import a wallet or paste any public qub1... / .qub address before mining.");
            }
            if let Some(miner) = &self.miner {
                if miner.mode.payout_address() != self.prefs.payout_address.trim() {
                    ui.small(format!("Payout for this run: {}. Stop and Start to use a different destination.", miner.mode.payout_address()));
                }
            }
            ui.small("Pool mining is now the recommended default on mainnet. Solo mining is still available for advanced users, but pooled mining gives smaller miners smoother rewards.");

            ui.add_space(10.0);
            ui.separator();
            ui.horizontal(|ui| {
                self.ui_icon(ui, "pools", 18.0);
                ui.label(egui::RichText::new("Pools").strong());
            });
            self.ensure_pool_selection_from_last();
            let selected_pool_label = self.selected_pool()
                .map(|p| format!("Selected: {} ({})", &p.name, shorten_hash(&p.pool_id)))
                .unwrap_or_else(|| "No pool selected yet. Open Browse pools and choose Mine/Join first.".to_string());
            ui.small(selected_pool_label);
            ui.horizontal_wrapped(|ui| {
                if self.ui_icon_button(ui, "pools", "Browse / Create / Manage pools").clicked() {
                    self.open_pools_window();
                }
                let selected = self.pool_dialog.selected_pool_id.clone();
                let can_pool_mine = self.pool_activation_ready()
                    && self.snapshot.wallet_keys > 0
                    && !selected.trim().is_empty()
                    && self.pool_by_id(&selected).is_some()
                    && (!self.miner.is_some() || pool_mining);
                if pool_mining {
                    if self.ui_icon_button_enabled(ui, true, "stop-mining", "Stop pool mining").clicked() { self.stop_mining(); }
                } else if self.ui_icon_button_enabled(ui, can_pool_mine, "start-mining", "Start pool mining").clicked() {
                    self.start_pool_mining(selected);
                }
            });
            if self.snapshot.wallet_keys == 0 {
                ui.small("Pool mining needs a local wallet key so QUB Core can sign share proofs. Pool creation also needs spendable QUB.");
            } else if self.pool_dialog.selected_pool_id.trim().is_empty() {
                ui.small("Start pool mining stays disabled until you choose a pool. QUB Core will not auto-select Genesis or the first pool.");
            }

            ui.add_space(12.0);
            let old_cpu = self.prefs.cpu_percent;
            let old_cpu_override = self.prefs.cpu_worker_override;
            ui.horizontal(|ui| {
                self.ui_icon(ui, "cpu", 16.0);
                ui.add(
                    egui::Slider::new(&mut self.prefs.cpu_percent, 1..=100)
                        .text("CPU power %"),
                );
                ui.add(
                    egui::DragValue::new(&mut self.prefs.cpu_percent)
                        .range(1..=100)
                        .suffix("%"),
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("CPU worker override");
                let cpu_override_prefix = if self.prefs.cpu_worker_override == 0 {
                    "Auto "
                } else {
                    ""
                };
                ui.add(
                    egui::DragValue::new(&mut self.prefs.cpu_worker_override)
                        .speed(1.0)
                        .prefix(cpu_override_prefix),
                );
                ui.small("0 = automatic; any positive value is the requested exact worker count. CPU power % still controls worker duty.");
            });
            if self.prefs.cpu_percent != old_cpu
                || self.prefs.cpu_worker_override != old_cpu_override
            {
                if self.prefs.cpu_percent > old_cpu
                    || self.prefs.cpu_worker_override > old_cpu_override
                {
                    self.prefs.confirm_unrestricted_mining_risk = false;
                }
                self.prefs_dirty = true;
                self.apply_changed_mining_controls();
            }
            ui.horizontal(|ui| {
                let logical = logical_cpus();
                let (threads, duty) = resource_plan(
                    logical,
                    self.prefs.cpu_percent,
                    self.prefs.cpu_worker_override,
                );
                ui.small(format!(
                    "Plan: {threads} worker(s) on {logical} logical CPU(s), {duty}% duty"
                ));
            });
            ui.add_space(4.0);
            let old_gpu = self.prefs.gpu_percent;
            let old_gpu_override = self.prefs.gpu_work_items_override;
            ui.horizontal(|ui| {
                self.ui_icon(ui, "gpu", 16.0);
                ui.add(
                    egui::Slider::new(&mut self.prefs.gpu_percent, 0..=100)
                        .text("GPU power %"),
                );
                ui.add(
                    egui::DragValue::new(&mut self.prefs.gpu_percent)
                        .range(0..=100)
                        .suffix("%"),
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("GPU work-item override / device");
                ui.add(
                    egui::DragValue::new(&mut self.prefs.gpu_work_items_override)
                        .speed(4096.0),
                );
                ui.small("0 = stable auto-tuning. A positive value controls total requested range sizing; HF128 splits oversized ranges into continuous watchdog-safe OpenCL dispatches without capping total work.");
            });
            if self.prefs.gpu_percent != old_gpu
                || self.prefs.gpu_work_items_override != old_gpu_override
            {
                if self.prefs.gpu_percent > old_gpu
                    || self.prefs.gpu_work_items_override > old_gpu_override
                {
                    self.prefs.confirm_unrestricted_mining_risk = false;
                }
                self.prefs_dirty = true;
                self.apply_changed_mining_controls();
            }

            if hf127_unrestricted_mining_requested(&self.prefs) {
                egui::Frame::group(ui.style())
                    .fill(egui::Color32::from_rgb(64, 8, 8))
                    .stroke(egui::Stroke::new(1.5, egui::Color32::RED))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(
                                "HIGH-POWER / UNRESTRICTED MINING (85%+ OR ANY MANUAL OVERRIDE) CAN CAUSE EXTREME HEAT, FAN NOISE, BATTERY OR PSU STRESS, DRIVER CRASHES, SYSTEM INSTABILITY AND HARDWARE DAMAGE. MONITOR TEMPERATURES, POWER DELIVERY AND COOLING.",
                            )
                            .strong()
                            .color(egui::Color32::RED),
                        );
                        if ui
                            .checkbox(
                                &mut self.prefs.confirm_unrestricted_mining_risk,
                                "I understand the hardware and stability risks and explicitly authorize unrestricted mining power",
                            )
                            .changed()
                        {
                            self.prefs_dirty = true;
                        }
                    });
            }

            if self.gpu_device_options.is_empty() && self.gpu_device_last_scan.elapsed() > Duration::from_secs(15) {
                self.refresh_gpu_devices();
            }
            let before_gpu_selector = self.normalized_gpu_device_selector();
            ui.horizontal_wrapped(|ui| {
                ui.label("GPU device");
                let selected_text = self.gpu_selector_status_label();
                let options = self.gpu_device_options.clone();
                egui::ComboBox::from_id_salt("gpu_device_selector")
                    .selected_text(selected_text)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.prefs.gpu_device_selector, gpu_miner::GPU_DEVICE_ALL.to_string(), "All high-performance GPUs (default)");
                        ui.selectable_value(&mut self.prefs.gpu_device_selector, gpu_miner::GPU_DEVICE_ALL_DETECTED.to_string(), "All detected GPUs (experimental)");
                        for device in options {
                            ui.selectable_value(&mut self.prefs.gpu_device_selector, device.clone(), device);
                        }
                    });
                if ui.button("Rescan GPUs").clicked() {
                    self.refresh_gpu_devices();
                }
            });
            if self.normalized_gpu_device_selector() != before_gpu_selector {
                self.prefs_dirty = true;
                self.apply_changed_mining_controls();
            }
            if self.gpu_device_options.is_empty() {
                ui.small("No OpenCL GPU detected yet by the GUI scan. Mining can still try auto-detect at start; install/update GPU drivers if this remains empty.");
            } else {
                ui.small(format!("Detected {} OpenCL GPU device(s). Default All uses high-performance devices only; All detected GPUs is available for experimental hybrid/iGPU testing.", self.gpu_device_options.len()));
            }
            ui.small("OpenCL GPU mining is available. HF128 separates stable batch tuning from real active/idle GPU duty: 100% dispatches continuously, while lower values idle interruptibly in the requested ratio. Hybrid laptops default to the strongest GPU.");
        }

        egui::CollapsingHeader::new("Library")
            .default_open(false)
            .show(ui, |ui| {
                self.ui_heading_icon(ui, "list", "Library");
                ui.small("Global public on-chain posts, comments, and votes. Library data is public and permanent; delete creates a tombstone in the current view, but historical chain bytes remain immutable.");
                if self.ui_icon_button(ui, "list", "Browse global library").clicked() {
                    self.library_dialog.open = true;
                    self.library_dialog.tab = LibraryTab::Browse;
                    self.request_library_state_refresh(ui.ctx(), true);
                }
            });

        egui::CollapsingHeader::new("Create / import address")
            .default_open(false)
            .show(ui, |ui| {
                self.ui_heading_icon(ui, "wallet-address", "Create / import address");
                ui.small("Manage addresses by chain. QUB Chain wallet actions are live; Ethereum and Enjin wallet support is shown as roadmap UI for future bridge/smart-contract flows.");
                ui.add_space(6.0);

                egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        self.ui_icon(ui, "qub", 22.0);
                        ui.label(egui::RichText::new("QUB Chain").strong());
                    });
                    ui.small("Encrypt and unlock your QUB wallet before creating or importing an address.");
                    if ui.button("QUB wallet security").clicked() { self.wallet_security.open=true; self.wallet_security.ethereum=false; }
                    ui.horizontal_wrapped(|ui| {
                        if self.ui_icon_button_enabled(ui, !self.wallet_create_in_flight, "wallet-address", if self.wallet_create_in_flight { "Creating address..." } else { "Create QUB address" }).clicked() {
                            self.create_wallet_address();
                        }
                        if self.ui_icon_button(ui, "import-private-key", "Import QUB private key").clicked() {
                            self.open_import_key_dialog();
                        }
                        if ui.button("Use QUB wallet default").clicked() {
                            if self.snapshot.default_address.is_empty() {
                                self.last_error = Some("Wallet has no default address yet.".to_string());
                            } else {
                                self.prefs.payout_address = self.snapshot.default_address.clone();
                                self.prefs_dirty = true;
                                self.update_runtime_identity();
                            }
                        }
                    });
                    if self.snapshot.wallet_keys == 0 {
                        ui.small("Send/Register actions appear in Address balances after this Core has a local QUB wallet key. Receivers only need a public address.");
                    }
                });

                ui.add_space(8.0);
                self.ui_ethereum_wallets_section_hf102(ui);

                ui.add_space(8.0);
                egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        self.ui_icon(ui, "enj", 22.0);
                        ui.label(egui::RichText::new("Enjin Matrixchain").strong());
                    });
                    ui.small("Future wallet support for JIN Token / Enjin Matrixchain bridge flows. Disabled until the bridge is live.");
                    ui.horizontal_wrapped(|ui| {
                        self.ui_icon_button_enabled(ui, false, "wallet-address", "Create Enjin wallet");
                        self.ui_icon_button_enabled(ui, false, "import-private-key", "Import Enjin wallet");
                        self.ui_icon_button_enabled(ui, false, "jin-token", "Link JIN Token wallet");
                    });
                });
            });

        egui::CollapsingHeader::new("Danger zone")
            .default_open(false)
            .show(ui, |ui| {
                self.ui_icon_label(ui, "danger-zone", "Danger zone");
                ui.checkbox(&mut self.delete_private_key_confirm, "I understand deletion removes local private keys from wallet.json and cannot recover funds without backup");
                if self.ui_icon_button_enabled(ui, self.delete_private_key_confirm, "delete-local-private-keys", "Delete local private key(s)").clicked() {
                    self.delete_local_private_keys();
                }
                ui.small("Deletion removes keys from the active wallet. Backups and SSD remnants may still contain them.");
            });

        egui::CollapsingHeader::new("Benchmark")
            .default_open(false)
            .show(ui, |ui| {
                self.ui_heading_icon(ui, "benchmark", self.tr("Benchmark", "Benchmark"));
                ui.add(egui::Slider::new(&mut self.prefs.benchmark_seconds, 1..=30).text("seconds"));
                if ui.button(if self.benchmark_running { "Benchmark running..." } else { "Run benchmark" }).clicked() {
                    self.start_benchmark();
                }
                if let Some(result) = &self.benchmark_result { ui.label(result); }
            });

        egui::CollapsingHeader::new("Settings")
            .default_open(false)
            .show(ui, |ui| {
                self.ui_heading_icon(ui, "settings", self.tr("Settings", "Settings"));
                ui.label(self.tr("Config file", "Config file"));
                ui.horizontal(|ui| {
                    if ui.text_edit_singleline(&mut self.prefs.config_path).changed() { self.prefs_dirty = true; }
                    if ui.button(self.tr("Reload", "Reload")).clicked() { self.start_background_snapshot_refresh(); }
                });
                ui.small(format!("Network channel: {}. Mainnet and Testnet use separate installed apps; network switching inside one app is disabled to prevent mistakes.", build_channel()));
                let before_theme = self.prefs.theme.clone();
                egui::ComboBox::from_label(self.tr("Theme", "Theme"))
                    .selected_text(format!("{:?}", self.prefs.theme))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.prefs.theme, ThemeChoice::Dark, "Dark");
                        ui.selectable_value(&mut self.prefs.theme, ThemeChoice::Light, "Light");
                        ui.selectable_value(&mut self.prefs.theme, ThemeChoice::System, "System");
                    });
                if self.prefs.theme != before_theme { self.prefs_dirty = true; }
                self.ui_language_combo(ui);

                let mut auto_start = self.prefs.auto_start_windows;
                if ui.checkbox(&mut auto_start, "Auto start on Windows login").changed() { self.set_auto_start(auto_start); }
                if ui.checkbox(&mut self.prefs.start_mining_on_open, "Start mining when app opens").changed() { self.prefs_dirty = true; }
                ui.indent("start_mining_on_open_mode", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Mode");
                        if ui.radio_value(&mut self.prefs.start_mining_on_open_mode, AutoMiningMode::Solo, "Solo").changed() { self.prefs_dirty = true; }
                        let pool_label = self.auto_mining_mode_label(AutoMiningMode::Pool);
                        if ui.radio_value(&mut self.prefs.start_mining_on_open_mode, AutoMiningMode::Pool, pool_label).changed() { self.prefs_dirty = true; }
                    });
                    ui.small("QUB Core first-run post-update auto restart defaults to Pool when you already have a selected/joined pool, otherwise Solo. Normal app-open mode still follows your saved choice.");
                });
                self.prefs.allow_isolated_regtest_mining = false;
                ui.small("Mining is blocked until QUB Core discovers at least one reachable peer. This prevents accidental private forks.");
                if ui.checkbox(&mut self.prefs.sound_enabled, "Sound when block is mined").changed() { self.prefs_dirty = true; }
                if ui.checkbox(&mut self.prefs.network_sound_enabled, "Sound when network mines a block").changed() { self.prefs_dirty = true; }
                if ui.checkbox(&mut self.prefs.mining_loop_sound_enabled, "Mining loop sound while hashing").changed() { self.prefs_dirty = true; }
                if ui.checkbox(&mut self.prefs.visual_enabled, "Visual mined-block card").changed() { self.prefs_dirty = true; }
                if ui.checkbox(&mut self.prefs.auto_sync_wallet_balances, "Auto sync wallet balances").changed() { self.prefs_dirty = true; }
                if self.prefs.auto_sync_wallet_balances {
                    ui.horizontal(|ui| {
                        ui.label("Sync interval seconds");
                        if ui.add(egui::DragValue::new(&mut self.prefs.auto_sync_wallet_interval_secs).range(5..=600)).changed() { self.prefs_dirty = true; }
                    });
                    ui.small("Manual Sync is still available next to the payout address. Default is off to avoid extra network load on early mainnet.");
                }
            });
    }



    fn selected_ethereum_wallet(&self) -> Option<EthereumWalletEntry> {
        if self.eth_wallets.wallets.is_empty() { return None; }
        let idx = self.eth_wallets.selected_index.min(self.eth_wallets.wallets.len().saturating_sub(1));
        self.eth_wallets.wallets.get(idx).cloned()
    }

    fn save_ethereum_wallets(&mut self) {
        let result=if let Some(error)=&self.eth_wallet_load_error {Err(anyhow::anyhow!("Ethereum wallet is unavailable: {error}"))} else {save_ethereum_wallet_book(&self.eth_wallets)};
        match result {
            Ok(book)=>{self.eth_wallets=book;self.eth_wallet_dialog.message="Encrypted Ethereum wallet saved. Create a new backup after adding keys.".into();}
            Err(err)=>{self.last_error=Some(format!("Ethereum wallet save failed: {err:#}"));self.reload_ethereum_public_book();}
        }
    }
    fn add_ethereum_wallet(&mut self,entry:EthereumWalletEntry)->Result<()> {
        if let Some(error)=&self.eth_wallet_load_error {anyhow::bail!("Ethereum wallet is unavailable: {error}");}
        let mut book=self.eth_wallets.clone();
        if book.wallets.iter().any(|w|w.address.eq_ignore_ascii_case(&entry.address)) {anyhow::bail!("This address is already in your wallet");}
        book.wallets.push(entry);book.selected_index=book.wallets.len()-1;
        self.eth_wallets=save_ethereum_wallet_book(&book)?;
        self.eth_wallet_dialog.message="Address saved in the encrypted wallet. Create a fresh encrypted backup before receiving funds.".into();
        self.start_ethereum_balance_refresh();Ok(())
    }
    fn create_ethereum_wallet_hf102(&mut self) {
        let result=generate_ethereum_wallet_entry(self.eth_wallet_dialog.import_label.trim()).and_then(|entry|self.add_ethereum_wallet(entry));
        if let Err(error)=result {self.last_error=Some(format!("Create Ethereum wallet: {error:#}"));self.wallet_security.open=true;self.wallet_security.ethereum=true;}
    }
    fn import_ethereum_wallet_hf102(&mut self) {
        let result=ethereum_wallet_entry_from_private_key(self.eth_wallet_dialog.import_private_key.trim(),self.eth_wallet_dialog.import_label.trim()).and_then(|entry|self.add_ethereum_wallet(entry));
        if let Err(error)=result {self.last_error=Some(format!("Import Ethereum wallet: {error:#}"));}
        else {self.eth_wallet_dialog.import_private_key.zeroize();}
    }

    fn start_ethereum_balance_refresh(&mut self) {
        // Compile-time fixture isolation; absent from production builds.
        if cfg!(feature = "hf189-review") { return; }
        if self.eth_balance_in_flight { return; }
        let Some(wallet) = self.selected_ethereum_wallet() else { return; };
        let rpc = self.eth_wallets.rpc_url.trim().to_string();
        let usdj_contract = self.fiatj_token_contract_hf108(StablecoinFamily::Usd);
        let vault_contract = self.fiatj_vault_contract_hf108(StablecoinFamily::Usd);
        let usdt_contract = self.ethereum_asset_contract_hf107(EthereumAsset::Usdt).unwrap_or_else(|| ETHEREUM_USDT_ADDRESS.to_string());
        let usdc_contract = self.ethereum_asset_contract_hf107(EthereumAsset::Usdc).unwrap_or_else(|| ETHEREUM_USDC_ADDRESS.to_string());
        let eurj_contract = self.fiatj_token_contract_hf108(StablecoinFamily::Eur);
        let eur_vault_contract = self.fiatj_vault_contract_hf108(StablecoinFamily::Eur);
        let eurc_contract = self.ethereum_asset_contract_hf107(EthereumAsset::Eurc).unwrap_or_default();
        let eurs_contract = self.ethereum_asset_contract_hf107(EthereumAsset::Eurs).unwrap_or_default();
        let xauj_contract = self.fiatj_token_contract_hf108(StablecoinFamily::Gold);
        let xau_vault_contract = self.fiatj_vault_contract_hf108(StablecoinFamily::Gold);
        let paxg_contract = self.ethereum_asset_contract_hf107(EthereumAsset::Paxg).unwrap_or_default();
        let xaut_contract = self.ethereum_asset_contract_hf107(EthereumAsset::Xaut).unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        self.eth_balance_rx = Some(rx);
        self.eth_balance_in_flight = true;
        self.eth_balances.status = format!("Refreshing Ethereum balances for {}...", shorten_eth_address(&wallet.address));
        thread::spawn(move || {
            let result = fetch_ethereum_balances_hf108(&rpc, &wallet.address, &usdt_contract, &usdc_contract, &usdj_contract, &vault_contract, &eurc_contract, &eurs_contract, &eurj_contract, &eur_vault_contract, &paxg_contract, &xaut_contract, &xauj_contract, &xau_vault_contract);
            match result {
                Ok((eth, usdt, usdc, usdj_eth, usdt_reserve, usdc_reserve, eurc, eurs, eurj_eth, eurc_reserve, eurs_reserve, paxg, xaut, xauj_eth, paxg_reserve, xaut_reserve, reserve_status, eur_reserve_status, gold_reserve_status, status)) => {
                    let _ = tx.send(EthereumWalletEvent::Balance { eth, usdt, usdc, usdj_eth, usdt_reserve, usdc_reserve, eurc, eurs, eurj_eth, eurc_reserve, eurs_reserve, paxg, xaut, xauj_eth, paxg_reserve, xaut_reserve, reserve_status, eur_reserve_status, gold_reserve_status, status });
                }
                Err(err) => { let _ = tx.send(EthereumWalletEvent::Failed(format!("{err:#}"))); }
            }
        });
    }


    fn poll_ethereum_wallet_events(&mut self) {
        if let Some(rx) = &self.eth_balance_rx {
            match rx.try_recv() {
                Ok(EthereumWalletEvent::Balance { eth, usdt, usdc, usdj_eth, usdt_reserve, usdc_reserve, eurc, eurs, eurj_eth, eurc_reserve, eurs_reserve, paxg, xaut, xauj_eth, paxg_reserve, xaut_reserve, reserve_status, eur_reserve_status, gold_reserve_status, status }) => {
                    self.eth_balances.eth = eth;
                    self.eth_balances.usdt = usdt;
                    self.eth_balances.usdc = usdc;
                    self.eth_balances.usdj_eth = usdj_eth;
                    self.eth_balances.usdt_reserve = usdt_reserve;
                    self.eth_balances.usdc_reserve = usdc_reserve;
                    self.eth_balances.eurc = eurc;
                    self.eth_balances.eurs = eurs;
                    self.eth_balances.eurj_eth = eurj_eth;
                    self.eth_balances.eurc_reserve = eurc_reserve;
                    self.eth_balances.eurs_reserve = eurs_reserve;
                    self.eth_balances.paxg = paxg;
                    self.eth_balances.xaut = xaut;
                    self.eth_balances.xauj_eth = xauj_eth;
                    self.eth_balances.paxg_reserve = paxg_reserve;
                    self.eth_balances.xaut_reserve = xaut_reserve;
                    self.eth_balances.reserve_status = reserve_status;
                    self.eth_balances.eur_reserve_status = eur_reserve_status;
                    self.eth_balances.gold_reserve_status = gold_reserve_status;
                    self.eth_balances.status = status;
                    self.eth_balances.updated_at = Some(Instant::now());
                    self.eth_balance_in_flight = false;
                    self.eth_balance_rx = None;
                }
                Ok(EthereumWalletEvent::Failed(err)) => {
                    self.eth_balances.status = format!("Ethereum RPC refresh failed: {err}");
                    self.eth_balance_in_flight = false;
                    self.eth_balance_rx = None;
                }
                Ok(EthereumWalletEvent::SendCreated { .. }) | Ok(EthereumWalletEvent::UsdjActionCreated { .. }) => {}
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.eth_balances.status = "Ethereum balance worker disconnected.".to_string();
                    self.eth_balance_in_flight = false;
                    self.eth_balance_rx = None;
                }
            }
        }
        if let Some(rx) = &self.eth_send_rx {
            match rx.try_recv() {
                Ok(EthereumWalletEvent::SendCreated { txids, message }) => {
                    self.eth_send_dialog.status = SendDialogStatus::Pending;
                    self.eth_send_dialog.txid = txids.join(", ");
                    self.eth_send_dialog.message = message;
                    self.eth_send_rx = None;
                    self.last_success = Some("Ethereum transaction broadcast.".to_string());
                    self.start_ethereum_balance_refresh();
                }
                Ok(EthereumWalletEvent::Failed(err)) => {
                    self.eth_send_dialog.status = SendDialogStatus::Failed;
                    self.eth_send_dialog.message = err;
                    self.eth_send_rx = None;
                }
                Ok(EthereumWalletEvent::Balance { .. }) | Ok(EthereumWalletEvent::UsdjActionCreated { .. }) => {}
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.eth_send_dialog.status = SendDialogStatus::Failed;
                    self.eth_send_dialog.message = "Ethereum send worker disconnected.".to_string();
                    self.eth_send_rx = None;
                }
            }
        }

        if let Some(rx) = &self.usdj_vault_rx {
            match rx.try_recv() {
                Ok(EthereumWalletEvent::UsdjActionCreated { txids, message }) => {
                    self.usdj_vault_dialog.status = SendDialogStatus::Pending;
                    self.usdj_vault_dialog.txid = txids.join(", ");
                    self.usdj_vault_dialog.message = message;
                    self.usdj_vault_rx = None;
                    self.last_success = Some("USDJ vault transaction broadcast.".to_string());
                    self.start_ethereum_balance_refresh();
                }
                Ok(EthereumWalletEvent::Failed(err)) => {
                    self.usdj_vault_dialog.status = SendDialogStatus::Failed;
                    self.usdj_vault_dialog.message = err;
                    self.usdj_vault_rx = None;
                }
                Ok(EthereumWalletEvent::Balance { .. }) | Ok(EthereumWalletEvent::SendCreated { .. }) => {}
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.usdj_vault_dialog.status = SendDialogStatus::Failed;
                    self.usdj_vault_dialog.message = "USDJ vault worker disconnected.".to_string();
                    self.usdj_vault_rx = None;
                }
            }
        }
    }

    fn open_ethereum_send_dialog(&mut self, asset: EthereumAsset) {
        self.eth_send_dialog.open = true;
        self.eth_send_dialog.asset = asset;
        self.eth_send_dialog.status = SendDialogStatus::Editing;
        self.eth_send_dialog.message.clear();
        self.eth_send_dialog.txid.clear();
        if self.eth_send_dialog.amount.trim().is_empty() { self.eth_send_dialog.amount = "0".to_string(); }
    }

    fn start_ethereum_send_dialog(&mut self) {
        let wallet = match self.selected_ethereum_signing_wallet() {
            Ok(wallet)=>wallet,
            Err(error)=>{self.last_error=Some(format!("{error:#}"));self.wallet_security.open=true;self.wallet_security.ethereum=true;return;}
        };
        let rpc = self.eth_wallets.rpc_url.trim().to_string();
        let asset = self.eth_send_dialog.asset;
        let mode = self.eth_send_dialog.mode;
        let gas_price_gwei = self.eth_send_dialog.gas_price_gwei.trim().to_string();
        let chain_id = self.eth_wallets.chain_id;
        let token_contract = self.ethereum_asset_contract_hf107(asset);
        let jobs: Vec<(String, String)> = match mode {
            EthereumSendMode::Single => {
                let recipient = self.eth_send_dialog.recipient.trim().to_string();
                let amount = self.eth_send_dialog.amount.trim().to_string();
                if !is_valid_eth_address(&recipient) || amount.is_empty() {
                    self.eth_send_dialog.status = SendDialogStatus::Failed;
                    self.eth_send_dialog.message = "Valid 0x recipient and amount are required.".to_string();
                    return;
                }
                vec![(recipient, amount)]
            }
            EthereumSendMode::Multi => {
                let mut out = Vec::new();
                for (idx, row) in self.eth_send_dialog.multi_rows.iter().enumerate() {
                    let recipient = row.recipient.trim();
                    let amount = row.amount.trim();
                    if recipient.is_empty() && amount.is_empty() { continue; }
                    if !is_valid_eth_address(recipient) || amount.is_empty() {
                        self.eth_send_dialog.status = SendDialogStatus::Failed;
                        self.eth_send_dialog.message = format!("Invalid multi-send row {}. Use a valid 0x address and amount.", idx + 1);
                        return;
                    }
                    out.push((recipient.to_string(), amount.to_string()));
                }
                if out.is_empty() {
                    self.eth_send_dialog.status = SendDialogStatus::Failed;
                    self.eth_send_dialog.message = "Add at least one multi-send row.".to_string();
                    return;
                }
                if out.len() > 32 {
                    self.eth_send_dialog.status = SendDialogStatus::Failed;
                    self.eth_send_dialog.message = "Ethereum multi-send is capped at 32 separate transactions.".to_string();
                    return;
                }
                out
            }
        };
        if asset != EthereumAsset::Eth && token_contract.as_deref().map(|c| !is_valid_eth_address(c)).unwrap_or(true) {
            self.eth_send_dialog.status = SendDialogStatus::Failed;
            self.eth_send_dialog.message = format!("Paste a valid {} token contract before sending.", asset.symbol());
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.eth_send_rx = Some(rx);
        self.eth_send_dialog.status = SendDialogStatus::Sending;
        self.eth_send_dialog.message = format!("Signing and broadcasting {} {} transaction(s)...", jobs.len(), asset.symbol());
        thread::spawn(move || {
            match execute_ethereum_sends_hf102(&rpc, chain_id, &wallet, asset, token_contract.as_deref(), jobs, &gas_price_gwei) {
                Ok(txids) => {
                    let message = format!("Broadcast {} Ethereum transaction(s): {}", txids.len(), txids.iter().map(|t| shorten_eth_address(t)).collect::<Vec<_>>().join(", "));
                    let _ = tx.send(EthereumWalletEvent::SendCreated { txids, message });
                }
                Err(err) => { let _ = tx.send(EthereumWalletEvent::Failed(format!("{err:#}"))); }
            }
        });
    }


    fn ethereum_asset_contract_hf107(&self, asset: EthereumAsset) -> Option<String> {
        match asset {
            EthereumAsset::Eth => None,
            EthereumAsset::Usdt => {
                let c = self.prefs.eth_usdt_contract_override.trim();
                Some(if is_valid_eth_address(c) { c.to_string() } else { ETHEREUM_USDT_ADDRESS.to_string() })
            }
            EthereumAsset::Usdc => {
                let c = self.prefs.eth_usdc_contract_override.trim();
                Some(if is_valid_eth_address(c) { c.to_string() } else { ETHEREUM_USDC_ADDRESS.to_string() })
            }
            EthereumAsset::Usdj => {
                let c = self.prefs.eth_usdj_token_contract.trim();
                if is_valid_eth_address(c) { Some(c.to_string()) } else if is_valid_eth_address(ETHEREUM_USDJ_ADDRESS_DEFAULT) { Some(ETHEREUM_USDJ_ADDRESS_DEFAULT.to_string()) } else { None }
            }
            EthereumAsset::Eurc => {
                let c = self.prefs.eth_eurc_contract_override.trim();
                Some(if is_valid_eth_address(c) { c.to_string() } else { ETHEREUM_EURC_ADDRESS.to_string() })
            }
            EthereumAsset::Eurs => {
                let c = self.prefs.eth_eurs_contract_override.trim();
                Some(if is_valid_eth_address(c) { c.to_string() } else { ETHEREUM_EURS_ADDRESS.to_string() })
            }
            EthereumAsset::Eurj => {
                let c = self.prefs.eth_eurj_token_contract.trim();
                if is_valid_eth_address(c) { Some(c.to_string()) } else if is_valid_eth_address(ETHEREUM_EURJ_ADDRESS_DEFAULT) { Some(ETHEREUM_EURJ_ADDRESS_DEFAULT.to_string()) } else { None }
            }
            EthereumAsset::Paxg => {
                let c = self.prefs.eth_paxg_contract_override.trim();
                Some(if is_valid_eth_address(c) { c.to_string() } else { ETHEREUM_PAXG_ADDRESS.to_string() })
            }
            EthereumAsset::Xaut => {
                let c = self.prefs.eth_xaut_contract_override.trim();
                Some(if is_valid_eth_address(c) { c.to_string() } else { ETHEREUM_XAUT_ADDRESS.to_string() })
            }
            EthereumAsset::Xauj => {
                let c = self.prefs.eth_xauj_token_contract.trim();
                if is_valid_eth_address(c) { Some(c.to_string()) } else if is_valid_eth_address(ETHEREUM_XAUJ_ADDRESS_DEFAULT) { Some(ETHEREUM_XAUJ_ADDRESS_DEFAULT.to_string()) } else { None }
            }
        }
    }

    fn fiatj_token_contract_hf108(&self, family: StablecoinFamily) -> String {
        let custom = match family { StablecoinFamily::Usd => self.prefs.eth_usdj_token_contract.trim(), StablecoinFamily::Eur => self.prefs.eth_eurj_token_contract.trim(), StablecoinFamily::Gold => self.prefs.eth_xauj_token_contract.trim() };
        let default = match family { StablecoinFamily::Usd => ETHEREUM_USDJ_ADDRESS_DEFAULT, StablecoinFamily::Eur => ETHEREUM_EURJ_ADDRESS_DEFAULT, StablecoinFamily::Gold => ETHEREUM_XAUJ_ADDRESS_DEFAULT };
        if is_valid_eth_address(custom) { custom.to_string() } else { default.to_string() }
    }

    fn fiatj_vault_contract_hf108(&self, family: StablecoinFamily) -> String {
        let custom = match family { StablecoinFamily::Usd => self.prefs.eth_usdj_vault_contract.trim(), StablecoinFamily::Eur => self.prefs.eth_eurj_vault_contract.trim(), StablecoinFamily::Gold => self.prefs.eth_xauj_vault_contract.trim() };
        let default = match family { StablecoinFamily::Usd => ETHEREUM_USDJ_VAULT_ADDRESS_DEFAULT, StablecoinFamily::Eur => ETHEREUM_EURJ_VAULT_ADDRESS_DEFAULT, StablecoinFamily::Gold => ETHEREUM_XAUJ_VAULT_ADDRESS_DEFAULT };
        if is_valid_eth_address(custom) { custom.to_string() } else { default.to_string() }
    }

    fn fiatj_contracts_ready_hf108(&self, family: StablecoinFamily) -> bool {
        is_valid_eth_address(&self.fiatj_token_contract_hf108(family)) && is_valid_eth_address(&self.fiatj_vault_contract_hf108(family))
    }

    fn usdj_contracts_ready_hf107(&self) -> bool { self.fiatj_contracts_ready_hf108(StablecoinFamily::Usd) }

    fn open_usdj_vault_dialog_hf107(&mut self, mode: UsdjVaultMode, asset: EthereumAsset) {
        self.usdj_vault_dialog.open = true;
        self.usdj_vault_dialog.mode = mode;
        self.usdj_vault_dialog.asset = match asset { EthereumAsset::Usdc => EthereumAsset::Usdc, EthereumAsset::Eurc => EthereumAsset::Eurc, EthereumAsset::Eurs => EthereumAsset::Eurs, EthereumAsset::Paxg => EthereumAsset::Paxg, EthereumAsset::Xaut => EthereumAsset::Xaut, _ => EthereumAsset::Usdt };
        self.usdj_vault_dialog.status = SendDialogStatus::Editing;
        self.usdj_vault_dialog.txid.clear();
        self.usdj_vault_dialog.message.clear();
        if let Some(w) = self.selected_ethereum_wallet() {
            if self.usdj_vault_dialog.receiver.trim().is_empty() { self.usdj_vault_dialog.receiver = w.address.clone(); }
        }
    }

    fn start_usdj_vault_action_hf107(&mut self) {
        let wallet = match self.selected_ethereum_signing_wallet() {
            Ok(wallet)=>wallet,
            Err(error)=>{self.last_error=Some(format!("{error:#}"));self.wallet_security.open=true;self.wallet_security.ethereum=true;return;}
        };
        let family = self.usdj_vault_dialog.asset.family().unwrap_or(StablecoinFamily::Usd);
        if !self.fiatj_contracts_ready_hf108(family) {
            self.usdj_vault_dialog.status = SendDialogStatus::Failed;
            self.usdj_vault_dialog.message = format!("Paste valid {} token and ReserveVault contract addresses first.", family.token_symbol());
            return;
        }
        let receiver = self.usdj_vault_dialog.receiver.trim().to_string();
        if !is_valid_eth_address(&receiver) {
            self.usdj_vault_dialog.status = SendDialogStatus::Failed;
            self.usdj_vault_dialog.message = "Receiver must be a valid 0x Ethereum address.".to_string();
            return;
        }
        let rpc = self.eth_wallets.rpc_url.trim().to_string();
        let usdj_contract = self.fiatj_token_contract_hf108(family);
        let vault_contract = self.fiatj_vault_contract_hf108(family);
        let mode = self.usdj_vault_dialog.mode;
        let asset = self.usdj_vault_dialog.asset;
        let amount = self.usdj_vault_dialog.amount.trim().to_string();
        let gas_price_gwei = self.usdj_vault_dialog.gas_price_gwei.trim().to_string();
        let Some(stable_contract) = self.ethereum_asset_contract_hf107(asset) else {
            self.usdj_vault_dialog.status = SendDialogStatus::Failed;
            self.usdj_vault_dialog.message = format!("Paste a valid {} token contract first.", asset.symbol());
            return;
        };
        let chain_id = self.eth_wallets.chain_id;
        let (tx, rx) = mpsc::channel();
        self.usdj_vault_rx = Some(rx);
        self.usdj_vault_dialog.status = SendDialogStatus::Sending;
        self.usdj_vault_dialog.message = match mode {
            UsdjVaultMode::Infuse => format!("Approving and minting {amount} {} into {}...", asset.symbol(), family.token_symbol()),
            UsdjVaultMode::Melt => format!("Melting {amount} {} for {}...", family.token_symbol(), asset.symbol()),
        };
        thread::spawn(move || {
            match execute_usdj_vault_action_hf107(&rpc, chain_id, &wallet, &usdj_contract, &vault_contract, &stable_contract, mode, asset, &amount, &receiver, &gas_price_gwei) {
                Ok(txids) => {
                    let action = match mode { UsdjVaultMode::Infuse => "stablecoin mint", UsdjVaultMode::Melt => "stablecoin melt" };
                    let message = format!("{action} broadcast {} Ethereum transaction(s): {}", txids.len(), txids.iter().map(|t| shorten_eth_address(t)).collect::<Vec<_>>().join(", "));
                    let _ = tx.send(EthereumWalletEvent::UsdjActionCreated { txids, message });
                }
                Err(err) => { let _ = tx.send(EthereumWalletEvent::Failed(format!("{err:#}"))); }
            }
        });
    }

    fn ui_usdj_vault_dialog_window_hf107(&mut self, ctx: &egui::Context) {
        if !self.usdj_vault_dialog.open { return; }
        let mut open = self.usdj_vault_dialog.open;
        let mut close_requested = false;
        let family = self.usdj_vault_dialog.asset.family().unwrap_or(StablecoinFamily::Usd);
        let title = match self.usdj_vault_dialog.mode { UsdjVaultMode::Infuse => format!("Mint {}", family.token_symbol()), UsdjVaultMode::Melt => format!("Melt {} for {}", family.token_symbol(), self.usdj_vault_dialog.asset.symbol()) };
        egui::Window::new(title)
            .open(&mut open)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    self.ui_icon(ui, family.token_icon(), 20.0);
                    ui.label("Ethereum pooled-reserve mint/redeem. QUB bridge remains disabled until the bridge is live.");
                });
                if let Some(w) = self.selected_ethereum_wallet() { ui.small(format!("From: {}", w.address)); }
                let token_contract = self.fiatj_token_contract_hf108(family);
                let vault_contract = self.fiatj_vault_contract_hf108(family);
                ui.small(format!("{} token: {}", family.token_symbol(), if token_contract.trim().is_empty() { "not configured".to_string() } else { shorten_eth_address(token_contract.trim()) }));
                ui.small(format!("Reserve vault: {}", if vault_contract.trim().is_empty() { "not configured".to_string() } else { shorten_eth_address(vault_contract.trim()) }));
                ui.separator();
                ui.horizontal(|ui| {
                    match family {
                        StablecoinFamily::Usd => {
                            ui.radio_value(&mut self.usdj_vault_dialog.asset, EthereumAsset::Usdt, "USDT bucket");
                            ui.radio_value(&mut self.usdj_vault_dialog.asset, EthereumAsset::Usdc, "USDC bucket");
                        }
                        StablecoinFamily::Eur => {
                            ui.radio_value(&mut self.usdj_vault_dialog.asset, EthereumAsset::Eurc, "EURC bucket");
                            ui.radio_value(&mut self.usdj_vault_dialog.asset, EthereumAsset::Eurs, "EURS bucket");
                        }
                        StablecoinFamily::Gold => {
                            ui.radio_value(&mut self.usdj_vault_dialog.asset, EthereumAsset::Paxg, "PAXG bucket");
                            ui.radio_value(&mut self.usdj_vault_dialog.asset, EthereumAsset::Xaut, "XAUt bucket");
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Amount");
                    ui.text_edit_singleline(&mut self.usdj_vault_dialog.amount);
                    ui.label(match self.usdj_vault_dialog.mode { UsdjVaultMode::Infuse => self.usdj_vault_dialog.asset.symbol(), UsdjVaultMode::Melt => family.token_symbol() });
                });
                ui.horizontal(|ui| {
                    ui.label("Receiver");
                    ui.text_edit_singleline(&mut self.usdj_vault_dialog.receiver);
                    if ui.button("Self").clicked() {
                        if let Some(w) = self.selected_ethereum_wallet() { self.usdj_vault_dialog.receiver = w.address.clone(); }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Gas price gwei");
                    ui.text_edit_singleline(&mut self.usdj_vault_dialog.gas_price_gwei);
                    ui.small("blank = RPC eth_gasPrice");
                });
                match self.usdj_vault_dialog.mode {
                    UsdjVaultMode::Infuse => {
                        ui.small(format!("Mint sends two Ethereum transactions: approve {} allowance, then vault infuse() mints {}.", self.usdj_vault_dialog.asset.symbol(), family.token_symbol()));
                    }
                    UsdjVaultMode::Melt => {
                        ui.small(format!("Melt burns Ethereum {} through the vault and redeems the selected {} reserve bucket if liquidity exists.", family.token_symbol(), self.usdj_vault_dialog.asset.symbol()));
                    }
                }
                if self.usdj_vault_dialog.status == SendDialogStatus::Sending { ui.label("Broadcasting..."); }
                if !self.usdj_vault_dialog.txid.is_empty() { ui.monospace(&self.usdj_vault_dialog.txid); }
                if !self.usdj_vault_dialog.message.is_empty() { ui.small(&self.usdj_vault_dialog.message); }
                ui.horizontal(|ui| {
                    let caption = match self.usdj_vault_dialog.mode { UsdjVaultMode::Infuse => format!("Mint {}", family.token_symbol()), UsdjVaultMode::Melt => format!("Melt for {}", self.usdj_vault_dialog.asset.symbol()) };
                    let action_icon = match self.usdj_vault_dialog.mode { UsdjVaultMode::Infuse => "infuse", UsdjVaultMode::Melt => "melt" };
                    if self.ui_icon_button_enabled(ui, self.usdj_vault_dialog.status != SendDialogStatus::Sending, action_icon, &caption).clicked() {
                        self.start_usdj_vault_action_hf107();
                    }
                    if ui.button("Close").clicked() { close_requested = true; }
                });
            });
        self.usdj_vault_dialog.open = if close_requested { false } else { open };
    }

    fn ui_contract_address_text_hf111(&self, ui: &mut egui::Ui, label: &str, addr: &str) {
        ui.label(label);
        let shown = if addr.trim().is_empty() { "not configured" } else { addr.trim() };
        ui.monospace(shown);
        ui.end_row();
    }

    fn ui_stablecoin_contracts_readonly_hf111(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("USDJ / USDT / USDC").strong());
        egui::Grid::new("usdj_contracts_readonly_hf111").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            self.ui_contract_address_text_hf111(ui, "USDT token", ETHEREUM_USDT_ADDRESS);
            self.ui_contract_address_text_hf111(ui, "USDC token", ETHEREUM_USDC_ADDRESS);
            self.ui_contract_address_text_hf111(ui, "USDJ token", &self.fiatj_token_contract_hf108(StablecoinFamily::Usd));
            self.ui_contract_address_text_hf111(ui, "USDJ Reserve vault", &self.fiatj_vault_contract_hf108(StablecoinFamily::Usd));
        });
        ui.separator();
        ui.label(egui::RichText::new("EURJ / EURC / EURS").strong());
        egui::Grid::new("eurj_contracts_readonly_hf111").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            self.ui_contract_address_text_hf111(ui, "EURC token", ETHEREUM_EURC_ADDRESS);
            self.ui_contract_address_text_hf111(ui, "EURS token", ETHEREUM_EURS_ADDRESS);
            self.ui_contract_address_text_hf111(ui, "EURJ token", &self.fiatj_token_contract_hf108(StablecoinFamily::Eur));
            self.ui_contract_address_text_hf111(ui, "EURJ Reserve vault", &self.fiatj_vault_contract_hf108(StablecoinFamily::Eur));
        });
        ui.separator();
        ui.label(egui::RichText::new("XAUJ / PAXG / XAUt").strong());
        egui::Grid::new("xauj_contracts_readonly_hf111").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            self.ui_contract_address_text_hf111(ui, "PAXG token", ETHEREUM_PAXG_ADDRESS);
            self.ui_contract_address_text_hf111(ui, "XAUt token", ETHEREUM_XAUT_ADDRESS);
            self.ui_contract_address_text_hf111(ui, "XAUJ token", &self.fiatj_token_contract_hf108(StablecoinFamily::Gold));
            self.ui_contract_address_text_hf111(ui, "XAUJ Reserve vault", &self.fiatj_vault_contract_hf108(StablecoinFamily::Gold));
        });
    }

    fn ui_ethereum_wallets_section_hf102(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.horizontal(|ui| {
                self.ui_icon(ui, "eth", 22.0);
                ui.label(egui::RichText::new("Ethereum").strong());
                ui.label(egui::RichText::new("Ethereum wallet and stablecoin contracts").weak());
            });
            ui.small("Create/import an Ethereum wallet for ETH and supported stablecoin transfers. Stablecoin mint/redeem uses Ethereum contracts; QUB bridge mint/burn remains disabled until the bridge is live.");
            if let Some(error)=&self.eth_wallet_load_error {ui.colored_label(egui::Color32::RED,format!("Wallet unavailable; writes blocked: {error}"));}
            if ui.button("Ethereum wallet security").clicked() {self.wallet_security.open=true;self.wallet_security.ethereum=true;}
            ui.small("Encrypt and unlock before creating/importing keys or changing saved wallet settings.");
            ui.horizontal(|ui| {
                ui.label("RPC");
                if ui.text_edit_singleline(&mut self.eth_wallets.rpc_url).changed() { self.save_ethereum_wallets(); }
                if self.ui_icon_button_enabled(ui, !self.eth_balance_in_flight, "sync", "Refresh ETH balances").clicked() { self.start_ethereum_balance_refresh(); }
            });
            ui.horizontal(|ui| {
                ui.label("Chain ID");
                if ui.add(egui::DragValue::new(&mut self.eth_wallets.chain_id).range(1..=u64::MAX)).changed() { self.save_ethereum_wallets(); }
                ui.small("1=Ethereum mainnet, 11155111=Sepolia, 31337=Anvil/local. Must match RPC.");
            });
            egui::CollapsingHeader::new("Stablecoin Ethereum contracts")
                .default_open(false)
                .show(ui, |ui| {
                    ui.small("Official contract addresses are bundled with QUB Core. They are shown here for verification; they are not editable in the production UI.");
                    self.ui_stablecoin_contracts_readonly_hf111(ui);
                });
            ui.horizontal_wrapped(|ui| {
                if self.ui_icon_button_enabled(ui, true, "wallet-address", "Create Ethereum wallet").clicked() { self.create_ethereum_wallet_hf102(); }
                self.ui_icon(ui, "import-private-key", 18.0);
                ui.label("Import private key");
                secret_edit(ui,&mut self.eth_wallet_dialog.import_private_key,220.0);
                ui.label("Label");
                ui.text_edit_singleline(&mut self.eth_wallet_dialog.import_label);
                if self.ui_icon_button_enabled(ui, true, "import-private-key", "Import").clicked() { self.import_ethereum_wallet_hf102(); }
            });
            if !self.eth_wallet_dialog.message.is_empty() { ui.small(&self.eth_wallet_dialog.message); }
            ui.separator();
            if self.eth_wallets.wallets.is_empty() {
                ui.small("No Ethereum wallets yet.");
            } else {
                ui.label(egui::RichText::new("Ethereum public addresses").strong());
                for idx in 0..self.eth_wallets.wallets.len() {
                    let w = self.eth_wallets.wallets[idx].clone();
                    ui.horizontal_wrapped(|ui| {
                        if ui.radio_value(&mut self.eth_wallets.selected_index, idx, "").changed() { self.save_ethereum_wallets(); self.start_ethereum_balance_refresh(); }
                        self.ui_icon(ui, "eth", 16.0);
                        ui.monospace(shorten_eth_address(&w.address));
                        ui.small(&w.label);
                        if ui.button("Copy").clicked() { ui.ctx().copy_text(w.address.clone()); }
                        let qr_resp = self.ui_icon_only_button_enabled(ui, true, "qr", "Show ETH address QR");
                        if qr_resp.hovered() {
                            self.qr_hover_until = Some(Instant::now() + Duration::from_secs(1));
                            self.qr_hover_address = w.address.clone();
                        }
                    });
                    if self.qr_hover_until.is_some() { self.ui_address_qr_hover(ui.ctx(), &w.address); }
                }
            }
        });
    }

    fn ui_eth_balance_card_hf102(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                self.ui_icon(ui, "eth", 24.0);
                ui.label(egui::RichText::new("ETH").size(20.0).strong());
                ui.label(egui::RichText::new("Ethereum mainnet wallet").weak());
                if self.ui_icon_button_enabled(ui, !self.eth_balance_in_flight && !self.eth_wallets.wallets.is_empty(), "sync", "Refresh").clicked() { self.start_ethereum_balance_refresh(); }
            });
            if let Some(w) = self.selected_ethereum_wallet() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Address");
                    ui.monospace(shorten_eth_address(&w.address));
                    if ui.button("Copy").clicked() { ui.ctx().copy_text(w.address.clone()); }
                    let qr_resp = self.ui_icon_only_button_enabled(ui, true, "qr", "Show ETH QR");
                    if qr_resp.hovered() {
                        self.qr_hover_until = Some(Instant::now() + Duration::from_secs(1));
                        self.qr_hover_address = w.address.clone();
                    }
                });
                self.ui_address_qr_hover(ui.ctx(), &w.address);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Spendable").strong());
                    ui.label(egui::RichText::new(format!("{} ETH", self.eth_balances.eth)).size(18.0).strong());
                });
                ui.small(format!("USDT: {} | USDC: {} | USDJ: {} | EURC: {} | EURS: {} | EURJ: {} | PAXG: {} | XAUt: {} | XAUJ: {} | {}", self.eth_balances.usdt, self.eth_balances.usdc, self.eth_balances.usdj_eth, self.eth_balances.eurc, self.eth_balances.eurs, self.eth_balances.eurj_eth, self.eth_balances.paxg, self.eth_balances.xaut, self.eth_balances.xauj_eth, self.eth_balances.status));
                ui.horizontal_wrapped(|ui| {
                    if self.ui_icon_button_enabled(ui, true, "send", "Send ETH").clicked() { self.open_ethereum_send_dialog(EthereumAsset::Eth); }
                    self.ui_icon_button_enabled(ui, false, "buy", "Buy");
                    self.ui_icon_button_enabled(ui, false, "sell", "Sell");
                });
            } else {
                ui.small("Create/import an Ethereum wallet in Create / import address to enable ETH, USDT and USDC transfers.");
            }
        });
    }

    fn ui_ethereum_send_dialog_window(&mut self, ctx: &egui::Context) {
        if !self.eth_send_dialog.open { return; }
        let mut open = self.eth_send_dialog.open;
        egui::Window::new(format!("Send {} on Ethereum", self.eth_send_dialog.asset.symbol()))
            .open(&mut open)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    self.ui_icon(ui, "eth", 20.0);
                    ui.label("Ethereum mainnet transaction. Multi-send broadcasts separate transactions; each pays gas.");
                });
                if let Some(w) = self.selected_ethereum_wallet() { ui.small(format!("From: {}", w.address)); }
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.eth_send_dialog.mode, EthereumSendMode::Single, "Single");
                    ui.radio_value(&mut self.eth_send_dialog.mode, EthereumSendMode::Multi, "Multi");
                });
                ui.horizontal(|ui| {
                    ui.label("Gas price gwei");
                    ui.text_edit_singleline(&mut self.eth_send_dialog.gas_price_gwei);
                    ui.small("blank = RPC eth_gasPrice");
                });
                match self.eth_send_dialog.mode {
                    EthereumSendMode::Single => {
                        ui.label("Recipient 0x address");
                        ui.text_edit_singleline(&mut self.eth_send_dialog.recipient);
                        ui.label(format!("Amount {}", self.eth_send_dialog.asset.symbol()));
                        ui.text_edit_singleline(&mut self.eth_send_dialog.amount);
                    }
                    EthereumSendMode::Multi => {
                        ui.label(format!("Recipients for {}. Add rows; each row broadcasts one Ethereum transaction and pays gas.", self.eth_send_dialog.asset.symbol()));
                        egui::Grid::new("eth_multi_send_rows_hf108").num_columns(4).spacing([8.0, 4.0]).striped(true).show(ui, |ui| {
                            ui.strong("#"); ui.strong("Recipient 0x address"); ui.strong(format!("Amount {}", self.eth_send_dialog.asset.symbol())); ui.strong(""); ui.end_row();
                            let mut remove_idx: Option<usize> = None;
                            for (idx, row) in self.eth_send_dialog.multi_rows.iter_mut().enumerate() {
                                ui.label((idx + 1).to_string());
                                ui.text_edit_singleline(&mut row.recipient);
                                ui.text_edit_singleline(&mut row.amount);
                                if ui.button("Remove").clicked() { remove_idx = Some(idx); }
                                ui.end_row();
                            }
                            if let Some(idx) = remove_idx {
                                if self.eth_send_dialog.multi_rows.len() > 1 { self.eth_send_dialog.multi_rows.remove(idx); }
                                else if let Some(row) = self.eth_send_dialog.multi_rows.get_mut(0) { *row = EthereumSendRow::default(); }
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Add row").clicked() { self.eth_send_dialog.multi_rows.push(EthereumSendRow::default()); }
                            if ui.button("Clear rows").clicked() { self.eth_send_dialog.multi_rows = vec![EthereumSendRow::default()]; }
                        });
                    }
                }
                match self.eth_send_dialog.status {
                    SendDialogStatus::Editing => {
                        if self.ui_icon_button_enabled(ui, !self.eth_wallets.wallets.is_empty(), "send", "Sign & broadcast").clicked() { self.start_ethereum_send_dialog(); }
                    }
                    SendDialogStatus::Sending => { ui.spinner(); ui.label(&self.eth_send_dialog.message); }
                    SendDialogStatus::Pending => {
                        ui.horizontal(|ui| { self.ui_icon(ui, "success", 18.0); ui.label("Broadcast"); });
                        ui.label(&self.eth_send_dialog.message);
                        ui.monospace(&self.eth_send_dialog.txid);
                        if ui.button("New Ethereum send").clicked() { self.eth_send_dialog.status = SendDialogStatus::Editing; self.eth_send_dialog.txid.clear(); self.eth_send_dialog.message.clear(); }
                    }
                    SendDialogStatus::Failed => {
                        ui.colored_label(egui::Color32::from_rgb(255, 105, 105), "Failed");
                        ui.label(&self.eth_send_dialog.message);
                        if ui.button("Retry").clicked() { self.eth_send_dialog.status = SendDialogStatus::Editing; self.eth_send_dialog.message.clear(); }
                    }
                    SendDialogStatus::Confirmed => {}
                }
            });
        self.eth_send_dialog.open = open;
    }

    fn tr_activity_type(&self, filter: ActivityTypeFilter) -> &'static str {
        match filter {
            ActivityTypeFilter::All => self.tr("All", "All"),
            ActivityTypeFilter::Transfer => self.tr("Transfer", "Transfer"),
            ActivityTypeFilter::Mining => self.tr("Mining", "Mining"),
            ActivityTypeFilter::QnsRegistration => self.tr("QNS Registration", "QNS Registration"),
            ActivityTypeFilter::Library => self.tr("Library", "Library"),
            ActivityTypeFilter::Infusion => self.tr("Infusion", "Infusion"),
            ActivityTypeFilter::Melt => self.tr("Melt", "Melt"),
            ActivityTypeFilter::Conversion => self.tr("Conversion", "Conversion"),
        }
    }

    fn tr_activity_status(&self, filter: ActivityStatusFilter) -> &'static str {
        match filter {
            ActivityStatusFilter::All => self.tr("All", "All"),
            ActivityStatusFilter::Mempool => self.tr("Mempool", "Mempool"),
            ActivityStatusFilter::Confirmed => self.tr("Confirmed", "Confirmed"),
            ActivityStatusFilter::Immature => self.tr("Immature", "Immature"),
            ActivityStatusFilter::PendingDecision => self.tr("Pending Decision", "Pending Decision"),
            ActivityStatusFilter::Matured => self.tr("Matured", "Matured"),
        }
    }

    fn tr_activity_direction(&self, filter: ActivityDirectionFilter) -> &'static str {
        match filter {
            ActivityDirectionFilter::All => self.tr("All", "All"),
            ActivityDirectionFilter::Incoming => self.tr("Incoming", "Incoming"),
            ActivityDirectionFilter::Outgoing => self.tr("Outgoing", "Outgoing"),
        }
    }

    fn tr_activity_asset(&self, filter: ActivityAssetFilter) -> &'static str {
        match filter {
            ActivityAssetFilter::All => self.tr("All", "All"),
            ActivityAssetFilter::Qub => "QUB",
            ActivityAssetFilter::Jin => "JIN",
        }
    }

    fn ui_address_balances(&mut self, ui: &mut egui::Ui) {
        self.ui_heading_icon(ui, "address-balances", self.tr("Address balances", "Address balances"));
        ui.small("Spendable balances and assets for the selected payout/default address. This is public-address readable and does not require private keys.");
        ui.horizontal_wrapped(|ui| {
            ui.small("Explorer:");
            if !self.prefs.payout_address.trim().is_empty() {
                self.ui_explorer_entity_button(ui, "address", self.prefs.payout_address.trim(), "Open selected address in QUB Explorer");
            }
            self.ui_explorer_route_button(ui, "assets", "Open QUB/JIN assets in QUB Explorer");
            self.ui_explorer_route_button(ui, "qns", "Open QNS names in QUB Explorer");
        });
        if self.initial_loading || self.wallet_sync_in_flight || self.snapshot_in_flight || HF105_CATCHUP_IN_FLIGHT.load(Ordering::SeqCst) {
            self.ui_sync_progress_bar_rows(ui, "Loading crypto balances", 3);
            ui.small("Temporary 0 balances during startup mean the chain/wallet view is still loading, not that funds are gone. JIN balances show only 2+ confirmed JIN.");
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if self.ui_icon_selectable_button(ui, self.prefs.balance_tab == BalanceTab::Crypto, "crypto", "Crypto").clicked() {
                self.prefs.balance_tab = BalanceTab::Crypto;
                self.prefs_dirty = true;
            }
            if self.ui_icon_selectable_button(ui, self.prefs.balance_tab == BalanceTab::Qns, "qns", "QNS").clicked() {
                self.prefs.balance_tab = BalanceTab::Qns;
                self.prefs_dirty = true;
            }
        });
        ui.separator();
        match self.prefs.balance_tab {
            BalanceTab::Crypto => {
                let qub_spendable = self.snapshot.spendable.to_string();
                let qub_immature = format!("{} QUB", self.snapshot.immature);
                let jin_total = self.snapshot.jin_total.to_string();
                let jin_per_qub_infusion = self.snapshot.jin_per_qub_infusion.clone();
                let jin_confirmed_infusion = confirmed_jin_total_infusion_display(&jin_total, &self.enjin_metrics.per_jin_infusion);

                self.ui_crypto_balance_card(ui, "qub", "QUB", &qub_spendable, &qub_immature, &jin_per_qub_infusion, true);
                ui.add_space(8.0);
                self.ui_jin_balance_card_hf99(ui, &jin_total, &jin_confirmed_infusion);
                ui.add_space(8.0);
                self.ui_eth_balance_card_hf102(ui);
                ui.add_space(8.0);
                self.ui_stablecoins_balance_card_hf108(ui);
            }
            BalanceTab::Qns => {
                ui.horizontal_wrapped(|ui| {
                    if self.ui_icon_button_enabled(ui, self.snapshot.wallet_keys > 0, "register-qub", "Register .qub").clicked() {
                        self.open_qns_dialog();
                    }
                    ui.small(format!("{} held name(s)", self.snapshot.owned_qns.len()));
                });
                ui.add_space(6.0);
                if self.snapshot.owned_qns.is_empty() {
                    ui.small("No .qub names held by this address yet.");
                } else {
                    for name in self.snapshot.owned_qns.clone() {
                        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                            self.ui_icon_label(ui, "qns", name.clone());
                            self.ui_explorer_entity_button(ui, "qns", &name, "Open this QNS name in QUB Explorer");
                            ui.small("Permanent QNS name owned by the selected address.");
                            ui.horizontal_wrapped(|ui| {
                                self.ui_icon_button_enabled(ui, false, "sell", "Sell");
                                self.ui_icon_button_enabled(ui, false, "list-asset", "List");
                                self.ui_icon_button_enabled(ui, false, "auction", "Auction");
                            });
                        });
                        ui.add_space(6.0);
                    }
                }
            }
        }
    }

    fn ui_crypto_balance_card(&mut self, ui: &mut egui::Ui, icon: &str, symbol: &str, spendable: &str, immature: &str, infusion: &str, is_qub: bool) {
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.horizontal(|ui| {
                self.ui_icon(ui, icon, 24.0);
                ui.label(egui::RichText::new(symbol).size(20.0).strong());
                self.ui_explorer_route_button(ui, "assets", &format!("Open {symbol} asset view in QUB Explorer"));
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Spendable").strong());
                ui.label(egui::RichText::new(format!("{} {}", spendable, symbol)).size(18.0).strong());
            });
            ui.small(format!("Immature / pending rewards: {}", immature));
            if !is_qub {
                ui.small("QUB Core: JIN balance displays confirmed JIN only (2+ confirmations); pending buys/transfers stay in Activity until confirmed.");
            }
            ui.horizontal(|ui| {
                ui.small("Price: -");
                ui.separator();
                if is_qub {
                    ui.small(format!("Infusion per {}: {}", symbol, infusion));
                    self.ui_info_tip(ui, "HF116: QUB can be melted for native JIN Coin after activation. The displayed ratio is JIN per QUB from consensus infusion accounting.");
                } else {
                    ui.small(format!("Infusion: {}", infusion));
                    self.ui_info_tip(ui, "Total confirmed ENJ infusion for your displayed JIN balance: confirmed JIN balance multiplied by the Live Chain Data per-JIN ENJ infusion. Pending or <2-confirmation JIN is not included.");
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if self.ui_icon_button_enabled(ui, self.snapshot.wallet_keys > 0, "send", "Send").clicked() {
                    self.open_send_dialog_for(symbol);
                }
                if !is_qub {
                    let buy = egui::Button::new(egui::RichText::new("Buy JIN").strong().color(egui::Color32::WHITE))
                        .fill(egui::Color32::from_rgb(0, 146, 214));
                    if ui.add_enabled(self.snapshot.wallet_keys > 0, buy).clicked() { self.open_buy_jin_dialog(ui.ctx()); }
                } else {
                    self.ui_icon_button_enabled(ui, false, "buy", "Buy");
                }
                self.ui_icon_button_enabled(ui, false, "sell", "Sell");
                self.ui_icon_button_enabled(ui, false, "list-asset", "List");
                self.ui_icon_button_enabled(ui, false, "offer", "Offer");
                if is_qub {
                    if self.ui_icon_button_enabled(ui, self.snapshot.wallet_keys > 0 && self.snapshot.qub_jin_infusion_active, "melt", "Melt").clicked() {
                        self.open_qub_jin_dialog(QubJinMode::Melt);
                    }
                } else {
                    if self.ui_icon_button_enabled(ui, self.snapshot.wallet_keys > 0 && self.snapshot.qub_jin_infusion_active, "infuse", "Infuse").clicked() {
                        self.open_qub_jin_dialog(QubJinMode::Infuse);
                    }
                    self.ui_icon_button_enabled(ui, false, "convert", "Convert disabled until bridge is live");
                }
            });
        });
    }

    fn ui_jin_balance_card_hf99(&mut self, ui: &mut egui::Ui, confirmed_jin: &str, confirmed_infusion: &str) {
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.horizontal(|ui| {
                self.ui_icon(ui, "jin", 24.0);
                ui.label(egui::RichText::new("JIN").size(20.0).strong());
                self.ui_explorer_route_button(ui, "assets", "Open JIN asset view in QUB Explorer");
                ui.add_space(8.0);
                if self.ui_icon_selectable_button(ui, self.prefs.jin_balance_tab == JinBalanceSubTab::Coin, "jin", "Coin").clicked() {
                    self.prefs.jin_balance_tab = JinBalanceSubTab::Coin;
                    self.prefs_dirty = true;
                }
                if self.ui_icon_selectable_button(ui, self.prefs.jin_balance_tab == JinBalanceSubTab::Token, "jin-token", "Token").clicked() {
                    self.prefs.jin_balance_tab = JinBalanceSubTab::Token;
                    self.prefs_dirty = true;
                }
            });
            ui.separator();
            match self.prefs.jin_balance_tab {
                JinBalanceSubTab::Coin => self.ui_jin_coin_card_body_hf99(ui, confirmed_jin, confirmed_infusion),
                JinBalanceSubTab::Token => self.ui_jin_token_card_body_hf99(ui),
            }
        });
    }

    fn ui_jin_coin_card_body_hf99(&mut self, ui: &mut egui::Ui, confirmed_jin: &str, confirmed_infusion: &str) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Spendable").strong());
            ui.label(egui::RichText::new(format!("{} JIN", confirmed_jin)).size(18.0).strong());
        });
        ui.small("QUB Core: JIN Coin balance displays confirmed JIN only (2+ confirmations); pending buys/transfers stay in Activity until confirmed.");
        ui.horizontal(|ui| {
            ui.small("Price: -");
            ui.separator();
            ui.small(format!("Infusion: {}", confirmed_infusion));
            self.ui_info_tip(ui, "Total confirmed ENJ infusion for your displayed JIN Coin balance: confirmed JIN balance multiplied by the Live Chain Data per-JIN ENJ infusion. Pending or <2-confirmation JIN is not included.");
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if self.ui_icon_button_enabled(ui, self.snapshot.wallet_keys > 0, "send", "Send").clicked() {
                self.open_send_dialog_for("JIN");
            }
            let buy = egui::Button::new(egui::RichText::new("Buy JIN").strong().color(egui::Color32::WHITE))
                .fill(egui::Color32::from_rgb(0, 146, 214));
            if ui.add_enabled(self.snapshot.wallet_keys > 0, buy).clicked() { self.open_buy_jin_dialog(ui.ctx()); }
            self.ui_icon_button_enabled(ui, false, "sell", "Sell");
            self.ui_icon_button_enabled(ui, false, "list-asset", "List");
            self.ui_icon_button_enabled(ui, false, "offer", "Offer");
            if self.ui_icon_button_enabled(ui, self.snapshot.wallet_keys > 0 && self.snapshot.qub_jin_infusion_active, "infuse", "Infuse").clicked() {
                self.open_qub_jin_dialog(QubJinMode::Infuse);
            }
            self.ui_icon_button_enabled(ui, false, "convert", "Convert disabled until bridge is live");
        });
    }

    fn ui_jin_token_card_body_hf99(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            self.ui_icon(ui, "jin-token", 24.0);
            ui.label(egui::RichText::new("JIN Token").size(18.0).strong());
        });
        ui.small("Enjin Matrixchain multitoken item 4423-1. QUB Core shows this as external token telemetry only until the bridge is live.");
        ui.horizontal(|ui| {
            ui.small(format!("True max supply: {}", self.enjin_metrics.true_max_jin_supply));
            ui.separator();
            ui.small(format!("Per-token infusion: {}", self.enjin_metrics.per_jin_infusion));
        });
        ui.horizontal_wrapped(|ui| {
            let subscan = self.ui_icon_only_button_enabled(ui, true, "subscan-logo", "Open JIN Token on Matrix Subscan");
            if subscan.clicked() { let _ = webbrowser::open(JIN_TOKEN_SUBSCAN_URL); }
            let nftio = self.ui_icon_only_button_enabled(ui, true, "nft-io-logo", "Open JIN Token on NFT.io");
            if nftio.clicked() { let _ = webbrowser::open(JIN_TOKEN_NFT_IO_URL); }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            self.ui_icon_button_enabled(ui, false, "send", "Send");
            self.ui_icon_button_enabled(ui, false, "buy", "Buy");
            self.ui_icon_button_enabled(ui, false, "sell", "Sell");
            self.ui_icon_button_enabled(ui, false, "list-asset", "List");
            self.ui_icon_button_enabled(ui, false, "offer", "Offer");
            self.ui_icon_button_enabled(ui, false, "melt", "Melt");
            self.ui_icon_button_enabled(ui, false, "convert", "Convert disabled until bridge is live");
        });
    }


    fn ui_stablecoins_balance_card_hf108(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                self.ui_icon(ui, "stablecoins", 24.0);
                ui.label(egui::RichText::new("Stablecoins").size(20.0).strong());
                self.ui_explorer_route_button(ui, "assets", "Open assets in QUB Explorer");
                ui.add_space(8.0);
                egui::ComboBox::from_id_salt("stablecoin_family_hf111")
                    .selected_text(self.prefs.stablecoin_family.label())
                    .show_ui(ui, |ui| {
                        ui.horizontal(|ui| { self.ui_icon(ui, "usd", 16.0); if ui.selectable_label(self.prefs.stablecoin_family == StablecoinFamily::Usd, "USD").clicked() { self.prefs.stablecoin_family = StablecoinFamily::Usd; self.prefs_dirty = true; ui.close(); } });
                        ui.horizontal(|ui| { self.ui_icon(ui, "eur", 16.0); if ui.selectable_label(self.prefs.stablecoin_family == StablecoinFamily::Eur, "EUR").clicked() { self.prefs.stablecoin_family = StablecoinFamily::Eur; self.prefs_dirty = true; ui.close(); } });
                        ui.horizontal(|ui| { self.ui_icon(ui, "gold", 16.0); if ui.selectable_label(self.prefs.stablecoin_family == StablecoinFamily::Gold, "Gold").clicked() { self.prefs.stablecoin_family = StablecoinFamily::Gold; self.prefs_dirty = true; ui.close(); } });
                    });
            });
            ui.separator();
            match self.prefs.stablecoin_family {
                StablecoinFamily::Usd => self.ui_usdj_family_card_hf108(ui),
                StablecoinFamily::Eur => self.ui_eurj_family_card_hf108(ui),
                StablecoinFamily::Gold => self.ui_xauj_family_card_hf111(ui),
            }
        });
    }

    fn ui_usdj_family_card_hf108(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if self.ui_icon_selectable_button(ui, self.prefs.usdj_balance_tab == UsdjBalanceSubTab::Usdj, "usdj", "USDJ").clicked() { self.prefs.usdj_balance_tab = UsdjBalanceSubTab::Usdj; self.prefs_dirty = true; }
            if self.ui_icon_selectable_button(ui, self.prefs.usdj_balance_tab == UsdjBalanceSubTab::Usdt, "usdt", "USDT").clicked() { self.prefs.usdj_balance_tab = UsdjBalanceSubTab::Usdt; self.prefs_dirty = true; }
            if self.ui_icon_selectable_button(ui, self.prefs.usdj_balance_tab == UsdjBalanceSubTab::Usdc, "usdc", "USDC").clicked() { self.prefs.usdj_balance_tab = UsdjBalanceSubTab::Usdc; self.prefs_dirty = true; }
        });
        ui.separator();
        match self.prefs.usdj_balance_tab {
            UsdjBalanceSubTab::Usdj => self.ui_fiatj_main_card_body_hf108(ui, StablecoinFamily::Usd),
            UsdjBalanceSubTab::Usdt => self.ui_stable_asset_card_body_hf108(ui, EthereumAsset::Usdt, "Tether USD", "USDJ pooled reserve input / redemption bucket."),
            UsdjBalanceSubTab::Usdc => self.ui_stable_asset_card_body_hf108(ui, EthereumAsset::Usdc, "USD Coin", "USDJ pooled reserve input / redemption bucket."),
        }
    }

    fn ui_eurj_family_card_hf108(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if self.ui_icon_selectable_button(ui, self.prefs.eurj_balance_tab == EurjBalanceSubTab::Eurj, "eurj", "EURJ").clicked() { self.prefs.eurj_balance_tab = EurjBalanceSubTab::Eurj; self.prefs_dirty = true; }
            if self.ui_icon_selectable_button(ui, self.prefs.eurj_balance_tab == EurjBalanceSubTab::Eurc, "eurc", "EURC").clicked() { self.prefs.eurj_balance_tab = EurjBalanceSubTab::Eurc; self.prefs_dirty = true; }
            if self.ui_icon_selectable_button(ui, self.prefs.eurj_balance_tab == EurjBalanceSubTab::Eurs, "eurs", "EURS").clicked() { self.prefs.eurj_balance_tab = EurjBalanceSubTab::Eurs; self.prefs_dirty = true; }
        });
        ui.separator();
        match self.prefs.eurj_balance_tab {
            EurjBalanceSubTab::Eurj => self.ui_fiatj_main_card_body_hf108(ui, StablecoinFamily::Eur),
            EurjBalanceSubTab::Eurc => self.ui_stable_asset_card_body_hf108(ui, EthereumAsset::Eurc, "EUR Coin", "EURJ pooled reserve input / redemption bucket."),
            EurjBalanceSubTab::Eurs => self.ui_stable_asset_card_body_hf108(ui, EthereumAsset::Eurs, "STASIS EURS", "EURJ pooled reserve input / redemption bucket."),
        }
    }

    fn ui_xauj_family_card_hf111(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if self.ui_icon_selectable_button(ui, self.prefs.xauj_balance_tab == XaujBalanceSubTab::Xauj, "xauj", "XAUJ").clicked() { self.prefs.xauj_balance_tab = XaujBalanceSubTab::Xauj; self.prefs_dirty = true; }
            if self.ui_icon_selectable_button(ui, self.prefs.xauj_balance_tab == XaujBalanceSubTab::Paxg, "paxg", "PAXG").clicked() { self.prefs.xauj_balance_tab = XaujBalanceSubTab::Paxg; self.prefs_dirty = true; }
            if self.ui_icon_selectable_button(ui, self.prefs.xauj_balance_tab == XaujBalanceSubTab::Xaut, "xaut", "XAUt").clicked() { self.prefs.xauj_balance_tab = XaujBalanceSubTab::Xaut; self.prefs_dirty = true; }
        });
        ui.separator();
        match self.prefs.xauj_balance_tab {
            XaujBalanceSubTab::Xauj => self.ui_fiatj_main_card_body_hf108(ui, StablecoinFamily::Gold),
            XaujBalanceSubTab::Paxg => self.ui_stable_asset_card_body_hf108(ui, EthereumAsset::Paxg, "PAX Gold", "XAUJ pooled reserve input / redemption bucket."),
            XaujBalanceSubTab::Xaut => self.ui_stable_asset_card_body_hf108(ui, EthereumAsset::Xaut, "Tether Gold", "XAUJ pooled reserve input / redemption bucket."),
        }
    }

    fn fiatj_display_balance_hf108(&self, family: StablecoinFamily) -> String {
        match family { StablecoinFamily::Usd => self.eth_balances.usdj_eth.clone(), StablecoinFamily::Eur => self.eth_balances.eurj_eth.clone(), StablecoinFamily::Gold => self.eth_balances.xauj_eth.clone() }
    }

    fn fiatj_reserves_hf108(&self, family: StablecoinFamily) -> (String, String, &'static str, &'static str, &'static str, &'static str) {
        match family {
            StablecoinFamily::Usd => (self.eth_balances.usdt_reserve.clone(), self.eth_balances.usdc_reserve.clone(), "usdt", "USDT", "usdc", "USDC"),
            StablecoinFamily::Eur => (self.eth_balances.eurc_reserve.clone(), self.eth_balances.eurs_reserve.clone(), "eurc", "EURC", "eurs", "EURS"),
            StablecoinFamily::Gold => (self.eth_balances.paxg_reserve.clone(), self.eth_balances.xaut_reserve.clone(), "paxg", "PAXG", "xaut", "XAUt"),
        }
    }

    fn ui_fiatj_main_card_body_hf108(&mut self, ui: &mut egui::Ui, family: StablecoinFamily) {
        let contracts_ready = self.fiatj_contracts_ready_hf108(family);
        let token = family.token_symbol();
        let (r0, r1, icon0, sym0, icon1, sym1) = self.fiatj_reserves_hf108(family);
        ui.horizontal(|ui| {
            self.ui_icon(ui, family.token_icon(), 24.0);
            ui.label(egui::RichText::new(format!("Ethereum {token}")).strong());
            ui.label(egui::RichText::new(format!("{} {token}", self.fiatj_display_balance_hf108(family))).size(18.0).strong());
        });
        ui.small(match family {
            StablecoinFamily::Usd => "Jinex USD pooled reserve: one public USDJ, backed by USDT + USDC buckets.",
            StablecoinFamily::Eur => EURJ_ETH_BACKING_NOTE,
            StablecoinFamily::Gold => XAUJ_ETH_BACKING_NOTE,
        });
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                self.ui_icon(ui, "eth", 18.0);
                ui.label(egui::RichText::new("Backed by:").strong());
            });
            egui::Grid::new(format!("{}_pooled_backing_grid_hf111", token))
                .num_columns(3)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(r0).strong()); self.ui_icon(ui, icon0, 18.0); ui.label(sym0); ui.end_row();
                    ui.label(egui::RichText::new(r1).strong()); self.ui_icon(ui, icon1, 18.0); ui.label(sym1); ui.end_row();
                });
            ui.small("One fungible token backed by pooled reserves. Melt chooses the output bucket if liquidity exists.");
            ui.small(match family { StablecoinFamily::Usd => &self.eth_balances.reserve_status, StablecoinFamily::Eur => &self.eth_balances.eur_reserve_status, StablecoinFamily::Gold => &self.eth_balances.gold_reserve_status });
            if !contracts_ready { ui.colored_label(egui::Color32::from_rgb(255, 175, 75), format!("Official {token} token + ReserveVault addresses are not configured yet.")); }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if self.ui_icon_button_enabled(ui, contracts_ready && !self.eth_wallets.wallets.is_empty(), "send", &format!("Send Ethereum {token}")).clicked() {
                self.open_ethereum_send_dialog(match family { StablecoinFamily::Usd => EthereumAsset::Usdj, StablecoinFamily::Eur => EthereumAsset::Eurj, StablecoinFamily::Gold => EthereumAsset::Xauj });
            }
            self.ui_icon_button_enabled(ui, false, "send", &format!("Send QUB-chain {token} disabled until bridge is live"));
            if family == StablecoinFamily::Usd {
                ui.add_space(4.0);
                egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        self.ui_icon(ui, "bridge", 18.0);
                        ui.label(egui::RichText::new("USDJ bridge preview").strong());
                    });
                    ui.small(format!("Toll: {} bps (1%). Protocol address: {}", USDJ_BRIDGE_TOLL_BPS, QUB_USDJ_BRIDGE_PROTOCOL_ADDRESS));
                    ui.small("ETH -> QUB: lock 100 USDJ on Ethereum, claim 99 QUB-chain USDJ and route 1 USDJ toll to the protocol address.");
                    ui.small("QUB -> ETH: burn/pay 101 QUB-chain USDJ, route 1 USDJ toll to the protocol address, and release 100 Ethereum USDJ after proof verification.");
                    let gw = ETHEREUM_USDJ_BRIDGE_ADDRESS_DEFAULT;
                    ui.small(format!("Ethereum bridge gateway: {}", if gw.trim().is_empty() { "not deployed yet" } else { gw }));
                    ui.horizontal_wrapped(|ui| {
                        self.ui_icon_button_enabled(ui, false, "bridge", "Bridge ETH -> QUB disabled until gateway + QUB proof path are live");
                        self.ui_icon_button_enabled(ui, false, "bridge", "Bridge QUB -> ETH disabled until QUB burn proofs are live");
                    });
                });
            }
            let (a0, a1) = match family { StablecoinFamily::Usd => (EthereumAsset::Usdt, EthereumAsset::Usdc), StablecoinFamily::Eur => (EthereumAsset::Eurc, EthereumAsset::Eurs), StablecoinFamily::Gold => (EthereumAsset::Paxg, EthereumAsset::Xaut) };
            if self.ui_icon_button_enabled(ui, contracts_ready && !self.eth_wallets.wallets.is_empty(), "melt", &format!("Melt for {sym0}")).clicked() { self.open_usdj_vault_dialog_hf107(UsdjVaultMode::Melt, a0); }
            if self.ui_icon_button_enabled(ui, contracts_ready && !self.eth_wallets.wallets.is_empty(), "melt", &format!("Melt for {sym1}")).clicked() { self.open_usdj_vault_dialog_hf107(UsdjVaultMode::Melt, a1); }
        });
    }

    fn stable_asset_balance_hf108(&self, asset: EthereumAsset) -> String {
        match asset { EthereumAsset::Usdt => self.eth_balances.usdt.clone(), EthereumAsset::Usdc => self.eth_balances.usdc.clone(), EthereumAsset::Eurc => self.eth_balances.eurc.clone(), EthereumAsset::Eurs => self.eth_balances.eurs.clone(), EthereumAsset::Paxg => self.eth_balances.paxg.clone(), EthereumAsset::Xaut => self.eth_balances.xaut.clone(), EthereumAsset::Usdj => self.eth_balances.usdj_eth.clone(), EthereumAsset::Eurj => self.eth_balances.eurj_eth.clone(), EthereumAsset::Xauj => self.eth_balances.xauj_eth.clone(), EthereumAsset::Eth => self.eth_balances.eth.clone() }
    }

    fn ui_stable_asset_card_body_hf108(&mut self, ui: &mut egui::Ui, asset: EthereumAsset, name: &str, detail: &str) {
        let family = asset.family().unwrap_or(StablecoinFamily::Usd);
        let token = family.token_symbol();
        ui.horizontal(|ui| { self.ui_icon(ui, asset.icon(), 24.0); ui.label(egui::RichText::new(format!("{} on Ethereum", asset.symbol())).size(18.0).strong()); });
        ui.horizontal(|ui| { ui.label(egui::RichText::new("Spendable").strong()); ui.label(egui::RichText::new(format!("{} {}", self.stable_asset_balance_hf108(asset), asset.symbol())).size(18.0).strong()); });
        ui.small(format!("{name}. {detail}"));
        ui.small(format!("Mint sends a stablecoin approval and a vault mint transaction for {token}. QUB bridge remains disabled until the bridge is live."));
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if self.ui_icon_button_enabled(ui, !self.eth_wallets.wallets.is_empty(), "send", &format!("Send Ethereum {}", asset.symbol())).clicked() { self.open_ethereum_send_dialog(asset); }
            if self.ui_icon_button_enabled(ui, self.fiatj_contracts_ready_hf108(family) && !self.eth_wallets.wallets.is_empty(), "infuse", &format!("Mint {token}")).clicked() { self.open_usdj_vault_dialog_hf107(UsdjVaultMode::Infuse, asset); }
        });
    }

    fn ui_stablecoins_balance_card_compact_hf108(&mut self, ui: &mut egui::Ui) {
        let card = egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8));
        card.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                self.ui_icon(ui, "stablecoins", 18.0);
                ui.label(egui::RichText::new("Stablecoins").strong());
                if self.ui_icon_selectable_button(ui, self.prefs.stablecoin_family == StablecoinFamily::Usd, "usd", "USD").clicked() { self.prefs.stablecoin_family = StablecoinFamily::Usd; self.prefs_dirty = true; }
                if self.ui_icon_selectable_button(ui, self.prefs.stablecoin_family == StablecoinFamily::Eur, "eur", "EUR").clicked() { self.prefs.stablecoin_family = StablecoinFamily::Eur; self.prefs_dirty = true; }
                if self.ui_icon_selectable_button(ui, self.prefs.stablecoin_family == StablecoinFamily::Gold, "gold", "Gold").clicked() { self.prefs.stablecoin_family = StablecoinFamily::Gold; self.prefs_dirty = true; }
            });
            ui.add_space(3.0);
            match self.prefs.stablecoin_family { StablecoinFamily::Usd => self.ui_usdj_family_card_hf108(ui), StablecoinFamily::Eur => self.ui_eurj_family_card_hf108(ui), StablecoinFamily::Gold => self.ui_xauj_family_card_hf111(ui) }
        });
    }

    fn ui_address_balances_compact(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            self.ui_icon(ui, "address-balances", 18.0);
            ui.label(egui::RichText::new("Balances").strong());
        });
        if self.initial_loading || self.wallet_sync_in_flight || self.snapshot_in_flight || HF105_CATCHUP_IN_FLIGHT.load(Ordering::SeqCst) {
            self.ui_sync_progress_bar_rows(ui, "Loading crypto balances", 3);
        }
        ui.separator();

        let card = egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8));
        card.show(ui, |ui| {
            self.ui_icon(ui, "qub", 22.0);
            ui.label(egui::RichText::new("QUB").strong());
            self.ui_explorer_route_button(ui, "assets", "Open QUB in QUB Explorer");
            ui.label(egui::RichText::new(format!("{}", self.snapshot.spendable)).strong());
            ui.small(format!("imm {}", self.snapshot.immature));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if self.ui_icon_only_button_enabled(ui, self.snapshot.wallet_keys > 0, "send", "Send QUB").clicked() { self.open_send_dialog_for("QUB"); }
                self.ui_icon_only_button_enabled(ui, false, "buy", "Buy QUB");
                self.ui_icon_only_button_enabled(ui, false, "sell", "Sell QUB");
                self.ui_icon_only_button_enabled(ui, false, "list-asset", "List QUB");
                self.ui_icon_only_button_enabled(ui, false, "offer", "Offer QUB");
                if self.ui_icon_only_button_enabled(ui, self.snapshot.wallet_keys > 0 && self.snapshot.qub_jin_infusion_active, "melt", "Melt QUB").clicked() {
                    self.open_qub_jin_dialog(QubJinMode::Melt);
                }
            });
        });

        ui.add_space(8.0);
        let card = egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8));
        card.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if self.ui_icon_selectable_button(ui, self.prefs.jin_balance_tab == JinBalanceSubTab::Coin, "jin", "Coin").clicked() {
                    self.prefs.jin_balance_tab = JinBalanceSubTab::Coin;
                    self.prefs_dirty = true;
                }
                if self.ui_icon_selectable_button(ui, self.prefs.jin_balance_tab == JinBalanceSubTab::Token, "jin-token", "Token").clicked() {
                    self.prefs.jin_balance_tab = JinBalanceSubTab::Token;
                    self.prefs_dirty = true;
                }
            });
            ui.add_space(3.0);
            match self.prefs.jin_balance_tab {
                JinBalanceSubTab::Coin => {
                    self.ui_icon(ui, "jin", 22.0);
                    ui.label(egui::RichText::new("JIN Coin").strong());
                    self.ui_explorer_route_button(ui, "assets", "Open JIN Coin in QUB Explorer");
                    ui.label(egui::RichText::new(&self.snapshot.jin_total).strong());
                    ui.small("confirmed 2+");
                    ui.small(format!("Infusion: {}", confirmed_jin_total_infusion_display(&self.snapshot.jin_total, &self.enjin_metrics.per_jin_infusion)));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if self.ui_icon_only_button_enabled(ui, self.snapshot.wallet_keys > 0, "send", "Send JIN Coin").clicked() { self.open_send_dialog_for("JIN"); }
                        if self.ui_icon_only_button_enabled(ui, self.snapshot.wallet_keys > 0, "buy", "Buy JIN public sale").clicked() { self.open_buy_jin_dialog(ui.ctx()); }
                        self.ui_icon_only_button_enabled(ui, false, "sell", "Sell JIN Coin");
                        self.ui_icon_only_button_enabled(ui, false, "list-asset", "List JIN Coin");
                        self.ui_icon_only_button_enabled(ui, false, "offer", "Offer JIN Coin");
                        if self.ui_icon_only_button_enabled(ui, self.snapshot.wallet_keys > 0 && self.snapshot.qub_jin_infusion_active, "infuse", "Infuse JIN Coin").clicked() {
                            self.open_qub_jin_dialog(QubJinMode::Infuse);
                        }
                        self.ui_icon_only_button_enabled(ui, false, "convert", "Convert disabled until bridge is live");
                    });
                }
                JinBalanceSubTab::Token => {
                    self.ui_icon(ui, "jin-token", 22.0);
                    ui.label(egui::RichText::new("JIN Token").strong());
                    ui.small("Enjin Matrixchain 4423-1");
                    ui.small(format!("Infusion: {}", self.enjin_metrics.per_jin_infusion));
                    ui.horizontal_wrapped(|ui| {
                        if self.ui_icon_only_button_enabled(ui, true, "subscan-logo", "Open Matrix Subscan").clicked() { let _ = webbrowser::open(JIN_TOKEN_SUBSCAN_URL); }
                        if self.ui_icon_only_button_enabled(ui, true, "nft-io-logo", "Open NFT.io").clicked() { let _ = webbrowser::open(JIN_TOKEN_NFT_IO_URL); }
                    });
                    ui.horizontal_wrapped(|ui| {
                        self.ui_icon_only_button_enabled(ui, false, "send", "Send JIN Token");
                        self.ui_icon_only_button_enabled(ui, false, "buy", "Buy JIN Token");
                        self.ui_icon_only_button_enabled(ui, false, "sell", "Sell JIN Token");
                        self.ui_icon_only_button_enabled(ui, false, "list-asset", "List JIN Token");
                        self.ui_icon_only_button_enabled(ui, false, "offer", "Offer JIN Token");
                        self.ui_icon_only_button_enabled(ui, false, "melt", "Melt JIN Token");
                        self.ui_icon_only_button_enabled(ui, false, "convert", "Convert disabled until bridge is live");
                    });
                }
            }
        });
        ui.add_space(8.0);
        self.ui_stablecoins_balance_card_compact_hf108(ui);
    }

    fn activity_filter_summary(&self) -> String {
        let type_s = self.tr_activity_type(self.prefs.activity_type_filter);
        let status_s = self.tr_activity_status(self.prefs.activity_status_filter);
        let dir_s = self.tr_activity_direction(self.prefs.activity_direction_filter);
        let asset_s = self.tr_activity_asset(self.prefs.activity_asset_filter);
        if type_s == "All" && status_s == "All" && dir_s == "All" && asset_s == "All" {
            "All".to_string()
        } else {
            format!("{} / {} / {} / {}", type_s, status_s, dir_s, asset_s)
        }
    }

    fn ui_address_activity_compact(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            self.ui_icon(ui, "wallet-address", 18.0);
            ui.label(egui::RichText::new("Activity").strong());
            ui.small(self.activity_filter_summary());
        });
        if self.initial_loading || self.wallet_sync_in_flight || self.snapshot_in_flight {
            self.ui_sync_progress_bar_rows(ui, "Loading activity", 3);
        }
        ui.separator();
        let filtered = self.snapshot.activity.iter()
            .filter(|e| e.matches_type(self.prefs.activity_type_filter) && e.matches_status(self.prefs.activity_status_filter) && e.matches_direction(self.prefs.activity_direction_filter) && e.matches_asset(self.prefs.activity_asset_filter))
            .take(12)
            .cloned()
            .collect::<Vec<_>>();
        if filtered.is_empty() {
            ui.small("-");
            return;
        }
        for entry in filtered {
            let icon = match entry.activity_type.as_str() { "Mining" => "next-reward", "QNS Registration" => "qns", "Library" => "list", "Conversion" => "convert", "Infusion" => "infuse", "Melt" => "melt", _ => "send" };
            let status_color = match entry.status.as_str() {
                "Mempool" | "Immature" | "Pending Decision" => egui::Color32::from_rgb(236, 190, 78),
                "Confirmed" | "Matured" => egui::Color32::from_rgb(72, 210, 120),
                _ => ui.visuals().text_color(),
            };
            let direction_color = match entry.direction.as_str() {
                "Incoming" => egui::Color32::from_rgb(72, 210, 120),
                "Outgoing" => egui::Color32::from_rgb(255, 105, 96),
                _ => ui.visuals().weak_text_color(),
            };
            let height = entry.height.map(|h| format!("#{}", h)).unwrap_or_else(|| "mem".to_string());
            ui.horizontal(|ui| {
                self.ui_icon(ui, icon, 12.0);
                let t = entry.activity_type.chars().next().unwrap_or('-');
                let s = entry.status.chars().next().unwrap_or('-');
                let d = entry.direction.chars().next().unwrap_or('-');
                ui.label(egui::RichText::new(t.to_string()).strong().size(12.0));
                ui.label(egui::RichText::new(s.to_string()).strong().size(12.0).color(status_color));
                ui.label(egui::RichText::new(d.to_string()).strong().size(12.0).color(direction_color));
                ui.label(egui::RichText::new(height).size(11.0));
            });
            ui.add_space(2.0);
        }
    }

    fn ui_address_activity(&mut self, ui: &mut egui::Ui) {
        self.ui_heading_icon(ui, "wallet-address", self.tr("Address Activity", "Address Activity"));
        ui.small("Public activity for the selected payout/default address. No private key is required.");
        if self.initial_loading || self.wallet_sync_in_flight || self.snapshot_in_flight {
            self.ui_sync_progress_bar_rows(ui, "Loading address activity", 3);
            ui.small(&self.status_line);
        }
        ui.add_space(6.0);
        let before_type = self.prefs.activity_type_filter;
        let before_status = self.prefs.activity_status_filter;
        let before_direction = self.prefs.activity_direction_filter;
        let before_asset = self.prefs.activity_asset_filter;

        let type_options = [
            (ActivityTypeFilter::All, self.tr_activity_type(ActivityTypeFilter::All)),
            (ActivityTypeFilter::Transfer, self.tr_activity_type(ActivityTypeFilter::Transfer)),
            (ActivityTypeFilter::Mining, self.tr_activity_type(ActivityTypeFilter::Mining)),
            (ActivityTypeFilter::QnsRegistration, self.tr_activity_type(ActivityTypeFilter::QnsRegistration)),
            (ActivityTypeFilter::Library, self.tr_activity_type(ActivityTypeFilter::Library)),
            (ActivityTypeFilter::Infusion, self.tr_activity_type(ActivityTypeFilter::Infusion)),
            (ActivityTypeFilter::Melt, self.tr_activity_type(ActivityTypeFilter::Melt)),
            (ActivityTypeFilter::Conversion, self.tr_activity_type(ActivityTypeFilter::Conversion)),
        ];

        let status_options = [
            (ActivityStatusFilter::All, self.tr_activity_status(ActivityStatusFilter::All)),
            (ActivityStatusFilter::Mempool, self.tr_activity_status(ActivityStatusFilter::Mempool)),
            (ActivityStatusFilter::Confirmed, self.tr_activity_status(ActivityStatusFilter::Confirmed)),
            (ActivityStatusFilter::Immature, self.tr_activity_status(ActivityStatusFilter::Immature)),
            (ActivityStatusFilter::PendingDecision, self.tr_activity_status(ActivityStatusFilter::PendingDecision)),
            (ActivityStatusFilter::Matured, self.tr_activity_status(ActivityStatusFilter::Matured)),
        ];

        let direction_options = [
            (ActivityDirectionFilter::All, self.tr_activity_direction(ActivityDirectionFilter::All)),
            (ActivityDirectionFilter::Incoming, self.tr_activity_direction(ActivityDirectionFilter::Incoming)),
            (ActivityDirectionFilter::Outgoing, self.tr_activity_direction(ActivityDirectionFilter::Outgoing)),
        ];

        let asset_options = [
            (ActivityAssetFilter::All, self.tr_activity_asset(ActivityAssetFilter::All)),
            (ActivityAssetFilter::Qub, self.tr_activity_asset(ActivityAssetFilter::Qub)),
            (ActivityAssetFilter::Jin, self.tr_activity_asset(ActivityAssetFilter::Jin)),
        ];

        ui.vertical(|ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.small(self.tr("Type", "Type"));
                    egui::ComboBox::from_id_salt("activity_type_filter")
                        .selected_text(self.tr_activity_type(self.prefs.activity_type_filter))
                        .show_ui(ui, |ui| {
                            for (f, label) in type_options {
                                ui.selectable_value(&mut self.prefs.activity_type_filter, f, label);
                            }
                        });
                });

                ui.vertical(|ui| {
                    ui.small(self.tr("Status", "Status"));
                    egui::ComboBox::from_id_salt("activity_status_filter")
                        .selected_text(self.tr_activity_status(self.prefs.activity_status_filter))
                        .show_ui(ui, |ui| {
                            for (f, label) in status_options {
                                ui.selectable_value(&mut self.prefs.activity_status_filter, f, label);
                            }
                        });
                });

                ui.vertical(|ui| {
                    ui.small(self.tr("Direction", "Direction"));
                    egui::ComboBox::from_id_salt("activity_direction_filter")
                        .selected_text(self.tr_activity_direction(self.prefs.activity_direction_filter))
                        .show_ui(ui, |ui| {
                            for (f, label) in direction_options {
                                ui.selectable_value(&mut self.prefs.activity_direction_filter, f, label);
                            }
                        });
                });
            });

            ui.add_space(4.0);

            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.small(self.tr("Asset", "Asset"));
                    egui::ComboBox::from_id_salt("activity_asset_filter")
                        .selected_text(self.tr_activity_asset(self.prefs.activity_asset_filter))
                        .show_ui(ui, |ui| {
                            for (f, label) in asset_options {
                                ui.selectable_value(&mut self.prefs.activity_asset_filter, f, label);
                            }
                        });
                });
            });
        });

        if before_type != self.prefs.activity_type_filter
            || before_status != self.prefs.activity_status_filter
            || before_direction != self.prefs.activity_direction_filter
            || before_asset != self.prefs.activity_asset_filter
        {
            self.prefs.activity_page = 0;
            self.prefs_dirty = true;
        }

        ui.add_space(6.0);

        let filtered = self.snapshot.activity.iter()
            .filter(|e| e.matches_type(self.prefs.activity_type_filter) && e.matches_status(self.prefs.activity_status_filter) && e.matches_direction(self.prefs.activity_direction_filter) && e.matches_asset(self.prefs.activity_asset_filter))
            .cloned()
            .collect::<Vec<_>>();
        let per_page = 8usize;
        let pages = filtered.len().saturating_add(per_page - 1) / per_page;
        if pages == 0 { self.prefs.activity_page = 0; }
        else if self.prefs.activity_page >= pages { self.prefs.activity_page = pages - 1; }
        let start = self.prefs.activity_page.saturating_mul(per_page);
        let end = (start + per_page).min(filtered.len());

        ui.horizontal(|ui| {
            if ui.add_enabled(self.prefs.activity_page > 0, egui::Button::new(self.tr("Previous", "Previous"))).clicked() {
                self.prefs.activity_page = self.prefs.activity_page.saturating_sub(1);
                self.prefs_dirty = true;
            }
            ui.label(format!("{}/{}", if pages == 0 { 0 } else { self.prefs.activity_page + 1 }, pages.max(1)));
            if ui.add_enabled(self.prefs.activity_page + 1 < pages, egui::Button::new(self.tr("Next", "Next"))).clicked() {
                self.prefs.activity_page += 1;
                self.prefs_dirty = true;
            }

        });
        ui.separator();

        if filtered.is_empty() {
            ui.small(self.tr("No address activity for the current filters yet.", "No address activity for the current filters yet."));
            return;
        }

        for entry in &filtered[start..end] {
            egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let icon = match entry.activity_type.as_str() { "Mining" => "next-reward", "QNS Registration" => "qns", "Library" => "list", "Conversion" => "convert", "Infusion" => "infuse", "Melt" => "melt", _ => "send" };
                    self.ui_icon(ui, icon, 16.0);
                    let status_color = match entry.status.as_str() {
                        "Mempool" | "Immature" | "Pending Decision" => egui::Color32::from_rgb(236, 190, 78),
                        "Confirmed" | "Matured" => egui::Color32::from_rgb(72, 210, 120),
                        _ => ui.visuals().text_color(),
                    };
                    let direction_color = match entry.direction.as_str() {
                        "Incoming" => egui::Color32::from_rgb(72, 210, 120),
                        "Outgoing" => egui::Color32::from_rgb(255, 105, 96),
                        _ => ui.visuals().weak_text_color(),
                    };
                    ui.label(egui::RichText::new(&entry.activity_type).strong());
                    ui.label(egui::RichText::new("-").weak());
                    ui.label(egui::RichText::new(&entry.status).strong().color(status_color));
                    ui.label(egui::RichText::new("-").weak());
                    ui.label(egui::RichText::new(&entry.direction).strong().color(direction_color));
                });
                ui.horizontal_wrapped(|ui| {
                    self.ui_icon(ui, "qub", 14.0);
                    ui.label(egui::RichText::new(&entry.amount).strong());
                    if entry.fee != "0 QUB" { ui.separator(); ui.label(format!("fee {}", entry.fee)); }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.monospace(shorten_hash(&entry.txid));
                    self.ui_explorer_entity_button(ui, "tx", &entry.txid, "Open transaction in QUB Explorer");
                    if let Some(h) = entry.height {
                        self.ui_explorer_entity_button(ui, "block", &h.to_string(), "Open containing block in QUB Explorer");
                    }
                });
                let height = entry.height.map(|h| format!("#{}", h)).unwrap_or_else(|| "mempool".to_string());
                let counterparty_display = if entry.counterparty.trim().is_empty() {
                    "-".to_string()
                } else {
                    shorten_hash(&entry.counterparty)
                };

                ui.small(format!("Block: {} | Confirmations: {}", height, entry.confirmations));
                ui.horizontal_wrapped(|ui| {
                    ui.small("Counterparty:");
                    ui.monospace(counterparty_display);
                });
                if !entry.qns_name.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.small(format!("QNS: {}", entry.qns_name));
                        self.ui_explorer_entity_button(ui, "qns", &entry.qns_name, "Open QNS name in QUB Explorer");
                    });
                }
                ui.small(&entry.details);
            });
            ui.add_space(6.0);
        }
    }

    fn ui_dashboard(&mut self, ui: &mut egui::Ui) {
        let relay_label = if self.snapshot.relay_capable { "relay capable" } else if self.snapshot.nat_private { "NAT/private" } else { "outbound" };
        let p2p_value = if self.snapshot.p2p_enabled {
            format!("{} global live / {} direct / {} known / {}", self.snapshot.global_live_peers, self.snapshot.direct_reachable_peers, self.snapshot.known_peers, relay_label)
        } else { "disabled".to_string() };
        let same_height_conflict = self.same_height_network_tip_conflict();
        let known_tip = self.best_known_network_height();
        let live_chain_heading = if same_height_conflict {
            format!(
                "Live chain data   |   {}   |   local #{} / network #{}",
                self.snapshot.network, self.snapshot.height, self.snapshot.known_network_height
            )
        } else if known_tip > self.snapshot.height {
            format!(
                "Live chain data   |   {}   |   local #{} / network #{}",
                self.snapshot.network, self.snapshot.height, known_tip
            )
        } else {
            format!(
                "Live chain data   |   {}   |   #{}",
                self.snapshot.network, self.snapshot.height
            )
        };

        egui::CollapsingHeader::new(live_chain_heading)
            .id_salt("central_live_chain_data")
            .default_open(false)
            .show(ui, |ui| {
                self.ui_heading_icon(ui, "live-chain-data", self.tr("Live chain data", "Live chain data"));
                ui.horizontal_wrapped(|ui| {
                    ui.small("Explorer:");
                    self.ui_explorer_url_button(ui, QUB_EXPLORER_URL, "Open QUB Explorer");
                    self.ui_explorer_route_button(ui, "blocks", "Open blocks in QUB Explorer");
                    self.ui_explorer_route_button(ui, "txs", "Open transactions in QUB Explorer");
                    self.ui_explorer_route_button(ui, "addresses", "Open addresses in QUB Explorer");
                    self.ui_explorer_route_button(ui, "activity", "Open activity in QUB Explorer");
                    self.ui_explorer_route_button(ui, "assets", "Open QUB/JIN assets in QUB Explorer");
                    self.ui_explorer_route_button(ui, "qns", "Open QNS in QUB Explorer");
                    self.ui_explorer_route_button(ui, "pools", "Open pools in QUB Explorer");
                    self.ui_explorer_route_button(ui, "library", "Open library in QUB Explorer");
                });
                ui.add_space(8.0);
                egui::Grid::new("chain_grid").num_columns(2).spacing([28.0, 8.0]).show(ui, |ui| {
                    self.metric_info(ui, "network", "Network", &self.snapshot.network, "Current installed network channel. Mainnet and Testnet are separate apps.");
                    self.metric_info(ui, "height", "Local height", self.snapshot.height.to_string(), "Current locally validated best block height.");
                    self.metric_info(ui, "best-block", "Local tip", shorten_hash(&self.snapshot.best_hash), "Hash of the current locally validated best block. A same-height network candidate is displayed separately until fork choice converges.");
                    self.metric_info(ui, "mempool-tx", "Mempool tx", self.snapshot.mempool_txs.to_string(), "Transactions known locally and waiting to be mined.");
                    self.metric_info(ui, "coinbase-maturity", "Coinbase maturity", format!("{} blocks", self.snapshot.coinbase_maturity), "Mining rewards become spendable after this many confirmations.");
                    self.metric_info(ui, "block-target", "Block target", format!("{} seconds", self.snapshot.target_spacing_secs), "The difficulty adjustment aims for this average block time.");
                    self.metric_info(ui, "height", "Known network tip", if self.snapshot.known_network_height == 0 { "discovering".to_string() } else { format!("#{} {}", self.snapshot.known_network_height, shorten_hash(&self.snapshot.known_network_hash)) }, "Latest official/direct network tip currently visible to the GUI. Used only for transparency and sync progress, not as consensus by itself.");
                    self.metric_info(ui, "block-target", "Recent avg block time", if self.snapshot.recent_avg_10_secs == 0 { "collecting".to_string() } else { format!("{}s / {}s", self.snapshot.recent_avg_10_secs, self.snapshot.recent_avg_20_secs) }, "Average spacing over recent 10 / 20 local blocks. This helps decide whether a future DAA consensus review is actually needed.");
                    self.metric_info(ui, "i", "DAA observation", &self.snapshot.daa_observation, "Telemetry only. QUB Core does not change difficulty adjustment rules.");
                    self.metric_info(ui, "next-reward", "Next reward", format!("{} QUB", self.snapshot.block_reward), "Base QUB block subsidy for the next block, before transaction fees.");
                    self.metric_info(ui, "halving-interval", "Halving interval", format!("{} blocks", format_u64(self.snapshot.halving_interval)), "How often the QUB block subsidy halves.");
                    self.metric_info(ui, "pow-bits", "PoW bits", &self.snapshot.pow_bits, "Compact proof-of-work target currently used by blocks.");
                    self.metric_info(ui, "p2p-peers", "P2P peers", p2p_value.clone(), "Direct peers are active TCP connections. Relay capable means this node can advertise a public address; NAT/private nodes still help with outbound block/tx relay.");
                    if !self.snapshot.stale_warning.trim().is_empty() {
                        ui.label(egui::RichText::new(&self.snapshot.stale_warning).color(egui::Color32::YELLOW));
                        ui.end_row();
                    }
                    self.metric_info(ui, "qns", "QNS", format!("{} names", self.snapshot.qns_count), "Number of QNS names registered on the active chain.");
                    let pools_metric = if self.pool_activation_ready() { format!("{} pools / active", self.snapshot.pools_count) } else { format!("{} pools / pending", self.snapshot.pools_count) };
                    self.metric_info(ui, "mining-controls", "Pools", pools_metric, "Deterministic non-custodial pooled mining with direct PPLNS coinbase outputs.");
                    let verified_metric = if self.snapshot.height + 1 >= self.snapshot.verified_governance_activation_height { format!("{} wallets / {} pools / {} mods", self.snapshot.verified_wallets_count, self.snapshot.verified_pools_count, self.snapshot.active_moderators_count) } else { format!("activates at #{}", self.snapshot.verified_governance_activation_height) };
                    self.metric_info(ui, "verified", "Verified Governance", verified_metric, "Verified Governance v1: JIN-locked verified wallets/pools, report cases, elected moderators and bounded slashing primitives. No admin custody or manual override.");
                    self.metric_info(ui, "verified", "Report cases", self.snapshot.report_cases_count.to_string(), "On-chain report cases. Reports are signals, not automatic slashes; moderator/governance review is required.");
                    self.metric_info(ui, "qub", "Initial max QUB supply", "21,000,000", "The original QUB hard cap before future QUB melt mechanics.");
                    self.metric_info(ui, "next-reward", "Mined QUB supply", &self.snapshot.mined_qub_supply, "Cumulative QUB block subsidy minted up to the current local chain height. Transaction fees are not newly minted supply.");
                    self.metric_info(ui, "melt", "Melted QUB supply", &self.snapshot.melted_qub_supply, "QUB permanently melted/redeemed for native JIN Coin after HF116 activation.");
                    self.metric_info(ui, "qub", "True max QUB supply", &self.snapshot.true_max_qub_supply, "Initial max QUB supply minus melted QUB.");
                    self.metric_info(ui, "infuse", "Active JIN inside QUB", &self.snapshot.active_jin_infused_into_qub, "Claimable native JIN Coin currently inside the true QUB supply container.");
                    self.metric_info(ui, "infuse", "Lifetime JIN infused into QUB", &self.snapshot.lifetime_jin_infused_into_qub, "Cumulative JIN Coin ever infused into QUB. This is monotonic and does not decrease on QUB melts.");
                    self.metric_info(ui, "infuse", "Per QUB infusion", &self.snapshot.jin_per_qub_infusion, "Average native JIN Coin backing per QUB. Melting QUB reduces QUB supply and active JIN proportionally, so this ratio does not drop from the melt itself.");
                    self.metric_info(ui, "jin", "Initial max JIN supply", "105,000,000 JIN", "Native JIN Coin fixed supply on QUB. JIN Token on Enjin Matrixchain is fetched separately for tokenomics telemetry.");
                    self.metric_info(ui, "melt", "Melted JIN supply", &self.enjin_metrics.melted_jin_supply, "JIN Token supply melted/redeemed on Enjin Matrixchain. Fetched directly from Matrixchain RPC when available; this is telemetry, not QUB consensus.");
                    self.metric_info(ui, "jin", "True max JIN supply", &self.enjin_metrics.true_max_jin_supply, "Current JIN Token max supply after melts on Enjin Matrixchain. Direct Matrixchain telemetry; QUB consensus still treats native JIN Coin separately.");
                    self.metric_info(ui, "jin-token", "Total infused ENJ into all JIN", &self.enjin_metrics.total_infused_enj, "Total ENJ infused into JIN Token on Enjin Matrixchain. Direct Matrixchain telemetry when available.");
                    self.metric_info(ui, "jin-token", "Per JIN infusion", &self.enjin_metrics.per_jin_infusion, "Average ENJ infusion per JIN Token on Enjin Matrixchain. Direct Matrixchain telemetry when available.");
                });
            });
        ui.add_space(10.0);

        ui.horizontal(|ui| {
            let arrow = if self.prefs.central_miner_expanded { "v" } else { ">" };
            if ui.small_button(arrow).on_hover_text("Expand/collapse Miner telemetry").clicked() {
                self.prefs.central_miner_expanded = !self.prefs.central_miner_expanded;
                self.prefs_dirty = true;
            }
            let header_response = ui.horizontal(|ui| {
                self.ui_miner_telemetry_header_hf99(ui);
            }).response;
            if header_response.clicked() {
                self.prefs.central_miner_expanded = !self.prefs.central_miner_expanded;
                self.prefs_dirty = true;
            }
        });
        if self.prefs.central_miner_expanded {
            ui.add_space(6.0);
            egui::Grid::new("miner_grid_hf99").num_columns(2).spacing([28.0, 8.0]).show(ui, |ui| {
                self.metric_info(ui, "hashrate", "CPU hashrate", format_hps(self.hash_rate_hps), "Current CPU hashing speed measured by this GUI miner.");
                self.metric_info(ui, "gpu", "GPU hashrate", if self.gpu_workers == 0 { "off".to_string() } else { format_hps(self.gpu_hash_rate_hps) }, "Current OpenCL GPU hashing contribution. It can take a short warm-up before showing non-zero values.");
                self.metric_info(ui, "total-hashes", "CPU total hashes", format_u64(self.total_hashes), "Total CPU hashes attempted since this mining session started.");
                self.metric_info(ui, "gpu", "GPU total hashes", if self.gpu_workers == 0 { "-".to_string() } else { format_u64(self.gpu_total_hashes) }, "Total GPU work items completed since this mining session started.");
                self.metric_info(ui, "cpu-workers", "CPU workers", self.miner_threads.to_string(), "CPU worker threads used by the current resource plan.");
                self.metric_info(ui, "gpu", "GPU workers", if self.gpu_workers == 0 { "off".to_string() } else { self.gpu_workers.to_string() }, "OpenCL GPU work-item batch size used by the miner.");
                self.metric_info(ui, "gpu", "GPU device", if self.gpu_device.is_empty() { "-".to_string() } else { self.gpu_device.clone() }, "OpenCL GPU selected by QUB Core for mining.");
                self.metric_info(ui, "duty", "Applied duty", if self.miner_duty == 0 { "-".to_string() } else { format!("{}% CPU / {}% GPU", self.miner_duty, self.miner_gpu_power) }, "The resource plan acknowledged by the active workers. HF128 applies GPU power as measured active/idle duty independently of batch tuning; 100% has no duty sleep.");
                self.metric_info(ui, "target-block", "Target block", if self.target_height == 0 { "-".to_string() } else { format!("#{}", self.target_height) }, "Block height currently targeted by the miner candidate.");
            });
            ui.add_space(10.0);
            self.ui_hashrate_vertical_meters(ui);
        }
        ui.add_space(10.0);

        egui::CollapsingHeader::new(format!("Peers / block stream   |   {} direct   |   {} known", self.snapshot.direct_reachable_peers, self.snapshot.known_peers))
            .id_salt("central_peers_block_stream")
            .default_open(false)
            .show(ui, |ui| self.ui_peer_modes(ui));
        ui.add_space(10.0);

        let recent_blocks_heading = if same_height_conflict {
            format!(
                "Recent chain blocks   |   local #{} / network #{}",
                self.snapshot.height, self.snapshot.known_network_height
            )
        } else if known_tip > self.snapshot.height {
            format!(
                "Recent chain blocks   |   local #{} / network #{}",
                self.snapshot.height, known_tip
            )
        } else {
            format!(
                "Recent chain blocks   |   latest #{}",
                self.snapshot.recent_blocks.first().map(|b| b.height).unwrap_or(0)
            )
        };
        egui::CollapsingHeader::new(recent_blocks_heading)
            .id_salt("central_recent_global_blocks")
            .default_open(true)
            .show(ui, |ui| self.ui_recent_global_blocks(ui));

        ui.add_space(14.0);
        if self.prefs.visual_enabled {
            if let Some(card) = &self.last_block_card {
                let age = card.at.elapsed().as_secs();
                let confirmed_icon = if self.icons.get("your-confirmed-mined-block", ui.visuals().dark_mode).is_some() { "your-confirmed-mined-block" } else { "your-pending-mined-block" };
                let (icon, title, desc) = if card.confirmed {
                    (
                        confirmed_icon,
                        format!("Your confirmed mined block #{}", card.height),
                        format!("Confirmed on the active chain with {} confirmation(s). Reward: {} | Transactions: {} | solved {}s ago", card.confirmations.max(1), card.reward, card.txs, age),
                    )
                } else {
                    (
                        "your-pending-mined-block",
                        format!("Your pending mined block #{}", card.height),
                        format!("Pending active-chain confirmation. Reward candidate: {} | Transactions: {} | {}s ago", card.reward, card.txs, age),
                    )
                };
                egui::Frame::group(ui.style())
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| { self.ui_icon(ui, icon, 30.0); ui.label(egui::RichText::new(title).size(24.0).strong()); });
                        ui.label(desc);
                        ui.monospace(shorten_hash(&card.hash));
                        if card.confirmed {
                            ui.small("This card remains visible until your next mined-block candidate appears. Coinbase rewards still mature according to network rules.");
                        } else {
                            ui.small("If a competing block wins, this pending card is removed as stale. The confirmation sound plays only after active-chain confirmation.");
                        }
                    });
            }
        }

        ui.add_space(12.0);
        egui::CollapsingHeader::new("Feature status")
            .default_open(false)
            .show(ui, |ui| {
                ui.label(&self.snapshot.features);
                ui.small("Pooled mining is active on mainnet after #9999. JIN native coin is enabled after network activation.");
            });
    }

    fn ui_peer_modes(&mut self, ui: &mut egui::Ui) {
        self.ui_heading_icon(ui, "peers-block-stream", self.tr("Peers / block stream", "Peers / block stream"));
        if self.snapshot_in_flight || HF105_CATCHUP_IN_FLIGHT.load(Ordering::SeqCst) || self.snapshot.peers.is_empty() {
            self.ui_sync_progress_bar_rows(ui, "Loading peer/block-stream view", 2);
            ui.small("QUB Core shows cached/local state first, then refreshes official/direct peer telemetry when the bounded catch-up pulse completes.");
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let web_selected = self.prefs.peer_view_mode == PeerViewMode::Web;
            let list_selected = self.prefs.peer_view_mode == PeerViewMode::List;
            if self.ui_icon_selectable_button(ui, web_selected, "web-map", "Web map").clicked() { self.prefs.peer_view_mode = PeerViewMode::Web; self.prefs_dirty = true; }
            if self.ui_icon_selectable_button(ui, list_selected, "list", "List").clicked() { self.prefs.peer_view_mode = PeerViewMode::List; self.prefs_dirty = true; }
            ui.add_space(12.0);
            ui.label("Zoom");
            if ui.add(egui::Slider::new(&mut self.prefs.peer_zoom, 0.65..=1.80).show_value(false)).changed() { self.prefs_dirty = true; }
        });
        ui.add_space(8.0);
        match self.prefs.peer_view_mode {
            PeerViewMode::Web => self.ui_peer_web(ui),
            PeerViewMode::List => self.ui_peer_list(ui),
        }
    }

    fn ui_peer_web(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width().max(820.0);
        let stream_w = (280.0_f32 * self.prefs.peer_zoom).clamp(245.0_f32, 360.0_f32);
        let height = (520.0_f32 * self.prefs.peer_zoom).clamp(420.0_f32, 720.0_f32);
        let map_side = (height - 58.0).min(width - stream_w - 64.0).max(360.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        let bg = if ui.visuals().dark_mode { egui::Color32::from_rgba_unmultiplied(15, 18, 25, 235) } else { egui::Color32::from_rgba_unmultiplied(236, 241, 247, 245) };
        painter.rect_filled(rect, 12, bg);

        let t = self.app_started.elapsed().as_secs_f32();
        let text = ui.visuals().strong_text_color();
        let muted = if ui.visuals().dark_mode { egui::Color32::from_gray(80) } else { egui::Color32::from_gray(165) };
        let map_rect = egui::Rect::from_min_size(
            rect.left_top() + egui::vec2(16.0, 40.0),
            egui::vec2(map_side, map_side),
        );
        draw_privacy_world_map(&painter, map_rect, ui.visuals().dark_mode);

        painter.text(
            rect.left_top() + egui::vec2(18.0, 10.0),
            egui::Align2::LEFT_TOP,
            "Global miner map - approximate / privacy-preserving",
            egui::FontId::proportional(13.0),
            text,
        );

        // Local user node. This is deliberately a coarse pseudo-region: the GUI never
        // geolocates or reveals exact IPs.
        let local_key = if self.prefs.payout_address.trim().is_empty() { "local" } else { self.prefs.payout_address.trim() };
        let local_pos = privacy_region_position(local_key, 0, map_rect, t, true);
        let local_active = self.local_mined_active();
        let local_color = if local_active { egui::Color32::from_rgb(66, 220, 120) } else { ui.visuals().selection.bg_fill };
        painter.circle_filled(local_pos, 10.0 * self.prefs.peer_zoom, local_color);
        painter.circle_stroke(local_pos, 18.0 + (t.sin() + 1.0) * 2.0, egui::Stroke::new(1.0, local_color));
        painter.text(local_pos + egui::vec2(0.0, 20.0), egui::Align2::CENTER_CENTER, "you", egui::FontId::proportional(12.0), text);
        if local_active {
            painter.text(local_pos + egui::vec2(0.0, -22.0), egui::Align2::CENTER_CENTER, " mined", egui::FontId::proportional(11.0), egui::Color32::from_rgb(66, 220, 120));
        }

        // Show pools as larger privacy-preserving clusters. We do not expose IPs or exact
        // coordinates; dots are only a visual hint of active pool size.
        for (pidx, pool) in self.snapshot.pools.iter().enumerate().take(12) {
            let key = if pool.pool_id.is_empty() { pool.name.as_str() } else { pool.pool_id.as_str() };
            let pos = privacy_region_position(key, pidx + 97, map_rect, t, false);
            let radius = (18.0 + (pool.active_miners as f32).sqrt() * 3.0).clamp(18.0, 42.0) * self.prefs.peer_zoom.clamp(0.75, 1.25);
            let color = egui::Color32::from_rgb(245, 158, 66);
            painter.circle_stroke(pos, radius, egui::Stroke::new(1.6, color));
            painter.circle_filled(pos, 4.0, color);
            let dot_count = pool.active_miners.min(18);
            for didx in 0..dot_count {
                let angle = (didx as f32 / dot_count.max(1) as f32) * std::f32::consts::TAU + t * 0.15;
                let dpos = pos + egui::vec2(angle.cos() * radius * 0.55, angle.sin() * radius * 0.55);
                painter.circle_filled(dpos, 2.4, egui::Color32::from_rgb(255, 215, 115));
            }
            let label = format!("{} {}", if pool.name.is_empty() { "Pool" } else { pool.name.as_str() }, shorten_hash(&pool.pool_id));
            painter.text(pos + egui::vec2(0.0, radius + 12.0), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(10.0), text);
        }

        let peers = &self.snapshot.peers;
        for (idx, peer) in peers.iter().enumerate().take(64) {
            let key = peer_region_key(peer);
            let pos = privacy_region_position(&key, idx + 1, map_rect, t, false);
            let color = peer_status_color(peer, ui);
            let radius = if peer.reachable { 7.5 } else if peer.global_live { 6.5 } else { 5.0 } * self.prefs.peer_zoom;
            if peer.reachable || peer.global_live {
                painter.line_segment([local_pos, pos], egui::Stroke::new(if peer.reachable { 1.1 } else { 0.6 }, color.linear_multiply(0.55)));
                let pulse = 1.0 + ((t * 2.0 + idx as f32).sin() + 1.0) * 0.5;
                painter.circle_stroke(pos, radius + 4.0 + pulse, egui::Stroke::new(0.7, color.linear_multiply(0.55)));
            }
            painter.circle_filled(pos, radius, color);
            if idx < 18 {
                painter.text(pos + egui::vec2(0.0, 15.0), egui::Align2::CENTER_CENTER, peer_identity_label(peer), egui::FontId::monospace(9.5), text);
            }
        }
        if peers.is_empty() {
            painter.text(map_rect.center(), egui::Align2::CENTER_CENTER, "Waiting for global peer telemetry...", egui::FontId::proportional(14.0), muted);
        }

        let legend_y = map_rect.bottom() - 20.0;
        let legend_x = map_rect.left() + 12.0;
        draw_legend_dot(&painter, egui::pos2(legend_x, legend_y), egui::Color32::from_rgb(72, 168, 255), "direct", text);
        draw_legend_dot(&painter, egui::pos2(legend_x + 86.0, legend_y), egui::Color32::from_rgb(66, 220, 120), "global live", text);
        draw_legend_dot(&painter, egui::pos2(legend_x + 210.0, legend_y), muted, "offline/stale", text);

        painter.text(
            map_rect.left_top() + egui::vec2(12.0, 12.0),
            egui::Align2::LEFT_TOP,
            format!("{} global live - {} direct - {} known", self.snapshot.global_live_peers, self.snapshot.direct_reachable_peers, self.snapshot.known_peers),
            egui::FontId::proportional(12.0),
            text,
        );

        let block_x = map_rect.right() + 24.0;
        let block_w = (rect.right() - block_x - 16.0).max(240.0);
        let block_h = (54.0_f32 * self.prefs.peer_zoom).clamp(48.0_f32, 72.0_f32);
        let blocks = &self.snapshot.recent_blocks;
        painter.text(egui::pos2(block_x, rect.top() + 10.0), egui::Align2::LEFT_TOP, "Global block stream", egui::FontId::proportional(13.0), text);
        for (idx, card) in blocks.iter().take(8).enumerate() {
            let age = block_age_secs(card) as f32;
            let alpha = (238.0 - idx as f32 * 34.0 - age * 0.7).clamp(35.0, 238.0) as u8;
            let y = rect.top() + 34.0 + idx as f32 * (block_h + 15.0) + age.min(1.0) * 2.0;
            if y > rect.bottom() - block_h { continue; }
            let block_rect = egui::Rect::from_min_size(egui::pos2(block_x, y), egui::vec2(block_w, block_h));
            let fill = if is_local_block(card, &self.prefs.payout_address) { egui::Color32::from_rgba_unmultiplied(64, 150, 96, alpha) } else { egui::Color32::from_rgba_unmultiplied(66, 102, 145, alpha) };
            painter.rect_filled(block_rect, 8, fill);
            painter.text(block_rect.left_top() + egui::vec2(10.0, 10.0), egui::Align2::LEFT_TOP, format!("#{}  {}", card.height, card.reward), egui::FontId::proportional(13.0), egui::Color32::from_rgba_unmultiplied(255, 255, 255, alpha));
            painter.text(block_rect.left_bottom() + egui::vec2(10.0, -10.0), egui::Align2::LEFT_BOTTOM, shorten_hash(&card.hash), egui::FontId::monospace(11.0), egui::Color32::from_rgba_unmultiplied(255, 255, 255, alpha));
            let miner_label = block_miner_label(card, &self.prefs.payout_address);
            painter.text(block_rect.right_top() + egui::vec2(-10.0, 10.0), egui::Align2::RIGHT_TOP, miner_label, egui::FontId::proportional(11.0), egui::Color32::from_rgba_unmultiplied(190, 255, 210, alpha));
        }
        if blocks.is_empty() {
            painter.text(egui::pos2(block_x, rect.top() + 36.0), egui::Align2::LEFT_TOP, "Global blocks will stream here", egui::FontId::proportional(13.0), text);
        }
    }

    fn ui_connection_icon(&self, ui: &mut egui::Ui, online: bool) {
        let texture = if online { self.online_icon.as_ref() } else { self.offline_icon.as_ref() };
        if let Some(texture) = texture {
            let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(14.0, 14.0));
            ui.add(egui::Image::from_texture(sized));
        } else {
            let color = if online { egui::Color32::from_rgb(66, 220, 120) } else { ui.visuals().weak_text_color() };
            ui.colored_label(color, if online { "online" } else { "offline" });
        }
    }

    fn ui_peer_list(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                self.ui_connection_icon(ui, self.miner.is_some());
                ui.label(egui::RichText::new("Local miner").strong());
                ui.monospace(if self.prefs.payout_address.trim().is_empty() { "Guest".to_string() } else { shorten_hash(self.prefs.payout_address.trim()) });
                ui.separator();
                ui.label(format_hps(self.hash_rate_hps));
                ui.separator();
                ui.label(if self.miner.is_some() { "mining" } else { "idle" });
            });
            ui.small("Green dot means this local public address mined a block recently. IPs are hidden; peer status is global when direct TCP is not possible.");
        });
        ui.add_space(8.0);

        self.ui_icon_label(ui, "peers-other-miners", "Peers / other miners");
        if self.snapshot.peers.is_empty() {
            ui.small("No global peer telemetry yet. QUB Core is using automatic discovery / DNS seed peer exchange.");
        } else {
            egui::Grid::new("peer_status_grid").num_columns(5).spacing([18.0, 6.0]).striped(true).show(ui, |ui| {
                ui.label(egui::RichText::new("Status").weak());
                ui.label(egui::RichText::new("Public address").weak());
                ui.label(egui::RichText::new("Height").weak());
                ui.label(egui::RichText::new("Tip").weak());
                ui.label(egui::RichText::new("Role").weak());
                ui.end_row();
                for peer in &self.snapshot.peers {
                    ui.horizontal(|ui| {
                        self.ui_connection_icon(ui, peer.reachable || peer.global_live);
                        ui.colored_label(peer_status_color(peer, ui), peer_status_text(peer));
                    });
                    ui.monospace(peer_identity_label(peer));
                    ui.label(peer.height.map(|h| format!("#{h}")).unwrap_or_else(|| "-".to_string()));
                    ui.monospace(if peer.tip_hash.is_empty() { "-".to_string() } else { shorten_hash(&peer.tip_hash) });
                    ui.small(peer_activity_text(peer));
                    ui.end_row();
                }
            });
        }
    }


    fn ui_recent_global_blocks(&mut self, ui: &mut egui::Ui) {
        self.ui_icon_label(ui, "recent-global-blocks", "Recent chain blocks");
        if self.snapshot_in_flight || HF105_CATCHUP_IN_FLIGHT.load(Ordering::SeqCst) {
            self.ui_sync_progress_bar_rows(ui, "Refreshing recent chain blocks", 2);
            ui.small("Recent blocks stay visible while QUB Core checks whether the official/network tip moved.");
        }
        if self.snapshot.recent_blocks.is_empty() {
            ui.small("No chain blocks loaded yet. Local disk state loads first; network catch-up runs detached.");
            return;
        }

        let known_tip = self
            .best_known_network_height()
            .max(self.snapshot.known_network_height)
            .max(self.snapshot.direct_network_height);
        let local_latest = self
            .snapshot
            .recent_blocks
            .first()
            .map(|block| block.height)
            .unwrap_or(0);
        let same_height_conflict = self.same_height_network_tip_conflict();

        if same_height_conflict {
            ui.colored_label(
                egui::Color32::from_rgb(236, 190, 78),
                format!(
                    "Equal-height competing tips at #{}: local {} / network {}. QUB Core displays both candidates separately while cumulative work or verified re-anchor resolves the branch.",
                    self.snapshot.height,
                    shorten_hash(&self.snapshot.best_hash),
                    shorten_hash(&self.snapshot.known_network_hash),
                ),
            );
        } else if known_tip > local_latest {
            ui.small(format!(
                "Network tip is #{}; the local validated block list is catching up from #{}. The network row below remains provisional until local consensus replay completes.",
                known_tip, local_latest
            ));
        }

        egui::Grid::new("block_history_grid")
            .num_columns(7)
            .spacing([30.0, 6.0])
            .striped(true)
            .show(ui, |ui| {
                ui.label(egui::RichText::new("Block").weak());
                ui.label(egui::RichText::new("Reward").weak());
                ui.label(egui::RichText::new("Txs").weak());
                ui.label(egui::RichText::new("Age").weak());
                ui.label(egui::RichText::new("Mined by").weak());
                ui.label(egui::RichText::new("Hash").weak());
                ui.label(egui::RichText::new("Explorer").weak());
                ui.end_row();

                if known_tip > local_latest || same_height_conflict {
                    let network_help = if same_height_conflict {
                        "Independent network sources report a different block hash at the same height as the local validated tip. This is shown separately from local history; it is not inserted into local chain data until full validation/fork-choice succeeds."
                    } else {
                        "Latest known network block is provisional and has not been locally fetched/validated yet. Treat mined blocks as pending until local consensus replay catches up."
                    };
                    let network_label = if same_height_conflict {
                        format!("network #{}", known_tip)
                    } else {
                        format!("pending #{}", known_tip)
                    };
                    ui_recent_block_cell(ui, network_label, true, false, network_help);
                    ui_recent_block_cell(
                        ui,
                        if same_height_conflict {
                            "competing network candidate"
                        } else {
                            "pending local validation"
                        },
                        true,
                        false,
                        network_help,
                    );
                    ui_recent_block_cell(ui, "-", true, false, network_help);
                    ui_recent_block_cell(
                        ui,
                        if same_height_conflict { "same height" } else { "catching up" },
                        true,
                        false,
                        network_help,
                    );
                    ui_recent_block_cell(ui, "official/direct tip", true, false, network_help);
                    let tip_hash = if self.snapshot.known_network_hash.trim().is_empty() {
                        "-".to_string()
                    } else {
                        shorten_hash(&self.snapshot.known_network_hash)
                    };
                    ui_recent_block_cell(ui, tip_hash, true, true, network_help);
                    if self.snapshot.known_network_hash.trim().is_empty() {
                        self.ui_explorer_entity_button(
                            ui,
                            "block",
                            &known_tip.to_string(),
                            "Open known network height in QUB Explorer",
                        );
                    } else {
                        self.ui_explorer_entity_button(
                            ui,
                            "block",
                            &self.snapshot.known_network_hash,
                            "Open known network candidate in QUB Explorer",
                        );
                    }
                    ui.end_row();

                    if known_tip > local_latest.saturating_add(1) {
                        let missing = known_tip.saturating_sub(local_latest).saturating_sub(1);
                        let gap_help = "QUB Core knows the network tip is ahead and is fetching the missing intermediate blocks. Mining waits for the higher-work chain view; this row is informational only.";
                        ui_recent_block_cell(
                            ui,
                            format!(
                                "gap #{}..#{}",
                                local_latest.saturating_add(1),
                                known_tip.saturating_sub(1)
                            ),
                            true,
                            false,
                            gap_help,
                        );
                        ui_recent_block_cell(
                            ui,
                            format!("fetching {missing} block(s)"),
                            true,
                            false,
                            gap_help,
                        );
                        ui_recent_block_cell(ui, "-", true, false, gap_help);
                        ui_recent_block_cell(ui, "syncing", true, false, gap_help);
                        ui_recent_block_cell(ui, "official/direct gap", true, false, gap_help);
                        ui_recent_block_cell(ui, "-", true, false, gap_help);
                        ui.label("-");
                        ui.end_row();
                    }
                }

                let mut previous_rendered_height: Option<u32> = None;
                for (idx, card) in self.snapshot.recent_blocks.iter().enumerate() {
                    if let Some(prev_height) = previous_rendered_height {
                        if prev_height > card.height.saturating_add(1) {
                            let missing = prev_height.saturating_sub(card.height).saturating_sub(1);
                            let gap_help = "There is a gap between visible local block rows. QUB Core is fetching those intermediate blocks before treating the list as complete.";
                            ui_recent_block_cell(
                                ui,
                                format!(
                                    "gap #{}..#{}",
                                    card.height.saturating_add(1),
                                    prev_height.saturating_sub(1)
                                ),
                                true,
                                false,
                                gap_help,
                            );
                            ui_recent_block_cell(
                                ui,
                                format!("fetching {missing} block(s)"),
                                true,
                                false,
                                gap_help,
                            );
                            ui_recent_block_cell(ui, "-", true, false, gap_help);
                            ui_recent_block_cell(ui, "syncing", true, false, gap_help);
                            ui_recent_block_cell(
                                ui,
                                "missing intermediate blocks",
                                true,
                                false,
                                gap_help,
                            );
                            ui_recent_block_cell(ui, "-", true, false, gap_help);
                            ui.label("-");
                            ui.end_row();
                        }
                    }
                    previous_rendered_height = Some(card.height);

                    let confirmations = if known_tip >= card.height {
                        known_tip.saturating_sub(card.height).saturating_add(1)
                    } else {
                        0
                    };
                    let local_conflict_row = same_height_conflict
                        && idx == 0
                        && card.height == self.snapshot.height
                        && card.hash == self.snapshot.best_hash;
                    let is_actual_latest_row = known_tip > 0 && card.height == known_tip;
                    let is_local_latest_without_network_tip = known_tip == 0 && idx == 0;
                    let pending_finality = local_conflict_row
                        || is_actual_latest_row
                        || is_local_latest_without_network_tip;
                    let finality_hover = if local_conflict_row {
                        format!(
                            "Locally validated candidate at #{} ({}). A different network candidate ({}) is visible at the same height. Both are shown separately until fork choice converges.",
                            card.height,
                            shorten_hash(&card.hash),
                            shorten_hash(&self.snapshot.known_network_hash),
                        )
                    } else if pending_finality {
                        if confirmations <= 1 {
                            "Latest known block: 1 confirmation. Treat it as pending until 2+ confirmations. If another valid block wins, this row can be replaced and a mined reward may disappear before finality.".to_string()
                        } else {
                            "Latest visible block. Confirmations are still being measured; QUB Core treats blocks as much safer at 2+ confirmations.".to_string()
                        }
                    } else {
                        format!(
                            "{} confirmation(s). This block is past the latest-row pending-finality warning.",
                            confirmations.max(1)
                        )
                    };
                    let block_label = if local_conflict_row {
                        format!("local #{}", card.height)
                    } else if pending_finality {
                        format!("pending #{}", card.height)
                    } else {
                        format!("#{}", card.height)
                    };
                    ui_recent_block_cell(ui, block_label, pending_finality, false, &finality_hover);
                    ui_recent_block_cell(
                        ui,
                        card.reward.clone(),
                        pending_finality,
                        false,
                        &finality_hover,
                    );
                    ui_recent_block_cell(
                        ui,
                        card.txs.to_string(),
                        pending_finality,
                        false,
                        &finality_hover,
                    );
                    ui_recent_block_cell(
                        ui,
                        format_block_age(card),
                        pending_finality,
                        false,
                        &finality_hover,
                    );
                    ui_recent_block_miner_cell(
                        ui,
                        card,
                        block_miner_label(card, &self.prefs.payout_address),
                        pending_finality,
                        &finality_hover,
                    );
                    ui_recent_block_cell(
                        ui,
                        shorten_hash(&card.hash),
                        pending_finality,
                        true,
                        &finality_hover,
                    );
                    self.ui_explorer_entity_button(
                        ui,
                        "block",
                        &card.hash,
                        "Open block in QUB Explorer",
                    );
                    ui.end_row();
                }
            });
    }

    fn status_history_category(status: &str) -> Option<&'static str> {
        let lower = status.to_ascii_lowercase();
        if lower.contains("catch-up pulse")
            || lower.contains("heartbeat catch-up")
            || lower.contains("detached catch-up:")
            || lower.contains("catch-up could not acquire")
            || lower.contains("catch-up request active")
            || lower.contains("catch-up ended with")
            || lower.contains("catch-up verified the fresh")
            || lower.contains("local wallet snapshot")
            || lower.contains("startup/background chain refresh")
            || lower.contains("catch-up writer active")
            || lower.contains("snapshot is still completing")
        {
            Some("background-sync")
        } else if lower.contains("mining is waiting")
            || lower.contains("mining paused")
            || lower.contains("awaiting explicit peer acknowledgement")
            || lower.contains("competing tip")
            || lower.contains("re-anchor")
        {
            Some("mining-wait")
        } else {
            None
        }
    }

    fn record_status_history(&mut self) {
        let current = self.status_line.trim();
        if current.is_empty() || current == self.last_recorded_status {
            return;
        }
        let elapsed = self.app_started.elapsed().as_secs();
        let rendered = format!("[+{elapsed}s] {current}");

        // HF126: background sync and waiting states update frequently. Keep one
        // live history row per category instead of flooding the bottom panel with
        // alternating heartbeat/pulse messages every few seconds.
        if let Some(category) = Self::status_history_category(current) {
            if let Some(existing) = self
                .status_history
                .iter_mut()
                .rev()
                .take(6)
                .find(|line| Self::status_history_category(line) == Some(category))
            {
                *existing = rendered;
                self.last_recorded_status = current.to_string();
                return;
            }
        }

        self.status_history.push_back(rendered);
        while self.status_history.len() > 12 {
            self.status_history.pop_front();
        }
        self.last_recorded_status = current.to_string();
    }

    fn local_mined_active(&self) -> bool {
        self.last_local_mined_at
            .map(|at| at.elapsed() <= Duration::from_secs(LOCAL_ACTIVE_DOT_SECS))
            .unwrap_or(false)
    }

    fn mining_status_texture(&self, dark_mode: bool) -> Option<&egui::TextureHandle> {
        let elapsed = self.mining_phase_started_at.map(|t| t.elapsed()).unwrap_or_else(|| self.app_started.elapsed());
        match self.mining_phase {
            MiningPhase::Off => {
                if self.prefs.payout_address.trim().is_empty() { None }
                else if dark_mode { self.mining_off_icon_white.as_ref().or(self.mining_off_icon.as_ref()) }
                else { self.mining_off_icon.as_ref().or(self.mining_off_icon_white.as_ref()) }
            }
            MiningPhase::Preparing => {
                let anim = if dark_mode { self.mining_prep_anim_white.as_ref().or(self.mining_prep_anim.as_ref()) }
                    else { self.mining_prep_anim.as_ref().or(self.mining_prep_anim_white.as_ref()) };
                anim.and_then(|a| a.texture_at(elapsed))
                    .or_else(|| if dark_mode { self.mining_off_icon_white.as_ref().or(self.mining_off_icon.as_ref()) } else { self.mining_off_icon.as_ref().or(self.mining_off_icon_white.as_ref()) })
            }
            MiningPhase::Mining => {
                let anim = if dark_mode { self.mining_on_anim_white.as_ref().or(self.mining_on_anim.as_ref()) }
                    else { self.mining_on_anim.as_ref().or(self.mining_on_anim_white.as_ref()) };
                anim.and_then(|a| a.texture_at(elapsed))
                    .or_else(|| if dark_mode { self.mining_off_icon_white.as_ref().or(self.mining_off_icon.as_ref()) } else { self.mining_off_icon.as_ref().or(self.mining_off_icon_white.as_ref()) })
            }
        }
    }

    fn ui_status(&mut self, ui: &mut egui::Ui) {
        egui::Frame::default().inner_margin(egui::Margin::same(12)).show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(texture) = self.mining_status_texture(ui.visuals().dark_mode) {
                    let sized = egui::load::SizedTexture::new(texture.id(), egui::vec2(40.0, 40.0));
                    ui.add(egui::Image::from_texture(sized));
                    ui.add_space(6.0);
                }
                let preparing_recent = matches!(self.mining_phase, MiningPhase::Preparing)
                    && self.mining_phase_started_at.map(|at| at.elapsed() < Duration::from_secs(45)).unwrap_or(false);
                let wallet_sync_recent = self.wallet_sync_in_flight && self.last_wallet_sync.elapsed() < Duration::from_secs(60);
                let snapshot_recent = self.snapshot_in_flight && self.last_refresh.elapsed() < Duration::from_secs(60);
                if preparing_recent || wallet_sync_recent || snapshot_recent || self.update_check_in_flight || self.tx_status_in_flight || self.pool_rx.is_some() {
                    ui.spinner();
                }
                let replay_status = validation_progress::snapshot(&self.snapshot.data_dir)
                    .map(|replay| format!("Validating saved chain: checked #{} / #{} | {}s elapsed | observed network #{}",
                        replay.checked_height, replay.target_height, replay.elapsed_seconds, self.best_known_network_height()));
                ui.label(egui::RichText::new(replay_status.as_deref().unwrap_or(&self.status_line)).strong());
                if let Some(success) = &self.last_success {
                    ui.separator();
                    ui.label(success);
                }
                if let Some(err) = &self.last_error {
                    ui.separator();
                    let lower = err.to_lowercase();
                    let is_warning = lower.contains("paused")
                        || lower.contains("sync is taking")
                        || lower.contains("startup sync")
                        || lower.contains("background")
                        || lower.contains("snapshot refresh took too long")
                        || lower.contains("released")
                        || lower.contains("warning")
                        || lower.contains("stale")
                        || lower.contains("retrying")
                        || lower.contains("candidate");
                    let color = if is_warning { egui::Color32::from_rgb(236, 190, 78) } else { egui::Color32::RED };
                    ui.colored_label(color, err);
                }
            });
            if self.status_history.len() > 1 {
                ui.separator();
                for line in self.status_history.iter().rev().take(4).rev() {
                    ui.small(egui::RichText::new(line).monospace().weak());
                }
            }
        });
    }
}

fn metric(ui: &mut egui::Ui, label: impl Into<String>, value: impl Into<String>) {
    ui.label(egui::RichText::new(label.into()).weak());
    ui.label(egui::RichText::new(value.into()).strong());
    ui.end_row();
}

fn cli_config_path() -> Option<String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let pos = args.iter().position(|a| a == "--config")?;
    args.get(pos + 1).cloned()
}

fn load_gui_prefs() -> Result<GuiPrefs> {
    let path = app_write_path(PREFS_FILE);
    let raw = std::fs::read_to_string(&path)?;
    Ok(serde_json::from_str(&raw)?)
}

fn save_gui_prefs(prefs: &GuiPrefs) -> Result<()> {
    let path = app_write_path(PREFS_FILE);
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    std::fs::write(path, serde_json::to_string_pretty(prefs)?)?;
    Ok(())
}

fn app_base_dir() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if cwd.join("config").is_dir() || cwd.join("Cargo.toml").is_file() {
        return cwd;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            return parent.to_path_buf();
        }
    }
    cwd
}

fn app_write_path(path: &str) -> PathBuf {
    let p = PathBuf::from(path);
    if p.is_absolute() { p } else { app_base_dir().join(p) }
}

fn consume_hf86_post_update_restart_marker() -> bool {
    let path = app_write_path(HF105_POST_UPDATE_RESTART_MARKER);
    if path.exists() {
        let _ = std::fs::remove_file(path);
        true
    } else {
        false
    }
}

fn consume_update_install_error() -> Option<String> {
    let path = app_write_path(UPDATE_INSTALL_RESULT_PATH);
    let message = std::fs::read_to_string(&path).ok()?;
    // Keep a failed-update receipt until a successful helper clears it. This
    // prevents an automatic install/crash loop after the next manual launch.
    let message = message.trim().to_string();
    (!message.is_empty()).then_some(message)
}

fn resolve_app_read_path(path: &str) -> PathBuf {
    let p = PathBuf::from(path);
    if p.is_absolute() || p.exists() {
        return p;
    }
    let base = app_base_dir();
    let beside_base = base.join(&p);
    if beside_base.exists() {
        return beside_base;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let beside_exe = exe_dir.join(&p);
            if beside_exe.exists() {
                return beside_exe;
            }
            if let Some(project_root) = exe_dir.parent().and_then(|p| p.parent()) {
                let project_candidate = project_root.join(&p);
                if project_candidate.exists() {
                    return project_candidate;
                }
            }
        }
    }
    p
}

fn chain_file_height(data_dir: &Path) -> Option<u32> {
    // HF123/v1.8.0: never parse a 100+ MiB chain.json merely to discover a
    // sibling data directory height. Prefer the tiny operational metadata and
    // Fast Chain Engine pointer; legacy JSON is used only as a last-resort
    // bounded stream scan through the library loader later.
    for path in [
        data_dir.join("chain-status.json"),
        data_dir.join("chain-v2").join("CURRENT.json"),
    ] {
        let Ok(raw) = std::fs::read_to_string(&path) else { continue; };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else { continue; };
        if let Some(height) = value
            .get("height")
            .or_else(|| value.get("committed_height"))
            .and_then(|v| v.as_u64())
        {
            if height <= u32::MAX as u64 {
                return Some(height as u32);
            }
        }
    }
    None
}

fn best_sibling_data_dir_for_network(network: &str) -> Option<PathBuf> {
    let base = app_base_dir();
    let parent = base.parent()?;
    let mut best: Option<(u32, PathBuf)> = None;
    for entry in std::fs::read_dir(parent).ok()? {
        let Ok(entry) = entry else { continue; };
        let Ok(ft) = entry.file_type() else { continue; };
        if !ft.is_dir() { continue; }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("qubd-v") { continue; }
        let candidate = entry.path().join("data").join(network);
        let Some(height) = chain_file_height(&candidate) else { continue; };
        if height == 0 { continue; }
        if best.as_ref().map(|(h, _)| height > *h).unwrap_or(true) {
            best = Some((height, candidate));
        }
    }
    best.map(|(_, path)| path)
}

fn resolve_gui_data_dir(settings: &Settings) -> PathBuf {
    let configured = PathBuf::from(&settings.node.data_dir);
    let resolved = if configured.is_absolute() { configured } else { app_base_dir().join(configured) };

    // Local dev/test smoke often extracts a new qubd-vX.Y.Z folder without copying
    // data/mainnet. Do not silently create/use a fresh genesis chain when a sibling
    // qubd-v* folder has the real network chain. Installer installs normally keep
    // the same application base, so this fallback is only used when the configured
    // data dir has no useful chain history.
    let local_height = chain_file_height(&resolved).unwrap_or(0);
    if local_height > 0 || !matches!(settings.network.name.as_str(), "mainnet" | "testnet") {
        return resolved;
    }

    best_sibling_data_dir_for_network(&settings.network.name).unwrap_or(resolved)
}

fn load_gui_settings(config_path: &str) -> Result<Settings> {
    let resolved_config = resolve_app_read_path(config_path);
    let mut settings = Settings::load_from_path(&resolved_config)?;
    let data_dir = resolve_gui_data_dir(&settings);
    settings.node.data_dir = data_dir.to_string_lossy().to_string();
    Ok(settings)
}

fn format_activity_amount(net_atoms: i128) -> String {
    let sign = if net_atoms < 0 { "-" } else { "" };
    let atoms = net_atoms.unsigned_abs() as u64;
    let amt = Amount::from_atoms(atoms).map(|a| a.to_string()).unwrap_or_else(|_| "0".to_string());
    format!("{}{} QUB", sign, amt)
}

fn format_activity_fee(fee_atoms: u64) -> String {
    Amount::from_atoms(fee_atoms).map(|a| format!("{} QUB", a)).unwrap_or_else(|_| "0 QUB".to_string())
}

fn build_address_activity(settings: &Settings, chain: &ChainState, wallet: &WalletFile, wallet_scripts: &std::collections::HashSet<Vec<u8>>, payout_address: &str) -> Vec<AddressActivityEntry> {
    build_address_activity_window(settings, chain, wallet, wallet_scripts, payout_address, 1)
}

fn build_address_activity_recent(settings: &Settings, chain: &ChainState, wallet: &WalletFile, wallet_scripts: &std::collections::HashSet<Vec<u8>>, payout_address: &str, window_blocks: usize) -> Vec<AddressActivityEntry> {
    // HF106/v1.6.9: keep UI snapshots strictly bounded. The right activity panel
    // needs recent/pending context for debugging; it must not pre-index the whole
    // historical chain on every GUI tick.
    let bounded = window_blocks.clamp(128, 768);
    let start = chain.blocks.len().saturating_sub(bounded).max(1);
    build_address_activity_window(settings, chain, wallet, wallet_scripts, payout_address, start)
}

fn build_address_activity_window(settings: &Settings, chain: &ChainState, wallet: &WalletFile, wallet_scripts: &std::collections::HashSet<Vec<u8>>, payout_address: &str, activity_start_height: usize) -> Vec<AddressActivityEntry> {
    let mut owned_addresses = wallet.keys.iter().map(|k| k.address.clone()).collect::<std::collections::HashSet<_>>();
    if !payout_address.trim().is_empty() { owned_addresses.insert(payout_address.trim().to_string()); }
    let mut known_outputs: HashMap<OutPoint, (TxOut, u32, bool)> = HashMap::new();
    let mut rows: Vec<AddressActivityEntry> = Vec::new();
    let tip_height = chain.height();

    let mut handle_tx = |tx: &Transaction, height: Option<u32>, block_time: u32, status_override: Option<&str>, block_jin_reward_units: u128, known_outputs: &mut HashMap<OutPoint, (TxOut, u32, bool)>, rows: &mut Vec<AddressActivityEntry>| {
        let txid = tx.txid();
        let is_coinbase = tx.is_coinbase();
        let mined_jin_reward_units = if is_coinbase { block_jin_reward_units } else { 0 };
        let regs = qns_registrations_in_tx(tx, settings);
        let qns_name = regs.first().map(|(_, reg, _)| reg.name.clone()).unwrap_or_default();
        let qns_targets_owned = regs.iter().any(|(_, reg, _)| owned_addresses.contains(&reg.address));
        let library_markers = library_markers_in_tx(tx, settings);
        let library_label = library_markers.first().map(|(_, marker, _)| match marker {
            LibraryMarker::Post { title, .. } => format!("Library post: {}", title),
            LibraryMarker::Comment { post_id, .. } => format!("Library comment on {}", shorten_hash(post_id)),
            LibraryMarker::Vote { target_kind, target_id, up, .. } => format!("Library {}vote on {} {}", if *up { "up" } else { "down" }, target_kind, shorten_hash(target_id)),
            LibraryMarker::Edit { target_kind, target_id, .. } => format!("Library edit {} {}", target_kind, shorten_hash(target_id)),
            LibraryMarker::Delete { target_kind, target_id, .. } => format!("Library delete {} {}", target_kind, shorten_hash(target_id)),
        }).unwrap_or_default();
        let library_owned = library_markers.iter().any(|(_, marker, _)| match marker {
            LibraryMarker::Post { author, .. } | LibraryMarker::Comment { author, .. } | LibraryMarker::Vote { author, .. } | LibraryMarker::Edit { author, .. } | LibraryMarker::Delete { author, .. } => owned_addresses.contains(author),
        });
        let jin_transfers = jin_transfers_in_tx(tx, settings);
        let jin_conversions = jin_conversions_in_tx(tx, settings);
        let mut jin_net: i128 = 0;
        let mut jin_fee_units: u128 = 0;
        let mut jin_counterparty = String::new();
        let mut conversion_matrix = String::new();
        let mut conversion_net: i128 = 0;
        let mut conversion_fee_units: u128 = 0;
        for (_, jt, _) in &jin_transfers {
            if owned_addresses.contains(&jt.from) { jin_net -= jt.amount_units as i128; if jt.fee_asset == "JIN" { jin_net -= jt.fee_units as i128; jin_fee_units = jin_fee_units.saturating_add(jt.fee_units); } jin_counterparty = jt.to.clone(); }
            if owned_addresses.contains(&jt.to) { jin_net += jt.amount_units as i128; jin_counterparty = jt.from.clone(); }
        }
        for (_, jc, _) in &jin_conversions {
            if owned_addresses.contains(&jc.from) {
                conversion_net -= jc.amount_units as i128;
                if jc.fee_asset == "JIN" { conversion_net -= jc.fee_units as i128; conversion_fee_units = conversion_fee_units.saturating_add(jc.fee_units); }
                conversion_matrix = jc.matrix_address.clone();
            }
        }

        let incoming_atoms = tx.outputs.iter()
            .filter(|out| wallet_scripts.contains(&out.script_pubkey.0))
            .map(|out| out.value.atoms())
            .sum::<u64>();

        let mut spent_atoms = 0u64;
        let mut input_owned = false;
        for input in &tx.inputs {
            if let Some((prev_out, _, _)) = known_outputs.get(&input.previous_output) {
                if wallet_scripts.contains(&prev_out.script_pubkey.0) {
                    input_owned = true;
                    spent_atoms = spent_atoms.saturating_add(prev_out.value.atoms());
                }
            }
        }

        let touches = incoming_atoms > 0 || input_owned || qns_targets_owned || library_owned || jin_net != 0 || conversion_net != 0;
        if touches {
            let total_out = tx.outputs.iter().map(|out| out.value.atoms()).sum::<u64>();
            let fee_atoms = if !is_coinbase && input_owned { spent_atoms.saturating_sub(total_out) } else { 0 };
            let net = incoming_atoms as i128 - spent_atoms as i128;
            let activity_type = if is_coinbase { "Mining" } else if conversion_net != 0 { "Conversion" } else if !regs.is_empty() { "QNS Registration" } else if !library_markers.is_empty() { "Library" } else { "Transfer" };
            let confirmations = height.map(|h| tip_height.saturating_sub(h).saturating_add(1)).unwrap_or(0);
            let status = if let Some(s) = status_override { s.to_string() }
                else if is_coinbase {
                    let h = height.unwrap_or(0);
                    if h.saturating_add(settings.consensus.coinbase_maturity) > tip_height { "Immature".to_string() } else { "Matured".to_string() }
                } else { "Confirmed".to_string() };
            let direction = if conversion_net != 0 { "Outgoing" } else if jin_net > 0 { "Incoming" } else if jin_net < 0 { "Outgoing" } else if net > 0 { "Incoming" } else if net < 0 { "Outgoing" } else { "Neutral" };
            let counterparty = if input_owned {
                tx.outputs.iter()
                    .filter_map(|out| address_from_script_pubkey(&settings.network.address_prefix, &out.script_pubkey).map(|a| a.to_string()))
                    .find(|addr| !owned_addresses.contains(addr))
                    .unwrap_or_else(|| if qns_name.is_empty() { "self/change".to_string() } else { qns_name.clone() })
            } else {
                tx.outputs.iter()
                    .filter(|out| wallet_scripts.contains(&out.script_pubkey.0))
                    .filter_map(|out| address_from_script_pubkey(&settings.network.address_prefix, &out.script_pubkey).map(|a| a.to_string()))
                    .next()
                    .unwrap_or_else(|| if qns_name.is_empty() { "address activity".to_string() } else { qns_name.clone() })
            };
            let details = match activity_type {
                "Mining" => format!("Coinbase reward. Matures after {} blocks.", settings.consensus.coinbase_maturity),
                "QNS Registration" => if qns_name.is_empty() { "QNS registration payment/marker.".to_string() } else { format!("QNS registration for {}.", qns_name) },
                "Library" => if library_label.is_empty() { "Library action.".to_string() } else { library_label.clone() },
                _ => format!("{} transfer. Fee: {}.", direction, format_activity_fee(fee_atoms)),
            };
            let mining_pending_decision = is_coinbase && confirmations < 2;
            let display_status = if mining_pending_decision { "Pending Decision".to_string() } else { status };
            let display_amount = if mining_pending_decision {
                "Pending decision".to_string()
            } else if is_coinbase && mined_jin_reward_units > 0 {
                format!("{} + {} JIN", format_activity_amount(net), format_jin_amount(mined_jin_reward_units))
            } else if conversion_net != 0 {
                format!("{}{} JIN", if conversion_net < 0 { "-" } else { "" }, format_jin_amount(conversion_net.unsigned_abs() as u128))
            } else if jin_net != 0 {
                format!("{}{} JIN", if jin_net < 0 { "-" } else { "" }, format_jin_amount(jin_net.unsigned_abs() as u128))
            } else {
                format_activity_amount(net)
            };
            let display_details = if mining_pending_decision {
                "Mining reward is waiting for active-chain decision. The amount is hidden until 2+ confirmations so stale/orphan candidates do not look like credited rewards.".to_string()
            } else if is_coinbase && mined_jin_reward_units > 0 {
                format!("Coinbase reward plus {} JIN fee reward. QUB coinbase matures after {} blocks; JIN fee reward is credited by the JIN ledger.", format_jin_amount(mined_jin_reward_units), settings.consensus.coinbase_maturity)
            } else if conversion_net != 0 {
                format!("JIN Coin -> JIN Token conversion request. Matrix recipient: {}. Fee: {}.", conversion_matrix, if conversion_fee_units > 0 { format!("{} JIN", format_jin_amount(conversion_fee_units)) } else { format_activity_fee(fee_atoms) })
            } else if jin_net != 0 {
                format!("JIN transfer. Fee: {}.", if jin_fee_units > 0 { format!("{} JIN", format_jin_amount(jin_fee_units)) } else { format_activity_fee(fee_atoms) })
            } else {
                details
            };
            rows.push(AddressActivityEntry {
                txid: txid.to_string(),
                activity_type: activity_type.to_string(),
                status: display_status,
                direction: direction.to_string(),
                amount: display_amount,
                fee: if conversion_fee_units > 0 { format!("{} JIN", format_jin_amount(conversion_fee_units)) } else if jin_fee_units > 0 { format!("{} JIN", format_jin_amount(jin_fee_units)) } else { format_activity_fee(fee_atoms) },
                height,
                confirmations,
                time: block_time,
                counterparty: if !conversion_matrix.is_empty() { conversion_matrix.clone() } else if !jin_counterparty.is_empty() { jin_counterparty.clone() } else { counterparty },
                details: display_details,
                qns_name,
            });
        }

        if height.is_some() {
            for (vout, out) in tx.outputs.iter().enumerate() {
                known_outputs.insert(OutPoint { txid, vout: vout as u32 }, (out.clone(), height.unwrap_or(0), is_coinbase));
            }
        }
    };

    let activity_start_height = activity_start_height.max(1).min(chain.blocks.len().saturating_sub(1).max(1));
    // HF106: quick snapshots still show recent activity, but they do not parse
    // every historical marker on every UI tick. Pre-seed only owned historical
    // outputs so recent outgoing spends can still be recognized.
    if activity_start_height > 1 {
        // HF106: bounded pre-seed only. This preserves common recent outgoing/
        // mempool fee detection without turning every refresh into a full-chain
        // owned-output index build.
        let preseed_start = activity_start_height.saturating_sub(512).max(1);
        for (height, block) in chain.blocks.iter().enumerate().skip(preseed_start).take(activity_start_height.saturating_sub(preseed_start)) {
            for tx in &block.transactions {
                for (vout, out) in tx.outputs.iter().enumerate() {
                    if wallet_scripts.contains(&out.script_pubkey.0) {
                        known_outputs.insert(OutPoint { txid: tx.txid(), vout: vout as u32 }, (out.clone(), height as u32, tx.is_coinbase()));
                    }
                }
            }
        }
    }

    for (height, block) in chain.blocks.iter().enumerate().skip(activity_start_height) {
        if height == 0 { continue; }
        for tx in &block.transactions {
            handle_tx(tx, Some(height as u32), block.header.time, None, block_jin_fee_units(settings, block), &mut known_outputs, &mut rows);
        }
    }

    let now = unix_time_u32();
    for tx in chain.mempool.iter() {
        handle_tx(tx, None, now, Some("Mempool"), 0, &mut known_outputs, &mut rows);
    }

    rows.sort_by(|a, b| {
        let ah = a.height.unwrap_or(u32::MAX);
        let bh = b.height.unwrap_or(u32::MAX);
        bh.cmp(&ah).then_with(|| b.time.cmp(&a.time)).then_with(|| b.txid.cmp(&a.txid))
    });
    rows.dedup_by(|a, b| a.txid == b.txid && a.activity_type == b.activity_type);
    rows
}

fn average_block_spacing_secs(chain: &ChainState, window: usize) -> Option<u32> {
    if chain.blocks.len() <= 2 { return None; }
    let last_index = chain.blocks.len().saturating_sub(1);
    let first_index = last_index.saturating_sub(window.max(2));
    if first_index >= last_index { return None; }
    let first_time = chain.blocks.get(first_index)?.header.time;
    let last_time = chain.blocks.get(last_index)?.header.time;
    let blocks = (last_index - first_index) as u64;
    if blocks == 0 { return None; }
    let secs = last_time.saturating_sub(first_time) as u64;
    Some((secs / blocks).max(1).min(u32::MAX as u64) as u32)
}

fn daa_observation_text(target_spacing_secs: u32, avg10: u32, avg20: u32) -> String {
    if target_spacing_secs == 0 || avg10 == 0 {
        return "Collecting enough recent blocks for DAA telemetry".to_string();
    }
    let target = target_spacing_secs.max(1);
    if avg20 > target.saturating_mul(8) {
        format!("Very slow: recent 20-block average is {}s vs {}s target. Watch QUB Core sync/miner reach first; DAA may need a future consensus review if this persists.", avg20, target)
    } else if avg20 > target.saturating_mul(4) {
        format!("Slow: recent 20-block average is {}s vs {}s target. Likely low network hashrate / recovery phase; keep monitoring before changing DAA.", avg20, target)
    } else if avg10 < (target / 3).max(1) {
        format!("Fast: recent 10-block average is {}s vs {}s target. DAA appears to be reacting downward/upward; keep monitoring.", avg10, target)
    } else {
        format!("Stable enough for now: recent avg10 {}s / avg20 {}s vs {}s target. No QUB Core consensus change.", avg10, avg20, target)
    }
}


fn hf88_read_text_atomicish(path: &Path, label: &str) -> Result<String> {
    let mut last_err = String::new();
    for attempt in 0..8u64 {
        match std::fs::read_to_string(path) {
            Ok(raw) if !raw.trim().is_empty() => return Ok(raw),
            Ok(_) => last_err = format!("{label} file was empty"),
            Err(err) => last_err = err.to_string(),
        }
        thread::sleep(Duration::from_millis(12 + attempt.saturating_mul(8)));
    }
    anyhow::bail!("{label} is temporarily unavailable: {last_err}")
}

fn hf88_load_chain_for_gui_snapshot(settings: &Settings) -> Result<ChainState> {
    // HF123/v1.8.0: use the embedded canonical owner when available, otherwise
    // one structurally verified Fast Chain Engine generation. Do not read and
    // parse the monolithic compatibility export on each UI refresh.
    load_or_init_chain_for_ui_fast(settings)
}

fn hf88_load_wallet_for_gui_snapshot(settings: &Settings) -> Result<WalletFile> {
    load_wallet(settings, true)
}

fn read_snapshot(config_path: &str) -> Result<ChainSnapshot> {
    read_snapshot_for_payout(config_path, "")
}

fn read_snapshot_for_payout(config_path: &str, payout_address: &str) -> Result<ChainSnapshot> {
    read_snapshot_for_payout_inner(config_path, payout_address, true, false, true)
}

fn read_snapshot_for_payout_quick(config_path: &str, payout_address: &str) -> Result<ChainSnapshot> {
    // HF106/v1.6.9: quick UI snapshots use the fast local chain loader plus the
    // cached/very-bounded peer view. Startup remains pure local, but normal quick
    // refreshes must still update peers/known tip/activity without full replay.
    read_snapshot_for_payout_inner(config_path, payout_address, false, true, true)
}

fn read_snapshot_for_payout_startup(config_path: &str, payout_address: &str) -> Result<ChainSnapshot> {
    // HF106/v1.6.9: first paint must be pure local disk state. No HTTP, no peer
    // registry probes, no full address-activity scan, and no catch-up writer.
    read_snapshot_for_payout_inner(config_path, payout_address, false, true, false)
}

#[derive(Clone)]
struct Hf123GuiDerivedCache {
    network: String,
    data_dir: String,
    height: u32,
    tip_hash: Hash256,
    qns_count: usize,
    qns_by_address: HashMap<String, Vec<String>>,
    pools_registry: HashMap<Hash256, PoolRecord>,
    confirmed_jin_ledger: HashMap<String, u128>,
    qub_jin_state: QubJinInfusionState,
    verified_governance_state: VerifiedGovernanceState,
}

fn hf123_gui_derived_cache(
    settings: &Settings,
    chain: &ChainState,
) -> Arc<Hf123GuiDerivedCache> {
    static CACHE: OnceLock<std::sync::Mutex<Option<Arc<Hf123GuiDerivedCache>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(None));
    let height = chain.height();
    let tip_hash = chain.tip_hash();
    if let Ok(guard) = cache.lock() {
        if let Some(existing) = guard.as_ref() {
            if existing.network == settings.network.name
                && existing.data_dir == settings.node.data_dir
                && existing.height == height
                && existing.tip_hash == tip_hash
            {
                return Arc::clone(existing);
            }
        }
    }

    let qns_registry = qns_registry_from_blocks(settings, &chain.blocks).unwrap_or_default();
    let mut qns_by_address: HashMap<String, Vec<String>> = HashMap::new();
    for record in qns_registry.values() {
        qns_by_address
            .entry(record.address.clone())
            .or_default()
            .push(record.name.clone());
    }
    for names in qns_by_address.values_mut() {
        names.sort();
        names.dedup();
    }

    let pools_registry = pools_registry_from_blocks(settings, &chain.blocks).unwrap_or_default();
    let confirmed_len = chain.blocks.len().saturating_sub(1);
    let confirmed_jin_ledger = jin_ledger_from_blocks(settings, &chain.blocks[..confirmed_len])
        .unwrap_or_default();
    let qub_jin_state = qub_jin_infusion_state(settings, chain).unwrap_or_else(|_| {
        QubJinInfusionState {
            active: false,
            activation_height: qub_jin_infusion_activation_height(settings),
            melted_qub_atoms: 0,
            true_max_qub_atoms: MAX_MONEY_ATOMS,
            lifetime_infused_jin_units: 0,
            active_infused_jin_units: 0,
            units_per_qub_atom: 0,
            bootstrap_units: qub_jin_bootstrap_units(settings),
        }
    });
    let verified_governance_state =
        verified_governance_state_from_blocks(settings, &chain.blocks).unwrap_or_default();

    let built = Arc::new(Hf123GuiDerivedCache {
        network: settings.network.name.clone(),
        data_dir: settings.node.data_dir.clone(),
        height,
        tip_hash,
        qns_count: qns_registry.len(),
        qns_by_address,
        pools_registry,
        confirmed_jin_ledger,
        qub_jin_state,
        verified_governance_state,
    });
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(Arc::clone(&built));
    }
    built
}

fn jin_balance_units_for_address_confirmed(settings: &Settings, chain: &ChainState, address: &str, min_confirmations: u32) -> Result<u128> {
    Address::parse_with_prefix(address, &settings.network.address_prefix)?;
    let keep = min_confirmations.saturating_sub(1) as usize;
    let confirmed_len = chain.blocks.len().saturating_sub(keep);
    let ledger = jin_ledger_from_blocks(settings, &chain.blocks[..confirmed_len])?;
    Ok(ledger.get(address).copied().unwrap_or(0))
}

fn hf129_recent_snapshot_blocks(
    settings: &Settings,
    chain: &ChainState,
    wallet_scripts: &std::collections::HashSet<Vec<u8>>,
    qns_by_address: &HashMap<String, Vec<String>>,
    pools_registry: &HashMap<Hash256, PoolRecord>,
) -> Vec<SnapshotBlock> {
    chain
        .blocks
        .iter()
        .enumerate()
        .skip(1)
        .rev()
        .take(BLOCK_HISTORY_LIMIT)
        .map(|(height, block)| {
            let reward_atoms = block
                .transactions
                .first()
                .map(|tx| tx.outputs.iter().map(|out| out.value.atoms()).sum::<u64>())
                .unwrap_or(0);
            let pool_id_opt = parse_pool_block_marker(block).or_else(|| {
                parse_pool_compatibility_marker(block).map(|(pool_id, _reason)| pool_id)
            });
            let pool_block = pool_id_opt.is_some();
            let pool_id = pool_id_opt.map(|id| id.to_string()).unwrap_or_default();
            let pool_name = pool_id_opt
                .and_then(|id| pools_registry.get(&id).map(|p| p.name.clone()))
                .unwrap_or_default();
            let local = if pool_block {
                false
            } else {
                block
                    .transactions
                    .first()
                    .map(|tx| {
                        tx.outputs
                            .iter()
                            .any(|out| wallet_scripts.contains(&out.script_pubkey.0))
                    })
                    .unwrap_or(false)
            };
            let miner_address = block
                .transactions
                .first()
                .and_then(|tx| tx.outputs.first())
                .and_then(|out| {
                    address_from_script_pubkey(
                        &settings.network.address_prefix,
                        &out.script_pubkey,
                    )
                })
                .map(|a| a.to_string())
                .unwrap_or_else(|| "Guest".to_string());
            let miner_qns = qns_by_address
                .get(&miner_address)
                .cloned()
                .unwrap_or_default();
            let jin_reward_units = block_jin_fee_units(settings, block);
            let reward = format!(
                "{} QUB + {} JIN",
                Amount::from_atoms(reward_atoms)
                    .map(|a| a.to_string())
                    .unwrap_or_else(|_| "0".to_string()),
                format_jin_amount(jin_reward_units)
            );
            SnapshotBlock {
                height: height as u32,
                hash: block.block_hash().to_string(),
                txs: block.transactions.len(),
                reward,
                time: block.header.time,
                first_seen_unix: block.header.time,
                canonical: true,
                local,
                miner_address,
                miner_qns,
                pool_block,
                pool_id,
                pool_name,
            }
        })
        .collect()
}

fn read_snapshot_for_payout_inner(config_path: &str, payout_address: &str, include_network_probe: bool, fast_local: bool, include_cached_peer_view: bool) -> Result<ChainSnapshot> {
    let include_network_probe = include_network_probe && !cfg!(feature = "hf189-review");
    let include_cached_peer_view = include_cached_peer_view && !cfg!(feature = "hf189-review");
    let settings = load_gui_settings(config_path)?;
    // HF106/v1.6.9: quick/startup GUI snapshots use a UI-only fast chain loader.
    // Full consensus replay stays in mining/sync/tx paths. This removes repeated
    // 45s/90s snapshot releases caused by validating the entire chain on each paint.
    let (chain, capture_seq) = {
        let _capture_guard = hf129_snapshot_capture_gate()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let chain = if fast_local {
            hf88_load_chain_for_gui_snapshot(&settings)?
        } else {
            load_or_init_chain(&settings)?
        };
        let capture_seq = HF129_SNAPSHOT_CAPTURE_SEQ
            .fetch_add(1, Ordering::SeqCst)
            .saturating_add(1);
        (chain, capture_seq)
    };
    let wallet = if fast_local {
        hf88_load_wallet_for_gui_snapshot(&settings)?
    } else {
        load_wallet(&settings, true)?
    };
    let mut wallet_scripts = wallet.scripts().unwrap_or_default();
    if let Ok(payout) = Address::parse_with_prefix(payout_address.trim(), &settings.network.address_prefix) {
        wallet_scripts.insert(payout.script_pubkey().0);
    }
    let derived = hf123_gui_derived_cache(&settings, &chain);
    let qns_by_address = &derived.qns_by_address;
    let spendable = chain.balance_for_scripts(&wallet_scripts, &settings, false);
    let total = chain.balance_for_scripts(&wallet_scripts, &settings, true);
    let pools_registry = &derived.pools_registry;

    let recent_blocks = hf129_recent_snapshot_blocks(
        &settings,
        &chain,
        &wallet_scripts,
        qns_by_address,
        pools_registry,
    );

    let recent_avg_10_secs = average_block_spacing_secs(&chain, 10).unwrap_or(0);
    let recent_avg_20_secs = average_block_spacing_secs(&chain, 20).unwrap_or(0);
    let daa_observation = daa_observation_text(settings.consensus.target_spacing_secs, recent_avg_10_secs, recent_avg_20_secs);

    let display_address_for_jin = if !payout_address.trim().is_empty() { payout_address.trim().to_string() } else { wallet.default_address().unwrap_or_default().to_string() };
    // HF106/v1.6.9: GUI balances show JIN only after 2+ confirmations.
    // Pending mempool JIN purchases/transfers still appear in Address Activity,
    // but the spendable JIN balance no longer jumps optimistically on buy.
    let jin_total = if display_address_for_jin.is_empty() {
        0
    } else {
        derived
            .confirmed_jin_ledger
            .get(&display_address_for_jin)
            .copied()
            .unwrap_or(0)
    };
    let qub_jin_state = derived.qub_jin_state.clone();

    let wallet_addresses = wallet.keys.iter().map(|k| k.address.clone()).collect::<std::collections::HashSet<_>>();
    let mut pools = pools_registry.values().map(|pool| {
        // HF106/v1.6.9: pool/member visibility must not be false-zero in quick
        // snapshots. Share scoring is bounded to the protocol PPLNS window, so it
        // is safe enough for GUI refreshes and fixes the Pools window member count.
        let scores = pool_share_scores_from_blocks(&settings, &chain.blocks, chain.height() + 1, pool.pool_id);
        let active_miners = scores.len();
        let recent_shares = scores.values().copied().sum::<u128>();
        let your_shares = scores.get(&display_address_for_jin).copied().unwrap_or(0);
        let open_slots = pool.capacity_slots as i64 - active_miners as i64;
        PoolUiSummary {
            pool_id: pool.pool_id.to_string(),
            name: pool.name.clone(),
            manager_address: pool.manager_address.clone(),
            commission_bps: pool.commission_bps,
            capacity_slots: pool.capacity_slots,
            active_miners,
            open_slots,
            recent_shares,
            your_shares,
            your_active: your_shares > 0,
            is_manager: wallet_addresses.contains(&pool.manager_address),
            created_height: pool.created_height,
            total_paid_qub: Amount::from_atoms(pool.total_paid_atoms).map(|a| a.to_string()).unwrap_or_else(|_| "0".to_string()),
        }
    }).collect::<Vec<_>>();
    pools.sort_by(|a, b| a.created_height.cmp(&b.created_height).then(a.pool_id.cmp(&b.pool_id)));
    let pools_count = pools_registry.len().max(pools.len());
    let verified_governance_state = derived.verified_governance_state.clone();
    let verified_wallets_count = verified_governance_state.wallets.len();
    let verified_pools_count = verified_governance_state.pools.len();
    let report_cases_count = verified_governance_state.reports.len();
    let active_moderators_count = verified_governance_state.moderators.values().filter(|m| m.status == VerifiedStatus::Active).count();

    let activity = if fast_local { build_address_activity_recent(&settings, &chain, &wallet, &wallet_scripts, payout_address, 512) } else { build_address_activity(&settings, &chain, &wallet, &wallet_scripts, payout_address) };

    let p2p_snapshot = if include_cached_peer_view {
        // HF106/v1.6.9: cached/official-tip peer view is allowed only after the
        // first local paint. Startup snapshots are zero-network local state.
        p2p::peer_status_cached(&settings).unwrap_or_else(|_| p2p::P2PNetworkSnapshot { enabled: settings.p2p.enabled, ..Default::default() })
    } else {
        p2p::P2PNetworkSnapshot { enabled: settings.p2p.enabled, ..Default::default() }
    };
    let mut known_peers = p2p_snapshot.known_peers;
    let mut reachable_peers = p2p_snapshot.reachable_peers;
    let mut direct_reachable_peers = p2p_snapshot.direct_reachable_peers;
    let mut global_live_peers = p2p_snapshot.globally_live_peers;
    let relay_capable = p2p_snapshot.relay_capable;
    let nat_private = p2p_snapshot.nat_private;
    let mut stale_warning = p2p_snapshot.stale_warning.clone();
    let mut known_network_height = chain.height();
    let mut known_network_hash = chain.tip_hash().to_string();

    // HF131: show a recent direct observation only. Registry gossip, remote
    // role/user-agent strings and hostname substrings do not establish trust.
    // This remains display/discovery information, never a mining permission.
    let official_peer_tip = p2p_snapshot.peers.iter()
        .filter_map(hf131_peer_tip_for_display)
        .max_by(|a, b| a.0.cmp(&b.0));

    if let Some((official_h, official_hash)) = official_peer_tip.clone() {
        let official_hash = official_hash.trim().to_string();
        if !official_hash.is_empty()
            && (official_h > known_network_height
                || (official_h == chain.height()
                    && official_hash != chain.tip_hash().to_string()))
        {
            // HF126: preserve a same-height competing network hash instead of
            // silently replacing it with the local tip. The GUI must show local
            // and network candidates separately while fork choice converges.
            known_network_hash = official_hash.clone();
        }
        known_network_height = known_network_height.max(official_h);
        if official_h > chain.height() && stale_warning.trim().is_empty() {
            stale_warning = format!(
                "Local chain #{} is behind a recent direct peer observation #{} ({}...). QUB Core is checking the chain in the background.",
                chain.height(),
                official_h,
                shorten_hash(&known_network_hash)
            );
        } else if official_h == chain.height()
            && !official_hash.is_empty()
            && official_hash != chain.tip_hash().to_string()
            && stale_warning.trim().is_empty()
        {
            stale_warning = format!(
                "Equal-height competing tips are visible at #{}: local {} / network {}. QUB Core keeps both views explicit while cumulative work or verified re-anchor resolves the branch.",
                chain.height(),
                shorten_hash(&chain.tip_hash().to_string()),
                shorten_hash(&official_hash),
            );
        }
    }

    let direct_tip = if include_network_probe { official_peer_tip } else { None };
    let direct_network_height = direct_tip.as_ref().map(|(h, _)| *h).unwrap_or(0);
    let mut peers = p2p_snapshot.peers.into_iter().map(|peer| PeerUiStatus {
        addr: peer.addr,
        reachable: peer.reachable,
        global_live: peer.global_live,
        height: peer.height,
        tip_hash: peer.tip_hash.unwrap_or_default(),
        user_agent: peer.user_agent.unwrap_or_default(),
        error: peer.error.unwrap_or_default(),
        node_id: peer.node_id.unwrap_or_default(),
        observed_addr: peer.observed_addr.unwrap_or_default(),
        listen_addr: peer.listen_addr.unwrap_or_default(),
        role: peer.role.unwrap_or_default(),
        miner_address: peer.miner_address.clone().unwrap_or_default(),
        last_seen_unix: peer.last_seen_unix,
        seen_age_secs: peer.seen_age_secs,
        qns_names: peer.miner_address.as_ref().and_then(|a| qns_by_address.get(a).cloned()).unwrap_or_default(),
    }).collect::<Vec<_>>();

    if peers.is_empty() && fast_local {
        // HF106: snapshots are network-free, but the Peer/Block Stream should not
        // look dead. Build privacy-preserving pseudo peers from recent canonical
        // block producers that are already in the local snapshot.
        let now = unix_time_u32() as u64;
        let mut seen_miners = std::collections::HashSet::<String>::new();
        for block in recent_blocks.iter().take(48) {
            let miner = block.miner_address.trim();
            if miner.is_empty() || miner == "Guest" { continue; }
            if !seen_miners.insert(miner.to_string()) { continue; }
            let age = now.saturating_sub(block.time as u64);
            peers.push(PeerUiStatus {
                addr: if block.local { "local miner".to_string() } else { format!("miner:{}", shorten_hash(miner)) },
                reachable: false,
                global_live: age <= 7_200,
                height: Some(block.height),
                tip_hash: block.hash.clone(),
                user_agent: "observed-from-local-block-stream".to_string(),
                role: if block.local { "local miner".to_string() } else { "recent block producer".to_string() },
                miner_address: miner.to_string(),
                last_seen_unix: Some(block.time as u64),
                seen_age_secs: Some(age),
                qns_names: block.miner_qns.clone(),
                ..Default::default()
            });
        }
        peers.sort_by(|a, b| b.height.unwrap_or(0).cmp(&a.height.unwrap_or(0)).then_with(|| a.addr.cmp(&b.addr)));
    }
    known_peers = known_peers.max(peers.len());
    global_live_peers = global_live_peers.max(peers.iter().filter(|p| p.reachable || p.global_live).count());
    reachable_peers = reachable_peers.max(peers.iter().filter(|p| p.reachable).count());
    direct_reachable_peers = direct_reachable_peers.max(peers.iter().filter(|p| p.reachable).count());

    let mut snapshot = ChainSnapshot {
        capture_seq,
        head_capture_seq: capture_seq,
        network: settings.network.name.clone(),
        address_prefix: settings.network.address_prefix.clone(),
        height: chain.height(),
        best_hash: chain.tip_hash().to_string(),
        known_network_height,
        known_network_hash,
        direct_network_height,
        recent_avg_10_secs,
        recent_avg_20_secs,
        daa_observation,
        mempool_txs: chain.mempool.len(),
        spendable: Amount::from_atoms(spendable)?.to_string(),
        immature: Amount::from_atoms(total.saturating_sub(spendable))?.to_string(),
        total: Amount::from_atoms(total)?.to_string(),
        jin_total: format_jin_amount(jin_total),
        wallet_keys: wallet.keys.len(),
        default_address: wallet.default_address().unwrap_or_default().to_string(),
        coinbase_maturity: settings.consensus.coinbase_maturity,
        target_spacing_secs: settings.consensus.target_spacing_secs,
        block_reward: Amount::from_atoms(block_subsidy(chain.height() as u64 + 1, &settings))?.to_string(),
        mined_qub_supply: mined_qub_supply_display(chain.height(), &settings)?,
        melted_qub_supply: format!("{} QUB", Amount::from_atoms(qub_jin_state.melted_qub_atoms)?.to_string()),
        true_max_qub_supply: format!("{} QUB", Amount::from_atoms(qub_jin_state.true_max_qub_atoms)?.to_string()),
        active_jin_infused_into_qub: format!("{} JIN", format_jin_amount(qub_jin_state.active_infused_jin_units)),
        lifetime_jin_infused_into_qub: format!("{} JIN", format_jin_amount(qub_jin_state.lifetime_infused_jin_units)),
        jin_per_qub_infusion: format!("{} JIN/QUB", format_jin_amount(qub_jin_state.units_per_qub_atom.saturating_mul(ATOMS_PER_QUB as u128))),
        qub_jin_infusion_activation_height: qub_jin_infusion_activation_height(&settings),
        qub_jin_infusion_active: qub_jin_infusion_active(&settings, chain.height() + 1),
        halving_interval: settings.consensus.subsidy_halving_interval,
        pow_bits: settings.consensus.pow_bits.clone(),
        data_dir: settings.node.data_dir.clone(),
        qns_count: derived.qns_count,
        pools_count,
        verified_wallets_count,
        verified_pools_count,
        report_cases_count,
        active_moderators_count,
        verified_governance_activation_height: settings.verified_governance.activation_height,
        pools_activation_height: settings.pools.activation_height,
        pools_protocol_address: settings.pools.protocol_address.clone(),
        pools,
        qns_activation_height: settings.qns.activation_height,
        qns_protocol_name: settings.qns.protocol_name.clone(),
        qns_protocol_address: settings.qns.protocol_address.clone(),
        owned_qns: qns_by_address.get(&display_address_for_jin).cloned().unwrap_or_default(),
        features: v1_feature_notice(&settings),
        p2p_enabled: settings.p2p.enabled,
        known_peers,
        reachable_peers,
        direct_reachable_peers,
        global_live_peers,
        relay_capable,
        nat_private,
        stale_warning,
        peers,
        recent_blocks,
        activity,
    };

    // Wallet/QNS/pool derivation can be much slower than cloning the live FCE
    // owner. Recapture the canonical head at delivery time so a valid but old
    // derived snapshot cannot keep Recent Blocks minutes behind while mining is
    // already advancing. The final head lane uses the same capture gate/sequence
    // as every other snapshot producer, preserving latest-capture-wins ordering.
    let (fresh_head, final_capture_seq) = {
        let _capture_guard = hf129_snapshot_capture_gate()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        hf130_recapture_head(&chain, capture_seq,
            || hf88_load_chain_for_gui_snapshot(&settings),
            || HF129_SNAPSHOT_CAPTURE_SEQ.fetch_add(1, Ordering::SeqCst).saturating_add(1))
    };
    let old_local_height = snapshot.height;
    let old_local_hash = snapshot.best_hash.clone();
    snapshot.head_capture_seq = final_capture_seq;
    snapshot.height = fresh_head.height();
    snapshot.best_hash = fresh_head.tip_hash().to_string();
    snapshot.mempool_txs = fresh_head.mempool.len();
    snapshot.recent_blocks = hf129_recent_snapshot_blocks(
        &settings,
        &fresh_head,
        &wallet_scripts,
        qns_by_address,
        pools_registry,
    );
    snapshot.recent_avg_10_secs = average_block_spacing_secs(&fresh_head, 10).unwrap_or(0);
    snapshot.recent_avg_20_secs = average_block_spacing_secs(&fresh_head, 20).unwrap_or(0);
    snapshot.daa_observation = daa_observation_text(
        settings.consensus.target_spacing_secs,
        snapshot.recent_avg_10_secs,
        snapshot.recent_avg_20_secs,
    );
    let fresh_spendable = fresh_head.balance_for_scripts(&wallet_scripts, &settings, false);
    let fresh_total = fresh_head.balance_for_scripts(&wallet_scripts, &settings, true);
    snapshot.spendable = Amount::from_atoms(fresh_spendable)?.to_string();
    snapshot.immature =
        Amount::from_atoms(fresh_total.saturating_sub(fresh_spendable))?.to_string();
    snapshot.total = Amount::from_atoms(fresh_total)?.to_string();
    snapshot.block_reward =
        Amount::from_atoms(block_subsidy(fresh_head.height() as u64 + 1, &settings))?.to_string();
    snapshot.qub_jin_infusion_active =
        qub_jin_infusion_active(&settings, fresh_head.height().saturating_add(1));
    if snapshot.known_network_height < fresh_head.height()
        || snapshot.known_network_hash.trim().is_empty()
        || (snapshot.known_network_height == old_local_height
            && snapshot.known_network_hash == old_local_hash)
    {
        snapshot.known_network_height = fresh_head.height();
        snapshot.known_network_hash = fresh_head.tip_hash().to_string();
    }

    Ok(snapshot)
}



fn mined_qub_supply_atoms(height: u32, settings: &Settings) -> u64 {
    let mut total = 0u64;
    for h in 1..=height as u64 {
        total = total.saturating_add(block_subsidy(h, settings));
    }
    total
}

fn mined_qub_supply_display(height: u32, settings: &Settings) -> Result<String> {
    Ok(format!("{} QUB", Amount::from_atoms(mined_qub_supply_atoms(height, settings))?.to_string()))
}


fn format_integer_with_commas(raw: u128) -> String {
    let s = raw.to_string();
    let mut out = String::new();
    for (idx, ch) in s.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 { out.push(','); }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn format_enj_raw(raw: u128) -> String {
    const UNIT: u128 = 1_000_000_000_000_000_000u128;
    const SIX_DEC_SCALE: u128 = 1_000_000_000_000u128;

    // Round to 6 decimals for human display.
    let rounded_six = raw.saturating_add(SIX_DEC_SCALE / 2) / SIX_DEC_SCALE;
    let whole = rounded_six / 1_000_000u128;
    let frac6 = rounded_six % 1_000_000u128;

    if frac6 == 0 {
        format!("{} ENJ", format_integer_with_commas(whole))
    } else {
        format!("{}.{:06} ENJ", format_integer_with_commas(whole), frac6)
    }
}

fn parse_decimal_to_raw_units(input: &str, decimals: usize) -> Option<u128> {
    let token = input
        .trim()
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches("/JIN")
        .trim_end_matches("ENJ")
        .replace(',', "");
    if token.is_empty() || token == "-" || token.starts_with('-') { return None; }
    let mut parts = token.split('.');
    let whole = parts.next().unwrap_or("0");
    let frac = parts.next().unwrap_or("");
    if parts.next().is_some() { return None; }
    if !whole.chars().all(|c| c.is_ascii_digit()) || !frac.chars().all(|c| c.is_ascii_digit()) { return None; }
    if frac.len() > decimals { return None; }
    let scale = 10u128.checked_pow(decimals as u32)?;
    let mut out = whole.parse::<u128>().ok()?.checked_mul(scale)?;
    if !frac.is_empty() {
        let mut frac_padded = frac.to_string();
        while frac_padded.len() < decimals { frac_padded.push('0'); }
        out = out.checked_add(frac_padded.parse::<u128>().ok()?)?;
    }
    Some(out)
}

fn confirmed_jin_total_infusion_display(jin_balance: &str, per_jin_infusion: &str) -> String {
    const ENJ_DECIMALS: usize = 18;
    let Some(jin_units) = parse_decimal_to_raw_units(jin_balance, JIN_DECIMALS as usize) else {
        return "0 ENJ".to_string();
    };
    let Some(per_jin_enj_raw) = parse_decimal_to_raw_units(per_jin_infusion, ENJ_DECIMALS) else {
        return "0 ENJ".to_string();
    };
    if jin_units == 0 || per_jin_enj_raw == 0 { return "0 ENJ".to_string(); }
    let whole_jin = jin_units / JIN_UNITS_PER_COIN;
    let frac_jin = jin_units % JIN_UNITS_PER_COIN;
    let total_raw = per_jin_enj_raw
        .saturating_mul(whole_jin)
        .saturating_add(per_jin_enj_raw.saturating_mul(frac_jin) / JIN_UNITS_PER_COIN);
    format_enj_raw(total_raw)
}

fn parse_hex_bytes(hex: &str) -> Vec<u8> {
    let clean = hex.trim().trim_start_matches("0x");
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 1 < clean.len() {
        if let Ok(b) = u8::from_str_radix(&clean[i..i + 2], 16) { out.push(b); }
        i += 2;
    }
    out
}

fn read_u128_le_at(bytes: &[u8], offset: usize) -> Option<u128> {
    if offset + 16 > bytes.len() { return None; }
    let mut arr = [0u8; 16];
    arr.copy_from_slice(&bytes[offset..offset + 16]);
    Some(u128::from_le_bytes(arr))
}

fn read_scale_compact_u128_at(bytes: &[u8], offset: usize) -> Option<u128> {
    if offset >= bytes.len() { return None; }

    let first = bytes[offset];
    match first & 0b11 {
        0 => Some((first >> 2) as u128),
        1 => {
            if offset + 2 > bytes.len() { return None; }
            let v = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
            Some((v >> 2) as u128)
        }
        2 => {
            if offset + 4 > bytes.len() { return None; }
            let v = u32::from_le_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ]);
            Some((v >> 2) as u128)
        }
        _ => {
            let byte_len = ((first >> 2) as usize).saturating_add(4);
            if byte_len == 0 || byte_len > 16 || offset + 1 + byte_len > bytes.len() {
                return None;
            }

            let mut arr = [0u8; 16];
            arr[..byte_len].copy_from_slice(&bytes[offset + 1..offset + 1 + byte_len]);
            Some(u128::from_le_bytes(arr))
        }
    }
}

fn best_effort_jin_tokenomics_from_storage_hex(storage_hex: &str) -> EnjinMatrixMetrics {
    let bytes = parse_hex_bytes(storage_hex);

    // Enjin verifier side reads:
    // tok.supply -> true max JIN Token supply after melts
    // tok.infusion/backing-like field -> per-token ENJ infusion raw
    //
    // In the GUI we avoid backend usage, so this is direct Matrixchain RPC + raw storage decode.
    // We scan both little-endian u128 and SCALE compact values.
    let mut values = Vec::<u128>::new();

    for off in 0..bytes.len() {
        if let Some(v) = read_scale_compact_u128_at(&bytes, off) {
            values.push(v);
        }

        if off + 16 <= bytes.len() {
            if let Some(v) = read_u128_le_at(&bytes, off) {
                values.push(v);
            }
        }
    }

    // The old decoder accidentally picked the INITIAL_MAX_SUPPLY value when it existed in storage.
    // Correct behavior: prefer the largest plausible current supply BELOW initial max.
    let true_supply_below_initial = values
        .iter()
        .copied()
        .filter(|v| *v >= 1_000_000u128 && *v < ENJIN_MATRIX_JIN_INITIAL_MAX_SUPPLY)
        .max();

    let true_supply = true_supply_below_initial
        .or_else(|| {
            values
                .iter()
                .copied()
                .filter(|v| *v >= 1_000_000u128 && *v <= ENJIN_MATRIX_JIN_INITIAL_MAX_SUPPLY)
                .max()
        })
        .unwrap_or(ENJIN_MATRIX_JIN_INITIAL_MAX_SUPPLY);

    let melted = ENJIN_MATRIX_JIN_INITIAL_MAX_SUPPLY.saturating_sub(true_supply);

    // Per-JIN infusion raw ENJ units.
    // 1 ENJ = 10^18 raw.
    // Current JIN is around 0.006393 ENJ/JIN, so this range rejects tiny counters
    // and rejects huge total-backing values.
    let per_jin_infusion_raw = values
        .iter()
        .copied()
        .filter(|v| {
            *v >= 1_000_000_000_000_000u128
                && *v <= 1_000_000_000_000_000_000u128
        })
        .min()
        .unwrap_or(0);

    let total_infused_raw = true_supply.saturating_mul(per_jin_infusion_raw);

    let per_jin_infusion = if per_jin_infusion_raw == 0 {
        "0 ENJ/JIN".to_string()
    } else {
        format!("{}/JIN", format_enj_raw(per_jin_infusion_raw))
    };

    EnjinMatrixMetrics {
        melted_jin_supply: format!("{} JIN", format_integer_with_commas(melted)),
        true_max_jin_supply: format!("{} JIN", format_integer_with_commas(true_supply)),
        total_infused_enj: format_enj_raw(total_infused_raw),
        per_jin_infusion,
        last_status: "Matrixchain RPC fetched directly; decoded JIN Token supply and per-token ENJ infusion".to_string(),
        updated_at: Some(Instant::now()),
    }
}

#[cfg(target_os = "windows")]
fn fetch_enjin_matrix_metrics_direct() -> Result<EnjinMatrixMetrics> {
    let mut last_err = String::new();
    for rpc in ENJIN_MATRIX_RPC_URLS {
        let body = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"state_getStorage","params":["{}"]}}"#,
            ENJIN_MATRIX_JIN_TOKEN_STORAGE_KEY
        );
        let cmd = format!(
            "$body = '{}'; $r = Invoke-RestMethod -Uri '{}' -Method Post -ContentType 'application/json' -Body $body -TimeoutSec 8; $r | ConvertTo-Json -Compress -Depth 20",
            body.replace("'", "''"),
            rpc.replace("'", "''")
        );
        match powershell_json(&cmd) {
            Ok(v) => {
                if let Some(err) = v.get("error") {
                    last_err = format!("{} returned error: {}", rpc, err);
                    continue;
                }
                if let Some(hex) = v.get("result").and_then(|x| x.as_str()) {
                    if hex.trim().is_empty() || hex == "0x" {
                        last_err = format!("{} returned empty JIN token storage", rpc);
                        continue;
                    }
                    return Ok(best_effort_jin_tokenomics_from_storage_hex(hex));
                }
                last_err = format!("{} returned no result", rpc);
            }
            Err(err) => last_err = format!("{} failed: {err:#}", rpc),
        }
    }
    anyhow::bail!(last_err)
}

#[cfg(not(target_os = "windows"))]
fn fetch_enjin_matrix_metrics_direct() -> Result<EnjinMatrixMetrics> {
    anyhow::bail!("Matrixchain direct RPC metrics are only fetched by the Windows GUI build")
}


fn default_fee_for_config(config_path: &str) -> Option<String> {
    let settings = load_gui_settings(config_path).ok()?;
    Amount::from_atoms(settings.mempool.min_relay_fee_atoms).ok().map(|a| a.to_string())
}

fn normalize_gui_recipient_input(input: &str) -> String {
    let cleaned = input
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .chars()
        .filter(|c| !matches!(*c, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}'))
        .collect::<String>();
    if cleaned.to_ascii_lowercase().starts_with("qub1") || cleaned.to_ascii_lowercase().starts_with("tqub1") {
        cleaned.to_ascii_lowercase()
    } else {
        cleaned
    }
}

fn resolve_recipient_for_gui(config_path: &str, recipient: &str) -> std::result::Result<String, String> {
    let settings = load_gui_settings(config_path).map_err(|err| format!("could not load config: {err:#}"))?;
    let chain = load_or_init_chain(&settings).map_err(|err| format!("could not load chain: {err:#}"))?;
    let cleaned = normalize_gui_recipient_input(recipient);
    let trimmed = cleaned.trim();
    if trimmed.to_ascii_lowercase().ends_with(".qub") {
        let rec = qns_resolve(&settings, &chain, trimmed)
            .map_err(|err| format!("{err:#}"))?
            .ok_or_else(|| format!("QNS name not found: {trimmed}"))?;
        return Ok(rec.address);
    }
    Address::parse_with_prefix(trimmed, &settings.network.address_prefix)
        .map(|a| a.to_string())
        .map_err(|err| format!("{err:#}"))
}

fn validate_recipient_address(config_path: &str, recipient: &str) -> std::result::Result<(), String> {
    resolve_recipient_for_gui(config_path, recipient).map(|_| ())
}

fn validate_send_form(config_path: &str, recipient: &str, amount: &str, fee: &str, asset: &str, fee_asset: &str) -> std::result::Result<(), String> {
    validate_recipient_address(config_path, recipient)?;
    if asset.eq_ignore_ascii_case("JIN") {
        let amount = parse_jin_amount(amount.trim()).map_err(|err| format!("invalid JIN amount: {err:#}"))?;
        if amount == 0 { return Err("amount must be greater than 0".to_string()); }
        if fee_asset.eq_ignore_ascii_case("JIN") {
            let fee = parse_jin_amount(fee.trim()).map_err(|err| format!("invalid JIN fee: {err:#}"))?;
            if fee == 0 { return Err("fee must be greater than 0".to_string()); }
        } else {
            let fee = Amount::from_str(fee.trim()).map_err(|err| format!("invalid QUB fee: {err:#}"))?;
            if fee.atoms() == 0 { return Err("fee must be greater than 0".to_string()); }
        }
    } else {
        let amount = Amount::from_str(amount.trim()).map_err(|err| format!("invalid amount: {err:#}"))?;
        let fee = Amount::from_str(fee.trim()).map_err(|err| format!("invalid fee: {err:#}"))?;
        if amount.atoms() == 0 { return Err("amount must be greater than 0".to_string()); }
        if fee.atoms() == 0 { return Err("fee must be greater than 0".to_string()); }
    }
    Ok(())
}


fn jin_sale_listings_for_gui(config_path: &str) -> Result<JinSaleUiSnapshot> {
    let settings = load_gui_settings(config_path)?;
    let chain = load_or_init_chain(&settings)?;
    let listings = jin_sale_listings(&settings, &chain)?;
    let offered_units = listings.iter().map(|l| l.total_units).sum::<u128>();
    let reserved_units = jin_swap_sale_total_units(&settings)?.saturating_sub(offered_units);
    let reserved_batches = jin_swap_sale_batch_count(&settings)?.saturating_sub(listings.len() as u32);
    Ok(JinSaleUiSnapshot {
        chain_height: chain.height(),
        active: jin_swap_active(&settings, chain.height().saturating_add(1)),
        activation_height: jin_swap_activation_height(&settings),
        offered_units,
        reserved_units,
        reserved_batches,
        listings: listings.into_iter().map(|l| JinSaleUiListing {
            listing_id: l.listing_id,
            price_qub_per_jin: Amount::from_atoms(l.price_atoms_per_jin).map(|a| a.to_string()).unwrap_or_else(|_| l.price_atoms_per_jin.to_string()),
            total_jin: format_jin_amount(l.total_units),
            sold_jin: format_jin_amount(l.sold_units),
            remaining_jin: format_jin_amount(l.remaining_units),
            remaining_units: l.remaining_units,
        }).collect(),
    })
}

fn jin_swap_sale_price_atoms_for_ui(config_path: &str, listing_id: u32, amount_units: u128) -> Result<u64> {
    let settings = load_gui_settings(config_path)?;
    jin_swap_sale_price_atoms(&settings, listing_id, amount_units)
}

fn jin_swap_fee_split_for_ui(config_path: &str, price_atoms: u64) -> Result<(u64, u64)> {
    let settings = load_gui_settings(config_path)?;
    jin_swap_fee_split_atoms(&settings, price_atoms)
}


fn qub_jin_minimum_step_for_gui(config_path: &str) -> Result<String> {
    let settings = load_gui_settings(config_path)?;
    let chain = load_or_init_chain(&settings)?;
    let step = qub_jin_infusion_minimum_step_units(&settings, &chain)?;
    Ok(format_jin_amount(step))
}

fn qub_jin_action_preview_for_gui(config_path: &str, mode: QubJinMode, amount: &str, fee: &str, min_jin: &str) -> Result<Vec<String>> {
    let settings = load_gui_settings(config_path)?;
    let chain = load_or_init_chain(&settings)?;
    let spend_height = chain.height() + 1;
    if !qub_jin_infusion_active(&settings, spend_height) {
        anyhow::bail!("QUB/JIN infusion activates at block #{}; local next block would be #{}", qub_jin_infusion_activation_height(&settings), spend_height);
    }
    let state = qub_jin_infusion_state(&settings, &chain)?;
    let fee_amount = Amount::from_str(fee.trim())?;
    let mut lines = vec![
        format!("Activation: #{} | local next spend height: #{}", qub_jin_infusion_activation_height(&settings), spend_height),
        format!("Active JIN inside QUB: {} JIN", format_jin_amount(state.active_infused_jin_units)),
        format!("Lifetime infused JIN: {} JIN", format_jin_amount(state.lifetime_infused_jin_units)),
        format!("True max QUB supply: {} QUB", Amount::from_atoms(state.true_max_qub_atoms)?.to_string()),
        format!("Current per-QUB backing: {} JIN/QUB", format_jin_amount(state.units_per_qub_atom.checked_mul(ATOMS_PER_QUB as u128).context("per-QUB display overflow")?)),
        format!("Extra QUB miner fee: {} QUB", fee_amount.to_string()),
    ];
    match mode {
        QubJinMode::Infuse => {
            let units = parse_jin_amount(amount.trim())?;
            if units == 0 { anyhow::bail!("JIN infusion amount must be non-zero"); }
            if state.true_max_qub_atoms == 0 { anyhow::bail!("cannot infuse JIN after all QUB has been melted"); }
            let step = state.true_max_qub_atoms as u128;
            lines.push(format!("Minimum/current exact infusion step: {} JIN", format_jin_amount(step)));
            if units % step != 0 {
                anyhow::bail!("amount must be a multiple of {} JIN so every current QUB atom receives an exact increment", format_jin_amount(step));
            }
            let delta_per_atom = units / step;
            let delta_per_qub = delta_per_atom.checked_mul(ATOMS_PER_QUB as u128).context("per-QUB delta overflow")?;
            lines.push(format!("Infuse amount: {} JIN", format_jin_amount(units)));
            lines.push(format!("Per-QUB increase after confirmation: +{} JIN/QUB", format_jin_amount(delta_per_qub)));
            lines.push(format!("Projected per-QUB backing: {} JIN/QUB", format_jin_amount(state.units_per_qub_atom.checked_mul(ATOMS_PER_QUB as u128).context("per-QUB projection overflow")?.checked_add(delta_per_qub).context("per-QUB projection overflow")?)));
            lines.push("Native JIN Coin is debited from the signing QUB address and credited into the QUB/JIN infusion vault.".to_string());
        }
        QubJinMode::Melt => {
            let qub_amount = Amount::from_str(amount.trim())?;
            let qub_atoms = qub_amount.atoms();
            if qub_atoms == 0 { anyhow::bail!("QUB melt amount must be non-zero"); }
            let payout = qub_jin_melt_payout_units_for_atoms(&settings, &chain, qub_atoms)?;
            let parsed_min = if min_jin.trim().is_empty() { 0 } else { parse_jin_amount(min_jin.trim())? };
            let guard = if parsed_min == 0 { payout } else { parsed_min };
            if payout < guard { anyhow::bail!("current payout {} JIN is below the minimum guard {} JIN", format_jin_amount(payout), format_jin_amount(guard)); }
            let projected_true = state.true_max_qub_atoms.saturating_sub(qub_atoms);
            let projected_active = state.active_infused_jin_units.saturating_sub(payout);
            lines.push(format!("Melt amount: {} QUB", qub_amount.to_string()));
            lines.push(format!("Expected native JIN payout: {} JIN", format_jin_amount(payout)));
            lines.push(format!("Minimum JIN guard used by transaction: {} JIN", format_jin_amount(guard)));
            lines.push(format!("Projected true max QUB supply: {} QUB", Amount::from_atoms(projected_true)?.to_string()));
            lines.push(format!("Projected active JIN inside QUB: {} JIN", format_jin_amount(projected_active)));
            lines.push("The melted QUB is removed from true max QUB supply; native JIN Coin is credited to the same QUB address after confirmation.".to_string());
        }
    }
    Ok(lines)
}

fn hf127_pre_tx_canonical_gate(settings: &Settings, timeout_ms: u64) -> Result<()> {
    p2p::hf127_transaction_parent_guard(settings, timeout_ms)?;
    Ok(())
}

fn hf79_pre_tx_fast_sync(settings: &Settings) -> Result<()> {
    hf127_pre_tx_canonical_gate(settings, 45_000)?;
    hf117_pre_tx_outbox_recovery(settings);
    Ok(())
}

fn hf114_pre_jin_buy_sync(settings: &Settings) -> Result<()> {
    hf127_pre_tx_canonical_gate(settings, 30_000)
}

fn hf119_pre_qub_jin_action_sync(settings: &Settings) -> Result<()> {
    hf127_pre_tx_canonical_gate(settings, 18_000)?;
    hf117_pre_tx_outbox_recovery(settings);
    Ok(())
}

fn hf117_relay_exact_wallet_tx(
    settings: &Settings,
    tx: &Transaction,
    _txid: &Hash256,
) -> usize {
    if !settings.p2p.enabled {
        return 0;
    }
    if is_pool_share_transaction(tx) {
        return p2p::broadcast_tx_limited(settings, tx, 8, 450).unwrap_or(0);
    }
    // HF127/v1.8.3: one acknowledgement-based submit pass is enough. Durable
    // retries are handled by the independent wallet-outbox delivery worker.
    p2p::broadcast_tx_confirmed(settings, tx)
        .map(|report| report.acknowledged())
        .unwrap_or(0)
}

fn hf117_remember_pending_tx(settings: &Settings, tx: &Transaction, label: &str) -> Result<()> {
    // The canonical implementation lives in lib.rs and writes
    // wallet-pending-txs.json beside chain.json/wallet.json. Keeping one format
    // lets P2P heartbeat, tx-status queries and future CLI commands recover the
    // same raw txs. Height is used only for operator diagnostics, so an already
    // persisted fast snapshot is enough here.
    let chain = load_or_init_chain_for_ui_fast(settings).or_else(|_| load_or_init_chain(settings))?;
    remember_pending_tx(settings, &chain, tx, label)
}

fn hf117_recover_pending_tx_outbox(
    settings: &Settings,
    chain: &mut ChainState,
    _only_txid: Option<&str>,
) -> Result<(usize, usize, usize)> {
    // HF127 separates local outbox reconciliation from network delivery. The
    // independent acknowledgement-based worker owns all retries, while status
    // reads and pre-send checks remain free of socket side effects.
    let report = reconcile_pending_txs(settings, chain)?;
    Ok((report.reaccepted, 0, report.confirmed))
}

fn hf117_pre_tx_outbox_recovery(settings: &Settings) {
    let Ok(mut chain) = load_or_init_chain(settings) else { return; };
    if let Ok((reaccepted, _relayed, _confirmed)) = hf117_recover_pending_tx_outbox(settings, &mut chain, None) {
        if reaccepted > 0 { let _ = save_chain(settings, &chain); }
    }
}

fn execute_gui_buy_jin(config_path: &str, listing_id: &str, amount_jin: &str, fee: &str) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    hf114_pre_jin_buy_sync(&settings)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let listing_id = listing_id.trim().parse::<u32>()?;
    let units = parse_jin_amount(amount_jin.trim())?;
    let tx = wallet.create_jin_public_sale_buy_transaction(&chain, &settings, listing_id, units, Amount::from_str(fee.trim())?)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-buy-jin")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}

fn execute_gui_send_transaction(config_path: &str, recipient: &str, amount: &str, fee: &str, asset: &str, fee_asset: &str) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    hf79_pre_tx_fast_sync(&settings)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let recipient_clean = normalize_gui_recipient_input(recipient);
    let to = if recipient_clean.trim().to_ascii_lowercase().ends_with(".qub") {
        let rec = qns_resolve(&settings, &chain, recipient_clean.trim())?.with_context(|| format!("QNS name not found: {}", recipient_clean.trim()))?;
        Address::parse_with_prefix(&rec.address, &settings.network.address_prefix)?
    } else {
        Address::parse_with_prefix(recipient_clean.trim(), &settings.network.address_prefix)?
    };
    let tx = if asset.eq_ignore_ascii_case("JIN") {
        let fee_asset = fee_asset.trim().to_ascii_uppercase();
        let (qub_fee, jin_fee_units) = if fee_asset == "QUB" { (Amount::from_str(fee.trim())?, 0u128) } else { (Amount::from_atoms(0)?, parse_jin_amount(fee.trim())?) };
        wallet.create_jin_transfer_transaction(&chain, &settings, &to, parse_jin_amount(amount.trim())?, qub_fee, jin_fee_units, &fee_asset)?
    } else {
        wallet.create_signed_transaction(
            &chain,
            &settings,
            &to,
            Amount::from_str(amount.trim())?,
            Amount::from_str(fee.trim())?,
        )?
    };
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}


fn parse_gui_multi_entries(settings: &Settings, chain: &ChainState, entries: &str, asset: &str) -> Result<Vec<(Address, String)>> {
    let mut out = Vec::new();
    for raw in entries.lines() {
        let raw = raw.trim();
        if raw.is_empty() { continue; }
        let pair = raw.split_once(',').or_else(|| raw.split_once(':')).context("each multi-send line must be address_or_qns,amount")?;
        let to_clean = normalize_gui_recipient_input(pair.0);
        let to = to_clean.trim();
        let amount = pair.1.trim();
        if amount.is_empty() { anyhow::bail!("multi-send line has empty amount"); }
        let addr = if to.to_ascii_lowercase().ends_with(".qub") {
            let rec = qns_resolve(settings, chain, to)?.with_context(|| format!("QNS name not found: {to}"))?;
            Address::parse_with_prefix(&rec.address, &settings.network.address_prefix)?
        } else {
            Address::parse_with_prefix(to, &settings.network.address_prefix)?
        };
        out.push((addr, amount.to_string()));
    }
    if out.is_empty() { anyhow::bail!("multi-send needs at least one entry"); }
    if out.len() > MAX_SEND_ENTRIES_PER_TX { anyhow::bail!("multi-send supports at most {} entries", MAX_SEND_ENTRIES_PER_TX); }
    if !asset.eq_ignore_ascii_case("QUB") && !asset.eq_ignore_ascii_case("JIN") { anyhow::bail!("asset must be QUB or JIN"); }
    Ok(out)
}

fn execute_gui_multi_send_transaction(config_path: &str, entries: &str, fee: &str, asset: &str, fee_asset: &str) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    hf79_pre_tx_fast_sync(&settings)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let asset = asset.trim().to_ascii_uppercase();
    let parsed = parse_gui_multi_entries(&settings, &chain, entries, &asset)?;
    let tx = if asset == "JIN" {
        let payments = parsed.iter().map(|(a, amt)| parse_jin_amount(amt).map(|u| (a.clone(), u))).collect::<Result<Vec<_>>>()?;
        let fee_asset = fee_asset.trim().to_ascii_uppercase();
        let (qub_fee, jin_fee_units) = if fee_asset == "QUB" { (Amount::from_str(fee.trim())?, 0u128) } else { (Amount::from_atoms(0)?, parse_jin_amount(fee.trim())?) };
        wallet.create_jin_multi_transfer_transaction(&chain, &settings, &payments, qub_fee, jin_fee_units, &fee_asset)?
    } else {
        let payments = parsed.iter().map(|(a, amt)| Amount::from_str(amt).map(|q| (a.clone(), q))).collect::<Result<Vec<_>>>()?;
        wallet.create_multi_signed_transaction(&chain, &settings, &payments, Amount::from_str(fee.trim())?)?
    };
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}

fn compute_blast_max_claims_text(total: &str, per_claim: &str) -> Result<String> {
    let total = Amount::from_str(total.trim())?;
    let per_claim = Amount::from_str(per_claim.trim())?;
    if per_claim.atoms() == 0 { anyhow::bail!("per-claim amount must be greater than zero"); }
    let remainder = total.atoms() % per_claim.atoms();
    if remainder != 0 { anyhow::bail!("total QUB must divide evenly by QUB per claim in Blast v1"); }
    let claims = total.atoms() / per_claim.atoms();
    if claims == 0 { anyhow::bail!("total amount must cover at least one claim"); }
    if claims > 256 { anyhow::bail!("Blast v1 supports at most 256 claims"); }
    Ok(claims.to_string())
}

fn blast_codes_file_for_settings(settings: &Settings) -> PathBuf {
    NodePaths::from_settings(settings).data_dir.join("blast-codes.json")
}

fn load_blast_code_records_for_gui(config_path: &str) -> Vec<BlastCodeRecord> {
    let Ok(settings) = load_gui_settings(config_path) else { return Vec::new(); };
    let path = blast_codes_file_for_settings(&settings);
    let Ok(raw) = std::fs::read_to_string(path) else { return Vec::new(); };
    serde_json::from_str::<Vec<BlastCodeRecord>>(&raw).unwrap_or_default()
}

fn save_blast_code_record_for_gui(config_path: &str, txid: &str, private_code: &str, claim_payload: &str) -> Result<()> {
    let settings = load_gui_settings(config_path)?;
    let path = blast_codes_file_for_settings(&settings);
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    let mut records = if let Ok(raw) = std::fs::read_to_string(&path) {
        serde_json::from_str::<Vec<BlastCodeRecord>>(&raw).unwrap_or_default()
    } else {
        Vec::new()
    };
    records.retain(|r| r.txid != txid || r.private_code != private_code);
    let saved_unix = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    records.push(BlastCodeRecord {
        txid: txid.to_string(),
        private_code: private_code.to_string(),
        claim_payload: claim_payload.to_string(),
        saved_unix,
    });
    if records.len() > 256 {
        let keep_from = records.len() - 256;
        records = records.split_off(keep_from);
    }
    std::fs::write(path, serde_json::to_string_pretty(&records)?)?;
    Ok(())
}

fn generate_gui_blast_code() -> String {
    let secret = generate_secret_key();
    format!("b{}", secret_key_to_hex(&secret))
}

fn execute_gui_blast_create(config_path: &str, total: &str, per_claim: &str, max_claims: &str, private_code: &str, fee: &str) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    hf79_pre_tx_fast_sync(&settings)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let code = private_code.trim().to_string();
    let tx = wallet.create_blast_create_transaction_qub(&chain, &settings, Amount::from_str(total.trim())?, Amount::from_str(per_claim.trim())?, max_claims.trim().parse::<u32>()?, &code, Amount::from_str(fee.trim())?)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}

fn execute_gui_blast_claim(config_path: &str, claim_code: &str, claimant: &str) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    hf79_pre_tx_fast_sync(&settings)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let claimant = if claimant.trim().is_empty() { None } else if claimant.trim().to_ascii_lowercase().ends_with(".qub") {
        let rec = qns_resolve(&settings, &chain, claimant.trim())?.with_context(|| format!("QNS name not found: {}", claimant.trim()))?;
        Some(Address::parse_with_prefix(&rec.address, &settings.network.address_prefix)?)
    } else {
        Some(Address::parse_with_prefix(claimant.trim(), &settings.network.address_prefix)?)
    };
    let tx = wallet.create_blast_claim_transaction_qub(&chain, &settings, claim_code.trim(), claimant.as_ref())?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}


fn library_state_for_gui(config_path: &str) -> Result<LibraryState> {
    let settings = load_gui_settings(config_path)?;
    let chain = load_or_init_chain(&settings)?;
    library_state_from_blocks(&settings, &chain.blocks)
}

fn library_post_price_preview_for_gui(config_path: &str, title: &str, category: &str, body: &str) -> std::result::Result<String, String> {
    let settings = load_gui_settings(config_path).map_err(|err| format!("{err:#}"))?;
    let atoms = library_post_price_atoms(&settings, title, category, body).map_err(|err| format!("{err:#}"))?;
    let page_count = ((body.as_bytes().len().max(1) + settings.library.max_page_bytes - 1) / settings.library.max_page_bytes).max(1);
    Amount::from_atoms(atoms)
        .map(|a| format!("Library protocol fee to miner: {a} QUB. Pages: {} / max {}. Activation #{}.", page_count, settings.library.max_pages_per_post, library_activation_height(&settings)))
        .map_err(|err| format!("{err:#}"))
}

fn execute_gui_library_create(config_path: &str, title: &str, category: &str, body: &str, fee: &str) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let tx = wallet.create_library_post_transaction(&chain, &settings, title, category, body, Amount::from_str(fee.trim())?)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}

fn execute_gui_library_comment(config_path: &str, post_id: &str, parent: Option<&str>, body: &str, fee: &str) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let tx = wallet.create_library_comment_transaction(&chain, &settings, post_id, parent, body, Amount::from_str(fee.trim())?)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}

fn execute_gui_library_vote(config_path: &str, kind: &str, id: &str, up: bool, fee: &str) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let tx = wallet.create_library_vote_transaction(&chain, &settings, kind, id, up, Amount::from_str(fee.trim())?)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}

fn execute_gui_library_edit(config_path: &str, kind: &str, id: &str, title: &str, category: &str, body: &str, fee: &str) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let tx = wallet.create_library_edit_transaction(&chain, &settings, kind, id, title, category, body, Amount::from_str(fee.trim())?)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}

fn execute_gui_library_delete(config_path: &str, kind: &str, id: &str, fee: &str) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let tx = wallet.create_library_delete_transaction(&chain, &settings, kind, id, Amount::from_str(fee.trim())?)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}

fn qns_price_for_gui(config_path: &str, name: &str) -> std::result::Result<String, String> {
    let settings = load_gui_settings(config_path).map_err(|err| format!("{err:#}"))?;
    let normalized = normalize_qns_name(name, settings.qns.max_label_chars).map_err(|err| format!("{err:#}"))?;
    let atoms = qns_registration_price_atoms(&settings, &normalized).map_err(|err| format!("{err:#}"))?;
    Amount::from_atoms(atoms).map(|a| format!("{a} QUB")).map_err(|err| format!("{err:#}"))
}

fn execute_gui_qns_register(config_path: &str, name: &str, target: &str, fee: &str) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let target = Address::parse_with_prefix(target.trim(), &settings.network.address_prefix)?;
    let tx = wallet.create_qns_registration_transaction(&chain, &settings, name.trim(), &target, Amount::from_str(fee.trim())?)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}

fn execute_gui_jin_token_conversion(config_path: &str, matrix_address: &str, amount: &str, fee: &str, fee_asset: &str) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    hf79_pre_tx_fast_sync(&settings)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let fee_asset = fee_asset.trim().to_ascii_uppercase();
    let (qub_fee, jin_fee_units) = if fee_asset == "QUB" {
        (Amount::from_str(fee.trim())?, 0u128)
    } else {
        (Amount::from_atoms(0)?, parse_jin_amount(fee.trim())?)
    };
    let tx = wallet.create_jin_token_conversion_transaction(&chain, &settings, matrix_address.trim(), parse_jin_amount(amount.trim())?, qub_fee, jin_fee_units, &fee_asset)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}

fn execute_gui_qub_jin_infuse(config_path: &str, amount_jin: &str, fee: &str) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    hf119_pre_qub_jin_action_sync(&settings)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let units = parse_jin_amount(amount_jin.trim())?;
    let tx = wallet.create_qub_jin_infuse_transaction(&chain, &settings, units, Amount::from_str(fee.trim())?)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-qub-jin-infuse")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}

fn execute_gui_qub_jin_melt(config_path: &str, amount_qub: &str, fee: &str, min_jin: Option<&str>) -> Result<(String, usize, usize)> {
    let settings = load_gui_settings(config_path)?;
    hf119_pre_qub_jin_action_sync(&settings)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let qub_amount = Amount::from_str(amount_qub.trim())?;
    let expected = qub_jin_melt_payout_units_for_atoms(&settings, &chain, qub_amount.atoms())?;
    let parsed_min = match min_jin.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(v) => parse_jin_amount(v)?,
        None => 0,
    };
    let min_units = if parsed_min == 0 { expected } else { parsed_min };
    let tx = wallet.create_qub_melt_for_jin_transaction(&chain, &settings, qub_amount, Amount::from_str(fee.trim())?, min_units)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-qub-jin-melt")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok((txid, relayed, chain.mempool.len()))
}

fn pool_create_price_preview(config_path: &str, capacity_slots: u32) -> String {
    match load_gui_settings(config_path).and_then(|settings| pool_create_price_atoms(&settings, capacity_slots).and_then(Amount::from_atoms)) {
        Ok(amount) => format!("Create cost: {} QUB for {} slots", amount, capacity_slots),
        Err(err) => format!("Create cost unavailable: {err:#}"),
    }
}

fn pool_topup_price_preview(config_path: &str, extra_slots: u32) -> String {
    match load_gui_settings(config_path).and_then(|settings| pool_topup_price_atoms(&settings, extra_slots).and_then(Amount::from_atoms)) {
        Ok(amount) => format!("Top-up cost: {} QUB for +{} slots", amount, extra_slots),
        Err(err) => format!("Top-up cost unavailable: {err:#}"),
    }
}

fn execute_gui_pool_create(config_path: &str, name: &str, commission_bps: &str, capacity_slots: u32, manager_address: &str, fee: &str) -> Result<PoolGuiEvent> {
    let settings = load_gui_settings(config_path)?;
    hf127_pre_tx_canonical_gate(&settings, 30_000)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.is_empty() { anyhow::bail!("wallet has no local private key"); }
    let manager = if manager_address.trim().is_empty() {
        Address::parse_with_prefix(wallet.default_address().context("wallet empty")?, &settings.network.address_prefix)?
    } else {
        Address::parse_with_prefix(manager_address.trim(), &settings.network.address_prefix)?
    };
    let normalized = normalize_pool_name(name, settings.pools.max_name_chars, settings.pools.max_name_bytes)?;
    let bps = commission_bps.trim().parse::<u16>()?;
    let price = pool_create_price_atoms(&settings, capacity_slots)?;
    let tx = wallet.create_pool_create_transaction(&chain, &settings, &normalized, &manager, bps, capacity_slots, Amount::from_str(fee.trim())?)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok(PoolGuiEvent::Created {
        action: "create".to_string(),
        txid: txid.clone(),
        pool_id: txid.clone(),
        relayed_to_peers: relayed,
        local_mempooltx: chain.mempool.len(),
        message: format!("Pool '{}' pending. Cost {} QUB, 50/50 protocol/miner split. Acknowledged by {} peer(s).", normalized, Amount::from_atoms(price)?, relayed),
    })
}

fn execute_gui_pool_topup(config_path: &str, pool_id: &str, extra_slots: u32, fee: &str) -> Result<PoolGuiEvent> {
    let settings = load_gui_settings(config_path)?;
    hf127_pre_tx_canonical_gate(&settings, 30_000)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    let pool_id_h = Hash256::from_hex(pool_id.trim())?;
    let price = pool_topup_price_atoms(&settings, extra_slots)?;
    let tx = wallet.create_pool_topup_transaction(&chain, &settings, pool_id_h, extra_slots, Amount::from_str(fee.trim())?)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok(PoolGuiEvent::Created {
        action: "capacity top-up".to_string(),
        txid,
        pool_id: pool_id_h.to_string(),
        relayed_to_peers: relayed,
        local_mempooltx: chain.mempool.len(),
        message: format!("Capacity top-up +{} slots pending. Cost {} QUB. Acknowledged by {} peer(s).", extra_slots, Amount::from_atoms(price)?, relayed),
    })
}

fn execute_gui_pool_set_commission(config_path: &str, pool_id: &str, new_bps: &str, fee: &str) -> Result<PoolGuiEvent> {
    let settings = load_gui_settings(config_path)?;
    hf127_pre_tx_canonical_gate(&settings, 30_000)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    let pool_id_h = Hash256::from_hex(pool_id.trim())?;
    let bps = new_bps.trim().parse::<u16>()?;
    let tx = wallet.create_pool_set_commission_transaction(&chain, &settings, pool_id_h, bps, Amount::from_str(fee.trim())?)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok(PoolGuiEvent::Created {
        action: "commission decrease".to_string(),
        txid,
        pool_id: pool_id_h.to_string(),
        relayed_to_peers: relayed,
        local_mempooltx: chain.mempool.len(),
        message: format!("Commission decrease to {:.2}% pending. Acknowledged by {} peer(s).", bps as f64 / 100.0, relayed),
    })
}

fn execute_gui_pool_rename(config_path: &str, pool_id: &str, new_name: &str, fee: &str) -> Result<PoolGuiEvent> {
    let settings = load_gui_settings(config_path)?;
    hf127_pre_tx_canonical_gate(&settings, 30_000)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_or_init_wallet(&settings)?;
    let pool_id_h = Hash256::from_hex(pool_id.trim())?;
    let normalized = normalize_pool_name(new_name, settings.pools.max_name_chars, settings.pools.max_name_bytes)?;
    let tx = wallet.create_pool_rename_transaction(&chain, &settings, pool_id_h, &normalized, Amount::from_str(fee.trim())?)?;
    let txid_h = chain.accept_transaction_to_mempool(tx.clone(), &settings)?;
    let txid = txid_h.to_string();
    hf117_remember_pending_tx(&settings, &tx, "gui-transaction")?;
    save_chain(&settings, &chain)?;
    let relayed = hf117_relay_exact_wallet_tx(&settings, &tx, &txid_h);
    Ok(PoolGuiEvent::Created {
        action: "rename".to_string(),
        txid,
        pool_id: pool_id_h.to_string(),
        relayed_to_peers: relayed,
        local_mempooltx: chain.mempool.len(),
        message: format!("Pool rename to '{}' pending. Acknowledged by {} peer(s).", normalized, relayed),
    })
}

fn wallet_key_for_gui_pool(settings: &Settings, wallet: &WalletFile, address: &str) -> Result<WalletKey> {
    let target = if address.trim().is_empty() {
        wallet.default_address().context("wallet empty; create/import a local key first")?.to_string()
    } else {
        Address::parse_with_prefix(address.trim(), &settings.network.address_prefix)?.to_string()
    };
    wallet.keys.iter().find(|k| k.address == target).cloned().with_context(|| format!("wallet does not contain private key for {target}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PoolShareSearch {
    Found(u64),
    Continue,
    Cancelled,
    ParentChanged,
}

fn hf130_search_pool_share_batch(
    cursor: &mut u64,
    stop: &AtomicBool,
    deadline: Instant,
    mut parent_is_current: impl FnMut() -> Result<bool>,
    mut meets_target: impl FnMut(u64) -> Result<bool>,
) -> Result<PoolShareSearch> {
    if stop.load(Ordering::Relaxed) { return Ok(PoolShareSearch::Cancelled); }
    if Instant::now() >= deadline { return Ok(PoolShareSearch::Continue); }
    if !parent_is_current()? { return Ok(PoolShareSearch::ParentChanged); }
    let start = *cursor;
    loop {
        // At most 256 ordinary share hashes between cancellation/time checks.
        // The caller returns after one second to recheck the canonical parent.
        for _ in 0..256 {
            let nonce = *cursor;
            *cursor = cursor.wrapping_add(1);
            if meets_target(nonce)? {
                if stop.load(Ordering::Relaxed) { return Ok(PoolShareSearch::Cancelled); }
                if !parent_is_current()? { return Ok(PoolShareSearch::ParentChanged); }
                if stop.load(Ordering::Relaxed) { return Ok(PoolShareSearch::Cancelled); }
                return Ok(PoolShareSearch::Found(nonce));
            }
            if *cursor == start { anyhow::bail!("pool share nonce space exhausted"); }
        }
        if stop.load(Ordering::Relaxed) { return Ok(PoolShareSearch::Cancelled); }
        if Instant::now() >= deadline { return Ok(PoolShareSearch::Continue); }
    }
}

fn hf130_share_parent_is_current(settings: &Settings, parent: (u32, Hash256)) -> Result<bool> {
    if let Some(live) = live_chain_arc(settings) {
        // Never wait on the embedded writer from a cancellation checkpoint.
        // Busy means rebuild/retry, not permission to hash an unchecked parent.
        return Ok(live.try_lock().map(|chain| (chain.height(), chain.tip_hash()) == parent).unwrap_or(false));
    }
    if let Some(identity) = fast_storage_identity(settings)? {
        return Ok((identity.committed_height, identity.tip_hash) == parent);
    }
    let current = hf88_load_chain_for_gui_snapshot(settings)?;
    Ok((current.height(), current.tip_hash()) == parent)
}

fn find_gui_pool_share_nonce(
    settings: &Settings, pool_id: Hash256, miner_address: &str,
    parent: (u32, Hash256), cursor: &mut u64, stop: &AtomicBool,
    deadline: Instant,
) -> Result<PoolShareSearch> {
    hf130_search_pool_share_batch(cursor, stop, deadline,
        || hf130_share_parent_is_current(settings, parent),
        |nonce| pool_share_meets_target(settings, pool_id, miner_address, parent.0, parent.1, nonce))
}

fn create_gui_local_pool_share(
    settings: &Settings, chain: &mut ChainState, pool_id: Hash256,
    miner_key: &WalletKey, parent: (u32, Hash256), nonce: u64, stop: &AtomicBool, relay_now: bool,
) -> Result<(Hash256, u64, usize)> {
    // Search never persists the stale capture it started with. Re-admit against
    // the latest canonical state using unchanged share validation rules.
    if stop.load(Ordering::Relaxed) { anyhow::bail!("pool share preparation cancelled"); }
    *chain = load_or_init_chain(settings)?;
    if stop.load(Ordering::Relaxed) { anyhow::bail!("pool share preparation cancelled"); }
    if (chain.height(), chain.tip_hash()) != parent { anyhow::bail!("pool share parent changed; rebuilding"); }
    let registry = cached_pools_registry_from_blocks(settings, &chain.blocks)?;
    if !registry.contains_key(&pool_id) { anyhow::bail!("unknown pool_id; create/confirm pool first"); }
    if vault_present_for_settings(settings)? { let _ = load_wallet_for_mining(settings)?; }
    let tx = create_pool_share_transaction(settings, pool_id, miner_key, parent.0, parent.1, nonce)?;
    if stop.load(Ordering::Relaxed) { anyhow::bail!("pool share preparation cancelled"); }
    let txid = chain.accept_transaction_to_mempool(tx.clone(), settings)?;
    let _ = hf117_remember_pending_tx(settings, &tx, "gui-pool-share");
    save_chain(settings, chain)?;
    // Once durable admission starts, finish it. Stop suppresses optional relay;
    // the next normal pending-transaction relay can deliver the valid share.
    let relayed = if !relay_now || stop.load(Ordering::Relaxed) { 0 } else { hf117_relay_exact_wallet_tx(settings, &tx, &txid) };
    Ok((txid, nonce, relayed))
}

fn execute_gui_pool_join(config_path: &str, pool_id: &str, miner_address: &str) -> Result<PoolGuiEvent> {
    let settings = load_gui_settings(config_path)?;
    p2p::mining_safety_check(&settings)?;
    let mut chain = load_or_init_chain(&settings)?;
    let wallet = load_wallet_for_mining(&settings).map_err(|e| permanent_miner_plan_error(format!("Unlock the QUB wallet for pool mining: {e:#}")))?;
    let pool_id_h = Hash256::from_hex(pool_id.trim())?;
    let key = wallet_key_for_gui_pool(&settings, &wallet, miner_address)?;
    let stop = AtomicBool::new(false);
    let parent = (chain.height(), chain.tip_hash());
    let mut cursor = 0;
    let deadline = Instant::now() + Duration::from_secs(30);
    let nonce = loop {
        if Instant::now() >= deadline {
            anyhow::bail!("Pool share preparation timed out after 30s. Start pool mining to continue automatic share preparation.");
        }
        match find_gui_pool_share_nonce(&settings, pool_id_h, &key.address, parent, &mut cursor, &stop,
            deadline.min(Instant::now() + Duration::from_secs(1)))? {
            PoolShareSearch::Found(nonce) => break nonce,
            PoolShareSearch::Continue => {},
            PoolShareSearch::Cancelled => anyhow::bail!("pool join cancelled"),
            PoolShareSearch::ParentChanged => anyhow::bail!("Canonical parent changed during pool join. Retry, or start pool mining for automatic preparation."),
        }
    };
    let (txid, nonce, relayed) = create_gui_local_pool_share(&settings, &mut chain, pool_id_h, &key, parent, nonce, &stop, true)?;
    Ok(PoolGuiEvent::Created {
        action: "join".to_string(),
        txid: txid.to_string(),
        pool_id: pool_id_h.to_string(),
        relayed_to_peers: relayed,
        local_mempooltx: chain.mempool.len(),
        message: format!("Pool share submitted with nonce {} and relayed to {} peer(s). It becomes active after confirmation in a block.", nonce, relayed),
    })
}

fn query_gui_tx_status(config_path: &str, txid: &str) -> Result<TxUiStatus> {
    let settings = load_gui_settings(config_path)?;
    let chain = load_or_init_chain(&settings)?;
    for (height, block) in chain.blocks.iter().enumerate().skip(1) {
        if block
            .transactions
            .iter()
            .any(|tx| tx.txid().to_string() == txid)
        {
            let h = height as u32;
            let confirmations = chain.height().saturating_sub(h).saturating_add(1);
            return Ok(TxUiStatus::Confirmed {
                height: h,
                confirmations,
            });
        }
    }
    if chain
        .mempool
        .iter()
        .any(|tx| tx.txid().to_string() == txid)
    {
        return Ok(TxUiStatus::PendingMempool);
    }
    Ok(TxUiStatus::NotFound)
}

fn create_local_wallet_address(config_path: &str, _accepted_plaintext_risk: bool) -> Result<String> {
    let settings = load_gui_settings(config_path)?;
    require_native_wallet_unlocked(&settings)?;
    let chain = load_or_init_chain(&settings)?;
    let mut wallet = load_or_init_wallet(&settings)?;
    let key = wallet.create_key(&settings, "gui-miner", chain.height())?;
    save_wallet(&settings, &wallet)?;
    Ok(key.address.clone())
}

fn import_private_key_hex(config_path: &str, secret_hex: &str, label: &str) -> Result<String> {
    let settings = load_gui_settings(config_path)?;
    require_native_wallet_unlocked(&settings)?;
    let chain = load_or_init_chain(&settings)?;
    let secret = secret_key_from_hex(secret_hex.trim())?;
    let public = public_key_from_secret(&secret);
    let address = address_from_public_key(&settings.network.address_prefix, &public).to_string();
    let mut wallet = load_or_init_wallet(&settings)?;
    if wallet.keys.iter().any(|k| k.address == address) {
        anyhow::bail!("wallet already contains this address");
    }
    wallet.keys.push(WalletKey {
        address: address.clone(),
        public_key_hex: hex::encode(public.serialize()),
        secret_key_hex: secret_key_to_hex(&secret),
        label: if label.trim().is_empty() { "imported-gui-key".to_string() } else { label.trim().to_string() },
        created_height: chain.height(),
    });
    if wallet.default_index.is_none() { wallet.default_index = Some(wallet.keys.len().saturating_sub(1)); }
    save_wallet(&settings, &wallet)?;
    Ok(address)
}

fn delete_local_wallet_private_keys(config_path: &str) -> Result<usize> {
    let settings = load_gui_settings(config_path)?;
    let mut wallet = load_or_init_wallet(&settings)?;
    let deleted = wallet.keys.len();
    wallet.keys.clear();
    wallet.default_index = None;
    save_wallet(&settings, &wallet)?;
    Ok(deleted)
}


fn gpu_device_selectors_for_mining(selected: &str) -> Vec<String> {
    let selected = selected.trim();
    if selected.eq_ignore_ascii_case(gpu_miner::GPU_DEVICE_ALL_DETECTED) {
        // QUB Core/v1.6.9: optional experimental mode. This deliberately includes
        // integrated GPUs as well as discrete GPUs. It is useful for testing, but
        // on some hybrid laptops it can reduce dGPU boost because both devices
        // share the same thermal/power envelope.
        return match gpu_miner::available_gpu_device_labels() {
            Ok(labels) if !labels.is_empty() => labels,
            _ => vec![String::new()],
        };
    }
    if selected.is_empty() || selected.eq_ignore_ascii_case(gpu_miner::GPU_DEVICE_ALL) {
        // high-performance/v1.6.0: "All" means all high-performance GPUs by default. On
        // hybrid laptops this avoids letting the integrated OpenCL device drag
        // the discrete RTX device into a shared low-power scheduling path. The
        // integrated GPU is still visible in the dropdown and can be selected explicitly.
        match gpu_miner::preferred_gpu_device_labels() {
            Ok(labels) if !labels.is_empty() => labels,
            _ => match gpu_miner::available_gpu_device_labels() {
                Ok(labels) if !labels.is_empty() => labels,
                _ => vec![String::new()],
            },
        }
    } else {
        vec![selected.to_string()]
    }
}

fn run_miner(
    config_path: String,
    payout: String,
    cpu_percent: u8,
    gpu_percent: u8,
    cpu_worker_override: usize,
    gpu_work_items_override: usize,
    gpu_device_selector: String,
    pace_to_target_spacing: bool,
    events: mpsc::Sender<MinerEvent>,
    stop: Arc<AtomicBool>,
) {
    let mut restart_allowed = true;
    let mut pinned_address = None;
    let mut cpu_session_total = 0u64;
    let gpu_session_totals: GpuSessionTotals = Arc::new(Mutex::new(HashMap::new()));
    while !stop.load(Ordering::Relaxed) {
        match p2p::hf130_with_mining_cancellation(stop.clone(), || run_miner_inner(
            config_path.clone(),
            payout.clone(),
            cpu_percent,
            gpu_percent,
            cpu_worker_override,
            gpu_work_items_override,
            gpu_device_selector.clone(),
            pace_to_target_spacing,
            &events,
            &mut cpu_session_total,
            gpu_session_totals.clone(),
            &mut pinned_address,
            stop.clone(),
        )) {
            Ok(_) => break,
            Err(err) => {
                if let Some(message) = permanent_miner_plan_message(&err) {
                    restart_allowed = false;
                    let _ = events.send(MinerEvent::PlanRejected(message));
                    break;
                }
                let _ = events.send(MinerEvent::Status(format!("Miner worker recovered from transient error: {err:#}. Retrying in 5s...")));
                for _ in 0..50 {
                    if stop.load(Ordering::Relaxed) { break; }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
    let reason = hf130_miner_exit_reason(stop.load(Ordering::Relaxed), restart_allowed);
    stop.store(true, Ordering::Relaxed);
    let _ = events.send(MinerEvent::Stopped { reason });
}

fn run_pool_miner(
    config_path: String,
    pool_id_s: String,
    miner_address: String,
    cpu_percent: u8,
    gpu_percent: u8,
    cpu_worker_override: usize,
    gpu_work_items_override: usize,
    gpu_device_selector: String,
    events: mpsc::Sender<MinerEvent>,
    stop: Arc<AtomicBool>,
) {
    let mut restart_allowed = true;
    let mut pinned_address = None;
    let mut cpu_session_total = 0u64;
    let gpu_session_totals: GpuSessionTotals = Arc::new(Mutex::new(HashMap::new()));
    while !stop.load(Ordering::Relaxed) {
        match p2p::hf130_with_mining_cancellation(stop.clone(), || run_pool_miner_inner(
            config_path.clone(),
            pool_id_s.clone(),
            miner_address.clone(),
            cpu_percent,
            gpu_percent,
            cpu_worker_override,
            gpu_work_items_override,
            gpu_device_selector.clone(),
            &events,
            &mut cpu_session_total,
            gpu_session_totals.clone(),
            &mut pinned_address,
            stop.clone(),
        )) {
            Ok(_) => break,
            Err(err) => {
                if let Some(message) = permanent_miner_plan_message(&err) {
                    restart_allowed = false;
                    let _ = events.send(MinerEvent::PlanRejected(message));
                    break;
                }
                let _ = events.send(MinerEvent::Status(format!("Pool miner worker recovered from transient error: {err:#}. Retrying in 5s...")));
                for _ in 0..50 {
                    if stop.load(Ordering::Relaxed) { break; }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
    let reason = hf130_miner_exit_reason(stop.load(Ordering::Relaxed), restart_allowed);
    stop.store(true, Ordering::Relaxed);
    let _ = events.send(MinerEvent::Stopped { reason });
}

// Join on normal exits and when Rust unwinds. A panic=abort release terminates
// the process instead; it does not run Drop and cannot resume in-process.
struct MiningRoundWorkers {
    joins: Vec<thread::JoinHandle<()>>,
    round_stop: Arc<AtomicBool>,
}

// Workers stop sibling nonce lanes before publishing a found block. A hit can
// therefore arrive while the controller is checking the network, or before it
// first enters recv_timeout. After every worker is joined, its channel is the
// complete result of the round; do not mistake the stop flag for an empty result.
// An explicit user Stop still cancels submission, including an already received
// candidate. The caller must also retain the canonical-parent submit guards.
fn hf131_finish_round_candidate<T>(
    received: Option<T>,
    receiver: &mpsc::Receiver<T>,
    cancelled: bool,
) -> Option<T> {
    if cancelled { None } else { received.or_else(|| receiver.try_recv().ok()) }
}

impl MiningRoundWorkers {
    fn new(round_stop: Arc<AtomicBool>) -> Self { Self { joins: Vec::new(), round_stop } }
    fn push(&mut self, join: thread::JoinHandle<()>) { self.joins.push(join); }
    fn is_empty(&self) -> bool { self.joins.is_empty() }
    fn join_all(&mut self) {
        self.round_stop.store(true, Ordering::Relaxed);
        for join in self.joins.drain(..) { let _ = join.join(); }
    }
}

impl Drop for MiningRoundWorkers {
    fn drop(&mut self) { self.join_all(); }
}

const PERMANENT_MINER_PLAN_PREFIX: &str = "PERMANENT_MINER_PLAN:";

fn permanent_miner_plan_error(message: impl AsRef<str>) -> anyhow::Error {
    anyhow::anyhow!("{} {}", PERMANENT_MINER_PLAN_PREFIX, message.as_ref())
}

fn permanent_miner_plan_message(err: &anyhow::Error) -> Option<String> {
    let message = format!("{err:#}");
    message
        .find(PERMANENT_MINER_PLAN_PREFIX)
        .map(|index| message[index + PERMANENT_MINER_PLAN_PREFIX.len()..].trim().to_string())
}

fn hf131_resolve_mining_address(
    prefix: &str,
    input: &str,
    pinned_address: &mut Option<String>,
    resolve_qns: impl FnOnce(&str) -> Result<Option<String>>,
) -> Result<Address> {
    // Keep one destination across controller retries. Changing QNS ownership
    // or editing the textbox cannot redirect an already running mining plan.
    if let Some(pinned) = pinned_address.as_deref() {
        return Address::parse_with_prefix(pinned, prefix)
            .map_err(|err| permanent_miner_plan_error(format!("Pinned mining payout does not match the active network: {err:#}")));
    }
    let input = input.trim();
    let resolved = if input.to_ascii_lowercase().ends_with(".qub") {
        resolve_qns(input)
            .map_err(|err| permanent_miner_plan_error(format!("Could not resolve mining QNS name {input}: {err:#}")))?
            .ok_or_else(|| permanent_miner_plan_error(format!("Mining QNS name not found in the validated chain: {input}. Check the name and press Start again.")))?
    } else {
        input.to_string()
    };
    let address = Address::parse_with_prefix(&resolved, prefix)
        .map_err(|err| permanent_miner_plan_error(format!("Invalid mining payout for {prefix}: {err:#}. Correct the payout and press Start again.")))?;
    *pinned_address = Some(address.to_string());
    Ok(address)
}

fn hf131_mining_payout_syntax(settings: &Settings, input: &str) -> Result<()> {
    if input.trim().to_ascii_lowercase().ends_with(".qub") {
        normalize_qns_name(input, settings.qns.max_label_chars)
            .map_err(|err| permanent_miner_plan_error(format!("Invalid mining QNS name: {err:#}")))?;
    } else {
        Address::parse_with_prefix(input.trim(), &settings.network.address_prefix)
            .map_err(|err| permanent_miner_plan_error(format!("Invalid mining payout: {err:#}. Correct the payout and press Start again.")))?;
    }
    Ok(())
}

fn hf131_pool_mining_key(settings: &Settings, wallet: &WalletFile, address: &str) -> Result<WalletKey> {
    wallet_key_for_gui_pool(settings, wallet, address)
        .map_err(|err| permanent_miner_plan_error(format!("Pool payout needs its local wallet key: {err:#}. Select an owned address and press Start again.")))
}

fn hf131_pin_gui_mining_payout(
    settings: &Settings, chain: &ChainState, input: &str,
    pinned_address: &mut Option<String>, events: &mpsc::Sender<MinerEvent>,
) -> Result<Address> {
    let newly_resolved = pinned_address.is_none();
    let address = hf131_resolve_mining_address(
        &settings.network.address_prefix, input, pinned_address,
        |name| Ok(qns_resolve(settings, chain, name)?.map(|record| record.address)),
    )?;
    if newly_resolved {
        let _ = events.send(MinerEvent::PayoutResolved {
            requested: input.to_string(), address: address.to_string(),
        });
    }
    Ok(address)
}

fn run_pool_miner_inner(
    config_path: String,
    pool_id_s: String,
    miner_address: String,
    cpu_percent: u8,
    gpu_percent: u8,
    cpu_worker_override: usize,
    gpu_work_items_override: usize,
    gpu_device_selector: String,
    events: &mpsc::Sender<MinerEvent>,
    cpu_session_total: &mut u64,
    gpu_session_totals: GpuSessionTotals,
    pinned_address: &mut Option<String>,
    stop: Arc<AtomicBool>,
) -> Result<()> {
    let pool_id = Hash256::from_hex(&pool_id_s)
        .map_err(|err| permanent_miner_plan_error(format!("Invalid pool ID: {err:#}")))?;
    let logical = logical_cpus();
    let (threads, duty) = resource_plan(logical, cpu_percent, cpu_worker_override);
    let mut share_nonce_start = 0u64;
    let mut share_nonce_parent: Option<(u32, Hash256)> = None;
    let mut last_share_parent: Option<(u32, Hash256)> = None;

    'pool_round: while !stop.load(Ordering::Relaxed) {
        let mut settings = load_gui_settings(&config_path)?;
        hf131_mining_payout_syntax(&settings, pinned_address.as_deref().unwrap_or(&miner_address))?;
        settings.mining.enabled = true;
        settings.mining.miner_address = miner_address.clone();
        {
            match p2p::mining_safety_check(&settings) {
                Ok(report) if report.peers_contacted > 0 => {
                    let _ = events.send(MinerEvent::Status(format!("Pool mining safety OK: peers={} adopted={} connected={} height=#{}", report.peers_contacted, report.chains_adopted, report.blocks_connected, report.height)));
                }
                Ok(_) => {}
                Err(err) => {
                    let _ = events.send(MinerEvent::Status(format!("Pool mining is waiting for a valid local mining parent: {err:#}. Retrying...")));
                    for _ in 0..20 {
                        if stop.load(Ordering::Relaxed) { break; }
                        thread::sleep(Duration::from_millis(100));
                    }
                    continue;
                }
            }
        }

        let mut chain = load_or_init_chain(&settings)?;
        let wallet = load_wallet_for_mining(&settings).map_err(|e| permanent_miner_plan_error(format!("Unlock the QUB wallet for pool mining: {e:#}")))?;
        let payout = hf131_pin_gui_mining_payout(
            &settings, &chain, &miner_address, pinned_address, events,
        )?;
        let key = hf131_pool_mining_key(&settings, &wallet, &payout.to_string())?;
        settings.mining.miner_address = payout.to_string();
        {
            match p2p::mining_parent_guard(&settings, chain.height(), chain.tip_hash()) {
                Ok(report) if report.peers_contacted > 0 => {
                    let _ = events.send(MinerEvent::Status(format!("Pool template guard OK: peers={} height=#{}", report.peers_contacted, report.height)));
                }
                Ok(_) => {}
                Err(err) => {
                    let _ = events.send(MinerEvent::Status(format!("Pool miner is refreshing the latest locally validated candidate: {err:#}. Retrying...")));
                    for _ in 0..30 {
                        if stop.load(Ordering::Relaxed) { break; }
                        thread::sleep(Duration::from_millis(100));
                    }
                    continue;
                }
            }
        }
        // HF124/v1.8.1: submit at most one local share per canonical parent.
        // The previous outer-loop behavior could mint another share whenever a
        // mining round restarted, feeding a self-amplifying mempool/rebuild loop.
        let share_parent = (chain.height(), chain.tip_hash());
        if share_nonce_parent != Some(share_parent) {
            share_nonce_start = 0;
            share_nonce_parent = Some(share_parent);
        }
        let own_share_pending = chain.mempool.iter().any(|tx| {
            parse_pool_share_tx(tx)
                .map(|share| {
                    share.pool_id == pool_id
                        && share.miner_address == key.address
                        && share.parent_height == share_parent.0
                        && share.parent_hash == share_parent.1
                })
                .unwrap_or(false)
        });
        if own_share_pending {
            last_share_parent = Some(share_parent);
        } else if last_share_parent == Some(share_parent) {
            let confirmed_score = pool_share_scores_from_blocks(
                &settings,
                &chain.blocks,
                chain.height().saturating_add(1),
                pool_id,
            )
            .values()
            .copied()
            .fold(0u128, u128::saturating_add);
            if confirmed_score == 0 {
                // The locally submitted bootstrap share was evicted or lost
                // during reload/relay. Admission duplicate checks are the
                // authority, so allow one deterministic resubmission instead
                // of leaving this empty pool stalled on the same parent.
                last_share_parent = None;
            }
        }
        if last_share_parent != Some(share_parent) {
            let _ = events.send(MinerEvent::Status(format!(
                "Preparing pool share for parent #{}; Stop remains available.", share_parent.0)));
            let mut last_status = Instant::now();
            let nonce = loop {
                match find_gui_pool_share_nonce(&settings, pool_id, &key.address, share_parent,
                    &mut share_nonce_start, &stop, Instant::now() + Duration::from_secs(1))? {
                    PoolShareSearch::Found(nonce) => break nonce,
                    PoolShareSearch::Cancelled => return Ok(()),
                    PoolShareSearch::ParentChanged => {
                        let _ = events.send(MinerEvent::Status("Pool share parent changed or writer busy; rebuilding from canonical state.".to_string()));
                        continue 'pool_round;
                    }
                    PoolShareSearch::Continue => {
                        if last_status.elapsed() >= Duration::from_secs(5) {
                            let _ = events.send(MinerEvent::Status(format!(
                                "Preparing pool share for parent #{} (nonce cursor {}); checking Stop and canonical parent.",
                                share_parent.0, share_nonce_start)));
                            last_status = Instant::now();
                        }
                    }
                }
            };
            if stop.load(Ordering::Relaxed) { return Ok(()); }
            match create_gui_local_pool_share(&settings, &mut chain, pool_id, &key, share_parent, nonce, &stop, false) {
                Ok((share_txid, nonce, _relayed)) => {
                    last_share_parent = Some(share_parent);
                    let _ = events.send(MinerEvent::Status(format!(
                        "Pool share submitted once for parent #{}: {} nonce={}",
                        share_parent.0, shorten_hash(&share_txid.to_string()), nonce)));
                    chain = load_or_init_chain(&settings)?;
                }
                Err(err) => {
                    let _ = events.send(MinerEvent::Status(format!("Pool share warning: {err:#}")));
                    if stop.load(Ordering::Relaxed) { return Ok(()); }
                    continue 'pool_round;
                }
            }
        }
        if stop.load(Ordering::Relaxed) { return Ok(()); }

        // HF128/v1.8.4: one centralized planner selects an ordinary
        // consensus-marked PPLNS block, a markerless Melt compatibility block,
        // or a markerless empty-window share bootstrap. All modes retain the
        // unchanged HF127 block/transaction validators.
        let candidate_plan = build_pool_candidate_plan(&chain, &settings, pool_id)?;
        let pool_mode = candidate_plan.mode;
        let candidate_parts = Arc::new(candidate_plan.parts);
        let pool_outputs = Arc::new(candidate_plan.outputs);
        let target_height = candidate_parts.height;
        let selected_pool_shares = candidate_parts
            .non_coinbase_transactions
            .iter()
            .filter(|tx| is_pool_share_transaction(tx))
            .count();
        let available_pool_shares = chain
            .mempool
            .iter()
            .filter(|tx| is_pool_share_transaction(tx))
            .count();
        let template_label = match pool_mode {
            PoolCandidateMode::ConsensusPplns => "HF128 consensus PPLNS",
            PoolCandidateMode::MeltCompatibility => "HF128 markerless Melt compatibility",
            PoolCandidateMode::ShareBootstrapCompatibility => "HF128 markerless share bootstrap",
        };
        let _ = events.send(MinerEvent::Status(format!(
            "{template_label} template: {selected_pool_shares}/{available_pool_shares} pool share(s), {} candidate transaction(s) from {} mempool transaction(s), parent #{} {}.",
            candidate_parts.non_coinbase_transactions.len(),
            chain.mempool.len(),
            target_height.saturating_sub(1),
            shorten_hash(&candidate_parts.prev_block_hash.to_string())
        )));
        let round_stop = Arc::new(AtomicBool::new(false));
        let hash_counter = Arc::new(AtomicU64::new(0));
        let gpu_hash_counter = Arc::new(AtomicU64::new(0));
        let gpu_enabled = gpu_percent > 0;
        let gpu_selectors = if gpu_enabled { gpu_device_selectors_for_mining(&gpu_device_selector) } else { Vec::new() };
        let (found_tx, found_rx) = mpsc::channel::<Block>();
        let mut joins = MiningRoundWorkers::new(round_stop.clone());
        if stop.load(Ordering::Relaxed) { return Ok(()); }
        let mut cpu_worker_start_error = None::<String>;

        for worker_id in 0..threads {
            let worker_parts = candidate_parts.clone();
            let worker_outputs = pool_outputs.clone();
            let worker_found_tx = found_tx.clone();
            let worker_events = events.clone();
            let worker_stop = stop.clone();
            let worker_round_stop = round_stop.clone();
            let worker_hashes = hash_counter.clone();
            match thread::Builder::new()
                .name(format!("qub-pool-cpu-{worker_id}"))
                .spawn(move || {
                    pool_mine_worker(
                        worker_id,
                        threads,
                        duty,
                        worker_parts,
                        worker_outputs,
                        pool_id,
                        pool_mode,
                        worker_hashes,
                        worker_found_tx,
                        worker_events,
                        worker_stop,
                        worker_round_stop,
                    );
                })
            {
                Ok(join) => joins.push(join),
                Err(err) => {
                    cpu_worker_start_error = Some(format!(
                        "Could not start requested CPU worker {worker_id}: {err}. No partial CPU nonce-lane plan will be used. Reduce the manual worker override or inspect operating-system thread limits."
                    ));
                    break;
                }
            }
        }
        if let Some(message) = cpu_worker_start_error {
            round_stop.store(true, Ordering::Relaxed);
            drop(found_tx);
            joins.join_all();
            let _ = events.send(MinerEvent::Status(message.clone()));
            return Err(permanent_miner_plan_error(message));
        }
        if gpu_enabled {
            for (gpu_index, gpu_selector) in gpu_selectors.into_iter().enumerate() {
                let gpu_parts = candidate_parts.clone();
                let gpu_outputs = pool_outputs.clone();
                let gpu_found_tx = found_tx.clone();
                let gpu_events = events.clone();
                let gpu_stop = stop.clone();
                let gpu_round_stop = round_stop.clone();
                let gpu_hashes = gpu_hash_counter.clone();
                let gpu_totals = gpu_session_totals.clone();
                match thread::Builder::new()
                    .name(format!("qub-pool-gpu-{gpu_index}"))
                    .spawn(move || {
                        gpu_pool_mine_worker(
                            gpu_parts,
                            gpu_outputs,
                            pool_id,
                            pool_mode,
                            gpu_percent,
                            gpu_work_items_override,
                            gpu_selector,
                            gpu_index,
                            target_height,
                            gpu_hashes,
                            gpu_totals,
                            gpu_found_tx,
                            gpu_events,
                            gpu_stop,
                            gpu_round_stop,
                        );
                    })
                {
                    Ok(join) => joins.push(join),
                    Err(err) => {
                        let _ = events.send(MinerEvent::Status(format!(
                            "Could not start GPU worker {gpu_index}: {err}. Continuing with the workers that started successfully."
                        )));
                    }
                }
            }
        }
        if joins.is_empty() {
            let message = "No CPU/GPU mining worker could be started. Reduce manual worker/work-item overrides or inspect system, driver, memory, and thread limits.";
            let _ = events.send(MinerEvent::Status(message.to_string()));
            return Err(permanent_miner_plan_error(message));
        }
        let _ = events.send(MinerEvent::Started { threads, duty, target_height });
        drop(found_tx);

        let mut last_tick = Instant::now();
        let mut last_network_check = Instant::now();
        let mut last_template_check = Instant::now();
        let mut found_block = None;
        while !stop.load(Ordering::Relaxed) && !round_stop.load(Ordering::Relaxed) {
            match found_rx.recv_timeout(Duration::from_millis(250)) {
                Ok(block) => { found_block = Some(block); break; }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if last_template_check.elapsed() >= Duration::from_secs(4) {
                if let Ok(current) = load_or_init_chain(&settings) {
                    if current.tip_hash() != chain.tip_hash() {
                        round_stop.store(true, Ordering::Relaxed);
                        break;
                    }
                }
                last_template_check = Instant::now();
            }
            if last_network_check.elapsed() >= Duration::from_secs(5) {
                if let Some(reason) = p2p::hf113_live_tip_pause_reason(&settings, chain.height(), chain.tip_hash(), 520) {
                    let _ = events.send(MinerEvent::Status(format!("Pool candidate paused by local parent validation: {reason}. Rebuilding from the active validated chain.")));
                    round_stop.store(true, Ordering::Relaxed);
                    break;
                }
                if let Ok(current) = load_or_init_chain(&settings) {
                    if current.tip_hash() != chain.tip_hash() {
                        round_stop.store(true, Ordering::Relaxed);
                        break;
                    }
                }
                last_network_check = Instant::now();
            }
            if last_tick.elapsed() >= Duration::from_secs(1) {
                let elapsed = last_tick.elapsed().as_secs_f64().max(0.001);
                let delta = hash_counter.swap(0, Ordering::Relaxed);
                *cpu_session_total = (*cpu_session_total).saturating_add(delta);
                let _ = events.send(MinerEvent::Hashrate { hps: delta as f64 / elapsed, total_hashes: *cpu_session_total, threads, duty, target_height });
                if gpu_enabled {
                    // Per-device GPU workers now report their own measured rates.
                    // Drain the aggregate counter so it cannot overwrite the faster
                    // per-device telemetry with a stale/low controller estimate.
                    let _ = gpu_hash_counter.swap(0, Ordering::Relaxed);
                }
                last_tick = Instant::now();
            }
        }

        round_stop.store(true, Ordering::Relaxed);
        joins.join_all();
        found_block = hf131_finish_round_candidate(
            found_block, &found_rx, stop.load(Ordering::Relaxed),
        );
        let delta = hash_counter.swap(0, Ordering::Relaxed);
        *cpu_session_total = (*cpu_session_total).saturating_add(delta);
        if delta > 0 {
            let elapsed = last_tick.elapsed().as_secs_f64().max(0.001);
            let _ = events.send(MinerEvent::Hashrate { hps: delta as f64 / elapsed, total_hashes: *cpu_session_total, threads, duty, target_height });
        }
        if gpu_enabled {
            let _ = gpu_hash_counter.swap(0, Ordering::Relaxed);
        }

        if stop.load(Ordering::Relaxed) { break; }
        if let Some(block) = found_block {
            let candidate_parent_hash = block.header.prev_block_hash;
            let candidate_parent_height = target_height.saturating_sub(1);
            {
                if let Err(err) = p2p::mining_parent_submit_guard(&settings, candidate_parent_height, candidate_parent_hash) {
                    let _ = events.send(MinerEvent::Status(format!("Pool block discarded before submit by the local parent submit guard: {err:#}")));
                    continue;
                }
            }
            let mut active = load_or_init_chain(&settings)?;
            if stop.load(Ordering::Relaxed) { break; }
            if active.height() != candidate_parent_height || active.tip_hash() != candidate_parent_hash {
                let _ = events.send(MinerEvent::Status("Tip changed while pool mining; candidate discarded before submit.".to_string()));
                continue;
            }
            let reward_atoms = block.transactions.first().map(|tx| tx.outputs.iter().map(|out| out.value.atoms()).sum::<u64>()).unwrap_or(0);
            let txs = block.transactions.len();
            let relay_block = block.clone();
            let hash = connect_block_persist_atomic(&settings, &mut active, block)?;
            let height = active.height();
            if settings.p2p.enabled {
                match p2p::queue_mined_block_relay(&settings, &relay_block, height) {
                    Ok(report) if report.delivered() => {
                        let _ = events.send(MinerEvent::Status(format!(
                            "Pool block delivery acknowledged: {}",
                            report.summary()
                        )));
                    }
                    Ok(report) => {
                        let _ = events.send(MinerEvent::Status(format!(
                            "Pool block is valid and durable but awaits peer acknowledgement; automatic retry active: {}",
                            report.summary()
                        )));
                    }
                    Err(err) => {
                        let _ = events.send(MinerEvent::Status(format!(
                            "Pool block accepted locally; relay queue warning: {err:#}; inspect block-relay-status"
                        )));
                    }
                }
            }
            let jin_reward_units = block_jin_fee_units(&settings, &relay_block);
            let reward = format!("{} QUB + {} JIN", Amount::from_atoms(reward_atoms)?, format_jin_amount(jin_reward_units));
            let active_chain = load_or_init_chain(&settings)?;
            let active_hash_at_height = active_chain.blocks.get(height as usize).map(|block| block.block_hash());
            if active_hash_at_height == Some(hash) {
                let _ = events.send(MinerEvent::BlockFound { height, hash: hash.to_string(), txs, reward, mode: pool_mode.label().to_string() });
            } else {
                let winner_hash = active_hash_at_height
                    .map(|h| h.to_string())
                    .unwrap_or_else(|| active_chain.tip_hash().to_string());
                let _ = events.send(MinerEvent::BlockStale { height, hash: hash.to_string(), winner_hash });
            }
        } else {
            let _ = events.send(MinerEvent::Status("Pool mining latest chain tip...".to_string()));
        }
    }
    Ok(())
}

fn run_miner_inner(
    config_path: String,
    payout: String,
    cpu_percent: u8,
    gpu_percent: u8,
    cpu_worker_override: usize,
    gpu_work_items_override: usize,
    gpu_device_selector: String,
    _pace_to_target_spacing: bool,
    events: &mpsc::Sender<MinerEvent>,
    cpu_session_total: &mut u64,
    gpu_session_totals: GpuSessionTotals,
    pinned_address: &mut Option<String>,
    stop: Arc<AtomicBool>,
) -> Result<()> {
    let logical = logical_cpus();
    let (threads, duty) = resource_plan(logical, cpu_percent, cpu_worker_override);

    while !stop.load(Ordering::Relaxed) {
        let mut settings = load_gui_settings(&config_path)?;
        hf131_mining_payout_syntax(&settings, pinned_address.as_deref().unwrap_or(&payout))?;
        settings.mining.enabled = true;
        settings.mining.miner_address = payout.clone();
        {
            match p2p::mining_safety_check(&settings) {
                Ok(report) if report.peers_contacted > 0 => {
                    let _ = events.send(MinerEvent::Status(format!("Mining safety OK: peers={} adopted={} connected={} height=#{}", report.peers_contacted, report.chains_adopted, report.blocks_connected, report.height)));
                }
                Ok(_) => {}
                Err(err) => {
                    let _ = events.send(MinerEvent::Status(format!("Mining is waiting for a valid local mining parent: {err:#}. Retrying...")));
                    for _ in 0..20 {
                        if stop.load(Ordering::Relaxed) { break; }
                        thread::sleep(Duration::from_millis(100));
                    }
                    continue;
                }
            }
        }
        let base_chain = load_or_init_chain(&settings)?;
        {
            match p2p::mining_parent_guard(&settings, base_chain.height(), base_chain.tip_hash()) {
                Ok(report) if report.peers_contacted > 0 => {
                    let _ = events.send(MinerEvent::Status(format!("Template guard OK: peers={} height=#{}", report.peers_contacted, report.height)));
                }
                Ok(_) => {}
                Err(err) => {
                    let _ = events.send(MinerEvent::Status(format!("Miner is refreshing the latest validated candidate: {err:#}. Retrying...")));
                    for _ in 0..30 {
                        if stop.load(Ordering::Relaxed) { break; }
                        thread::sleep(Duration::from_millis(100));
                    }
                    continue;
                }
            }
        }
        let miner = hf131_pin_gui_mining_payout(
            &settings, &base_chain, &payout, pinned_address, events,
        )?;
        settings.mining.miner_address = miner.to_string();
        // HF124/v1.8.1: assemble and contextually validate the transaction set
        // once per canonical parent. All CPU/GPU workers share these immutable
        // parts and vary only coinbase extra-nonce/header nonce.
        let candidate_parts = Arc::new(build_candidate_block_parts(
            &base_chain,
            &settings,
            Some(&miner.to_string()),
        )?);
        let target_height = candidate_parts.height;
        let _ = events.send(MinerEvent::Status(format!(
            "HF124 stable solo template: {} candidate transaction(s) from {} mempool transaction(s), parent #{} {}.",
            candidate_parts.non_coinbase_transactions.len(),
            base_chain.mempool.len(),
            target_height.saturating_sub(1),
            shorten_hash(&candidate_parts.prev_block_hash.to_string())
        )));
        let round_stop = Arc::new(AtomicBool::new(false));
        let hash_counter = Arc::new(AtomicU64::new(0));
        let (found_tx, found_rx) = mpsc::channel::<Block>();
        let mut joins = MiningRoundWorkers::new(round_stop.clone());
        if stop.load(Ordering::Relaxed) { return Ok(()); }
        let mut cpu_worker_start_error = None::<String>;

        for worker_id in 0..threads {
            let worker_parts = candidate_parts.clone();
            let worker_miner = miner.clone();
            let worker_found_tx = found_tx.clone();
            let worker_events = events.clone();
            let worker_stop = stop.clone();
            let worker_round_stop = round_stop.clone();
            let worker_hashes = hash_counter.clone();
            match thread::Builder::new()
                .name(format!("qub-solo-cpu-{worker_id}"))
                .spawn(move || {
                    mine_worker(
                        worker_id,
                        threads,
                        duty,
                        worker_parts,
                        worker_miner,
                        worker_hashes,
                        worker_found_tx,
                        worker_events,
                        worker_stop,
                        worker_round_stop,
                    );
                })
            {
                Ok(join) => joins.push(join),
                Err(err) => {
                    cpu_worker_start_error = Some(format!(
                        "Could not start requested CPU worker {worker_id}: {err}. No partial CPU nonce-lane plan will be used. Reduce the manual worker override or inspect operating-system thread limits."
                    ));
                    break;
                }
            }
        }
        if let Some(message) = cpu_worker_start_error {
            round_stop.store(true, Ordering::Relaxed);
            drop(found_tx);
            joins.join_all();
            let _ = events.send(MinerEvent::Status(message.clone()));
            return Err(permanent_miner_plan_error(message));
        }

        let gpu_hash_counter = Arc::new(AtomicU64::new(0));
        let gpu_enabled = gpu_percent > 0;
        let gpu_selectors = if gpu_enabled { gpu_device_selectors_for_mining(&gpu_device_selector) } else { Vec::new() };
        if gpu_enabled {
            for (gpu_index, gpu_selector) in gpu_selectors.into_iter().enumerate() {
                let gpu_parts = candidate_parts.clone();
                let gpu_miner_addr = miner.clone();
                let gpu_found_tx = found_tx.clone();
                let gpu_events = events.clone();
                let gpu_stop = stop.clone();
                let gpu_round_stop = round_stop.clone();
                let gpu_hashes = gpu_hash_counter.clone();
                let gpu_totals = gpu_session_totals.clone();
                match thread::Builder::new()
                    .name(format!("qub-solo-gpu-{gpu_index}"))
                    .spawn(move || {
                        gpu_mine_worker(
                            gpu_parts,
                            gpu_miner_addr,
                            gpu_percent,
                            gpu_work_items_override,
                            gpu_selector,
                            gpu_index,
                            target_height,
                            gpu_hashes,
                            gpu_totals,
                            gpu_found_tx,
                            gpu_events,
                            gpu_stop,
                            gpu_round_stop,
                        );
                    })
                {
                    Ok(join) => joins.push(join),
                    Err(err) => {
                        let _ = events.send(MinerEvent::Status(format!(
                            "Could not start GPU worker {gpu_index}: {err}. Continuing with the workers that started successfully."
                        )));
                    }
                }
            }
        }
        if joins.is_empty() {
            let message = "No CPU/GPU mining worker could be started. Reduce manual worker/work-item overrides or inspect system, driver, memory, and thread limits.";
            let _ = events.send(MinerEvent::Status(message.to_string()));
            return Err(permanent_miner_plan_error(message));
        }
        let _ = events.send(MinerEvent::Started { threads, duty, target_height });
        drop(found_tx);

        let mut last_tick = Instant::now();
        let mut last_network_check = Instant::now();
        let mut last_template_check = Instant::now();
        let mut found_block = None;
        while !stop.load(Ordering::Relaxed) && !round_stop.load(Ordering::Relaxed) {
            match found_rx.recv_timeout(Duration::from_millis(250)) {
                Ok(block) => {
                    found_block = Some(block);
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if last_template_check.elapsed() >= Duration::from_secs(4) {
                if let Ok(current) = load_or_init_chain(&settings) {
                    if current.tip_hash() != base_chain.tip_hash() {
                        round_stop.store(true, Ordering::Relaxed);
                        break;
                    }
                }
                last_template_check = Instant::now();
            }
            if last_network_check.elapsed() >= Duration::from_secs(5) {
                if let Some(reason) = p2p::hf113_live_tip_pause_reason(&settings, base_chain.height(), base_chain.tip_hash(), 520) {
                    let _ = events.send(MinerEvent::Status(format!("Mining candidate paused by local parent validation: {reason}. Rebuilding from the active validated chain.")));
                    round_stop.store(true, Ordering::Relaxed);
                    break;
                }
                if let Ok(current) = load_or_init_chain(&settings) {
                    if current.tip_hash() != base_chain.tip_hash() {
                        round_stop.store(true, Ordering::Relaxed);
                        break;
                    }
                }
                last_network_check = Instant::now();
            }
            if last_tick.elapsed() >= Duration::from_secs(1) {
                let elapsed = last_tick.elapsed().as_secs_f64().max(0.001);
                let delta = hash_counter.swap(0, Ordering::Relaxed);
                *cpu_session_total = (*cpu_session_total).saturating_add(delta);
                let _ = events.send(MinerEvent::Hashrate { hps: delta as f64 / elapsed, total_hashes: *cpu_session_total, threads, duty, target_height });
                if gpu_enabled {
                    // Per-device GPU workers now report their own measured rates.
                    // Drain the aggregate counter so it cannot overwrite the faster
                    // per-device telemetry with a stale/low controller estimate.
                    let _ = gpu_hash_counter.swap(0, Ordering::Relaxed);
                }
                last_tick = Instant::now();
            }
        }

        round_stop.store(true, Ordering::Relaxed);
        joins.join_all();
        found_block = hf131_finish_round_candidate(
            found_block, &found_rx, stop.load(Ordering::Relaxed),
        );
        let delta = hash_counter.swap(0, Ordering::Relaxed);
        *cpu_session_total = (*cpu_session_total).saturating_add(delta);
        if delta > 0 {
            let elapsed = last_tick.elapsed().as_secs_f64().max(0.001);
            let _ = events.send(MinerEvent::Hashrate { hps: delta as f64 / elapsed, total_hashes: *cpu_session_total, threads, duty, target_height });
        }
        if gpu_enabled {
            let _ = gpu_hash_counter.swap(0, Ordering::Relaxed);
        }

        if stop.load(Ordering::Relaxed) { break; }
        if let Some(block) = found_block {
            let candidate_parent_hash = block.header.prev_block_hash;
            let candidate_parent_height = target_height.saturating_sub(1);
            {
                if let Err(err) = p2p::mining_parent_submit_guard(&settings, candidate_parent_height, candidate_parent_hash) {
                    let _ = events.send(MinerEvent::Status(format!("Block discarded before submit by the local parent submit guard: {err:#}")));
                    continue;
                }
            }
            let mut chain = load_or_init_chain(&settings)?;
            if stop.load(Ordering::Relaxed) { break; }
            if chain.height() != candidate_parent_height || chain.tip_hash() != candidate_parent_hash {
                let _ = events.send(MinerEvent::Status("Tip changed while mining; candidate discarded before submit.".to_string()));
                continue;
            }
            let reward_atoms = block.transactions.first()
                .map(|tx| tx.outputs.iter().map(|out| out.value.atoms()).sum::<u64>())
                .unwrap_or(0);
            let txs = block.transactions.len();
            let relay_block = block.clone();
            let hash = connect_block_persist_atomic(&settings, &mut chain, block)?;
            let height = chain.height();
            if settings.p2p.enabled {
                match p2p::queue_mined_block_relay(&settings, &relay_block, height) {
                    Ok(report) if report.delivered() => {
                        let _ = events.send(MinerEvent::Status(format!(
                            "Block delivery acknowledged: {}",
                            report.summary()
                        )));
                    }
                    Ok(report) => {
                        let _ = events.send(MinerEvent::Status(format!(
                            "Block is valid and durable but awaits peer acknowledgement; automatic retry active: {}",
                            report.summary()
                        )));
                    }
                    Err(err) => {
                        let _ = events.send(MinerEvent::Status(format!(
                            "Block accepted locally; relay queue warning: {err:#}; inspect block-relay-status"
                        )));
                    }
                }
            }
            let jin_reward_units = block_jin_fee_units(&settings, &relay_block);
            let reward = format!("{} QUB + {} JIN", Amount::from_atoms(reward_atoms)?, format_jin_amount(jin_reward_units));
            let active_chain = load_or_init_chain(&settings)?;
            let active_hash_at_height = active_chain.blocks.get(height as usize).map(|block| block.block_hash());
            if active_hash_at_height == Some(hash) {
                let _ = events.send(MinerEvent::BlockFound { height, hash: hash.to_string(), txs, reward, mode: "solo".to_string() });
            } else {
                let winner_hash = active_hash_at_height
                    .map(|h| h.to_string())
                    .unwrap_or_else(|| active_chain.tip_hash().to_string());
                let _ = events.send(MinerEvent::BlockStale { height, hash: hash.to_string(), winner_hash });
            }
        } else {
            let _ = events.send(MinerEvent::Status("Mining latest chain tip...".to_string()));
        }
    }
    Ok(())
}

// HF124/v1.8.1 removed the legacy GUI-only target-spacing jitter and
// last-winner cooldown. Canonical-parent/version/target guards remain active;
// proof-of-work is no longer delayed by local fairness sleeps.

fn hf124_solo_block_from_parts(
    parts: &CandidateBlockParts,
    miner: &Address,
    extra_nonce: u64,
) -> Result<Block> {
    let coinbase = create_coinbase(parts.height, parts.reward_atoms, miner, extra_nonce)?;
    Ok(block_from_candidate_parts(parts, coinbase))
}

fn hf128_pool_block_from_parts(
    parts: &CandidateBlockParts,
    outputs: &[TxOut],
    pool_id: Hash256,
    extra_nonce: u64,
    mode: PoolCandidateMode,
) -> Block {
    let coinbase = create_pool_candidate_coinbase(parts, outputs, pool_id, extra_nonce, mode);
    block_from_candidate_parts(parts, coinbase)
}

const HF128_GPU_TUNE_SAMPLES_PER_BATCH: u8 = 3;

fn gpu_tuned_batch_cache() -> &'static Mutex<HashMap<String, usize>> {
    static CACHE: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

struct GpuBatchTuner {
    device: String,
    cache_result: bool,
    candidates: Vec<usize>,
    index: usize,
    warmup_pending: bool,
    samples: u8,
    sample_hashes: u64,
    sample_secs: f64,
    best_batch: usize,
    best_hps: f64,
}

impl GpuBatchTuner {
    fn new(device: &str, gpu_percent: u8, work_items_override: usize) -> (Self, bool) {
        if work_items_override == 0 {
            if let Ok(cache) = gpu_tuned_batch_cache().lock() {
                if let Some(batch) = cache.get(device).copied() {
                    return (
                        Self {
                            device: device.to_string(),
                            cache_result: true,
                            candidates: Vec::new(),
                            index: 0,
                            warmup_pending: false,
                            samples: 0,
                            sample_hashes: 0,
                            sample_secs: 0.0,
                            best_batch: batch,
                            best_hps: 0.0,
                        },
                        true,
                    );
                }
            }
        }
        let mut candidates = gpu_miner::tuning_work_item_candidates(
            gpu_percent,
            work_items_override,
        );
        if candidates.is_empty() {
            candidates.push(gpu_miner::initial_work_items(
                gpu_percent,
                work_items_override,
            ));
        }
        let best_batch = gpu_miner::interruptible_work_items(candidates[0]);
        (
            Self {
                device: device.to_string(),
                cache_result: work_items_override == 0,
                candidates,
                index: 0,
                warmup_pending: true,
                samples: 0,
                sample_hashes: 0,
                sample_secs: 0.0,
                best_batch,
                best_hps: 0.0,
            },
            false,
        )
    }

    fn preferred_batch(&self) -> usize {
        self.candidates
            .get(self.index)
            .copied()
            .map(gpu_miner::interruptible_work_items)
            .unwrap_or(self.best_batch)
    }

    fn observe(
        &mut self,
        batch: usize,
        hashes: u64,
        elapsed_secs: f64,
        nonce_range_capped: bool,
    ) -> Option<(usize, f64)> {
        if self.candidates.is_empty() || nonce_range_capped || hashes == 0 {
            return None;
        }
        if self.warmup_pending {
            self.warmup_pending = false;
            return None;
        }
        self.samples = self.samples.saturating_add(1);
        self.sample_hashes = self.sample_hashes.saturating_add(hashes);
        self.sample_secs += elapsed_secs.max(0.000_001);
        if self.samples < HF128_GPU_TUNE_SAMPLES_PER_BATCH {
            return None;
        }

        let hps = self.sample_hashes as f64 / self.sample_secs.max(0.000_001);
        if hps > self.best_hps {
            self.best_hps = hps;
            self.best_batch = batch;
        }
        self.index = self.index.saturating_add(1);
        self.warmup_pending = true;
        self.samples = 0;
        self.sample_hashes = 0;
        self.sample_secs = 0.0;

        if self.index >= self.candidates.len() {
            self.candidates.clear();
            if self.cache_result {
                if let Ok(mut cache) = gpu_tuned_batch_cache().lock() {
                    cache.insert(self.device.clone(), self.best_batch);
                }
            }
            return Some((self.best_batch, self.best_hps));
        }
        None
    }
}

fn gpu_interruptible_duty_sleep(
    gpu_percent: u8,
    work_elapsed: Duration,
    stop: &AtomicBool,
    round_stop: &AtomicBool,
) {
    let percent = gpu_percent.clamp(1, 100);
    if percent >= 100 {
        return;
    }
    let sleep_secs = work_elapsed.as_secs_f64()
        * ((100.0 - percent as f64) / percent as f64);
    let deadline = Instant::now() + Duration::from_secs_f64(sleep_secs.max(0.0));
    while Instant::now() < deadline
        && !stop.load(Ordering::Relaxed)
        && !round_stop.load(Ordering::Relaxed)
    {
        let left = deadline.saturating_duration_since(Instant::now());
        thread::sleep(left.min(Duration::from_millis(10)));
    }
}

type GpuSessionTotals = Arc<Mutex<HashMap<String, u64>>>;

fn gpu_session_total(totals: &GpuSessionTotals, device: &str) -> u64 {
    totals
        .lock()
        .ok()
        .and_then(|map| map.get(device).copied())
        .unwrap_or(0)
}

fn add_gpu_session_hashes(totals: &GpuSessionTotals, device: &str, hashes: u64) -> u64 {
    let Ok(mut map) = totals.lock() else {
        return hashes;
    };
    let total = map.entry(device.to_string()).or_insert(0);
    *total = total.saturating_add(hashes);
    *total
}

struct GpuWorkerExitGuard {
    device: String,
    events: mpsc::Sender<MinerEvent>,
}

impl Drop for GpuWorkerExitGuard {
    fn drop(&mut self) {
        let _ = self.events.send(MinerEvent::GpuStopped {
            device: self.device.clone(),
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn gpu_mine_worker(
    candidate_parts: Arc<CandidateBlockParts>,
    miner: Address,
    gpu_percent: u8,
    gpu_work_items_override: usize,
    gpu_selector: String,
    gpu_index: usize,
    target_height: u32,
    hash_counter: Arc<AtomicU64>,
    session_totals: GpuSessionTotals,
    found_tx: mpsc::Sender<Block>,
    events: mpsc::Sender<MinerEvent>,
    stop: Arc<AtomicBool>,
    round_stop: Arc<AtomicBool>,
) {
    let mut backend = match gpu_miner::OpenClGpuMiner::new_for_selector(&gpu_selector) {
        Ok(backend) => backend,
        Err(err) => {
            let _ = events.send(MinerEvent::GpuStatus(format!("OpenCL GPU unavailable for selector {}. CPU mining continues. {err:#}", if gpu_selector.trim().is_empty() { gpu_miner::GPU_DEVICE_ALL } else { gpu_selector.trim() })));
            return;
        }
    };

    let device = backend.device_name().to_string();
    let workers = gpu_miner::initial_work_items(gpu_percent, gpu_work_items_override);
    let _ = events.send(MinerEvent::GpuStarted { device: device.clone(), workers, power: gpu_percent, target_height });
    let _exit_guard = GpuWorkerExitGuard {
        device: device.clone(),
        events: events.clone(),
    };

    let mut extra_nonce = 9_000_000_000u64.saturating_add((gpu_index as u64).saturating_mul(100_000_000));
    let mut last_report = Instant::now();
    let mut last_report_total = gpu_session_total(&session_totals, &device);
    let (mut tuner, reused_tuning) =
        GpuBatchTuner::new(&device, gpu_percent, gpu_work_items_override);
    if reused_tuning {
        let _ = events.send(MinerEvent::GpuStatus(format!(
            "GPU reused the session-tuned {} work-item batch on {}.",
            tuner.preferred_batch(),
            device
        )));
    }
    while !stop.load(Ordering::Relaxed) && !round_stop.load(Ordering::Relaxed) {
        let mut block = match hf124_solo_block_from_parts(&candidate_parts, &miner, extra_nonce) {
            Ok(block) => block,
            Err(err) => {
                let _ = events.send(MinerEvent::GpuStatus(format!("GPU candidate build failed; CPU mining continues. {err:#}")));
                return;
            }
        };

        let serialized = block.header.serialize();
        if serialized.len() != 80 {
            let _ = events.send(MinerEvent::GpuStatus("GPU candidate header had unexpected size; CPU mining continues.".to_string()));
            return;
        }
        let mut prefix = [0u8; 76];
        prefix.copy_from_slice(&serialized[..76]);
        let target = match target_from_compact(block.header.bits) {
            Ok(target) => target,
            Err(err) => {
                let _ = events.send(MinerEvent::GpuStatus(format!("GPU target decode failed; CPU mining continues. {err:#}")));
                return;
            }
        };

        let mut start_nonce = 0u64;
        while start_nonce <= u32::MAX as u64 && !stop.load(Ordering::Relaxed) && !round_stop.load(Ordering::Relaxed) {
            let remaining = (u32::MAX as u64 + 1).saturating_sub(start_nonce);
            let dispatch_batch = tuner.preferred_batch();
            let batch = dispatch_batch.min(remaining as usize).max(1);
            let nonce_range_capped = batch < dispatch_batch;
            let scan_started = Instant::now();
            match backend.scan_nonce_range(&prefix, &target, start_nonce, batch) {
                Ok(scan) => {
                    let scan_duration = scan_started.elapsed();
                    let scan_elapsed = scan_duration.as_secs_f64().max(0.000_001);
                    if let Some((best_batch, best_hps)) = tuner.observe(
                        batch,
                        scan.hashes,
                        scan_elapsed,
                        nonce_range_capped,
                    ) {
                        let _ = events.send(MinerEvent::GpuStatus(format!(
                            "GPU stable auto-tune selected {} work items on {} from {} measured sample(s) per candidate (observed {}).",
                            best_batch,
                            device,
                            HF128_GPU_TUNE_SAMPLES_PER_BATCH,
                            format_hps(best_hps)
                        )));
                    }
                    hash_counter.fetch_add(scan.hashes, Ordering::Relaxed);
                    let session_total =
                        add_gpu_session_hashes(&session_totals, &device, scan.hashes);
                    if let Some(nonce) = scan.nonce {
                        block.header.nonce = nonce;
                        match verify_header_pow(&block.header) {
                            Ok(true) => {
                                round_stop.store(true, Ordering::Relaxed);
                                let _ = found_tx.send(block);
                                return;
                            }
                            Ok(false) => {
                                let _ = events.send(MinerEvent::GpuStatus("GPU candidate failed CPU PoW verification and was ignored.".to_string()));
                            }
                            Err(err) => {
                                let _ = events.send(MinerEvent::GpuStatus(format!("GPU candidate CPU verification failed: {err:#}")));
                            }
                        }
                    }
                    start_nonce = start_nonce.saturating_add(scan.hashes);
                    gpu_interruptible_duty_sleep(
                        gpu_percent,
                        scan_duration,
                        stop.as_ref(),
                        round_stop.as_ref(),
                    );
                    if scan.hashes > 0
                        && (last_report_total == 0
                            || last_report.elapsed() >= Duration::from_millis(250))
                    {
                        let elapsed = last_report.elapsed().as_secs_f64().max(0.001);
                        let delta = session_total.saturating_sub(last_report_total);
                        last_report_total = session_total;
                        last_report = Instant::now();
                        let _ = events.send(MinerEvent::GpuHashrate {
                            hps: delta as f64 / elapsed,
                            total_hashes: session_total,
                            workers: batch,
                            device: device.clone(),
                            target_height,
                        });
                    }
                }
                Err(err) => {
                    let _ = events.send(MinerEvent::GpuStatus(format!("OpenCL scan failed; CPU mining continues. {err:#}")));
                    return;
                }
            }
        }
        extra_nonce = extra_nonce.wrapping_add(1);
    }
}

#[allow(clippy::too_many_arguments)]
fn mine_worker(
    worker_id: usize,
    threads: usize,
    duty: u8,
    candidate_parts: Arc<CandidateBlockParts>,
    miner: Address,
    hash_counter: Arc<AtomicU64>,
    found_tx: mpsc::Sender<Block>,
    events: mpsc::Sender<MinerEvent>,
    stop: Arc<AtomicBool>,
    round_stop: Arc<AtomicBool>,
) {
    let mut extra_nonce = worker_id as u64;
    let step = threads.max(1) as u64;
    let batch_size = 8_192u64;

    while !stop.load(Ordering::Relaxed) && !round_stop.load(Ordering::Relaxed) {
        let mut block = match hf124_solo_block_from_parts(&candidate_parts, &miner, extra_nonce) {
            Ok(block) => block,
            Err(err) => {
                round_stop.store(true, Ordering::Relaxed);
                let _ = events.send(MinerEvent::Status(format!("Candidate rebuild warning: {err:#}")));
                return;
            }
        };
        let target = match target_from_compact(block.header.bits) {
            Ok(target) => target,
            Err(err) => {
                round_stop.store(true, Ordering::Relaxed);
                let _ = events.send(MinerEvent::Status(format!("PoW target decode warning: {err:#}")));
                return;
            }
        };
        let mut header_bytes = match header_bytes_for_mining(&block.header) {
            Ok(bytes) => bytes,
            Err(err) => {
                round_stop.store(true, Ordering::Relaxed);
                let _ = events.send(MinerEvent::Status(format!("Header serialization warning: {err:#}")));
                return;
            }
        };
        let mut nonce = 0u32;
        let mut batch_hashes = 0u64;
        let mut batch_start = Instant::now();
        loop {
            if stop.load(Ordering::Relaxed) || round_stop.load(Ordering::Relaxed) {
                if batch_hashes > 0 { hash_counter.fetch_add(batch_hashes, Ordering::Relaxed); }
                return;
            }
            header_bytes[76..80].copy_from_slice(&nonce.to_le_bytes());
            if mining_header_meets_target(&header_bytes, &target) {
                block.header.nonce = nonce;
                match verify_header_pow(&block.header) {
                    Ok(true) => {
                        hash_counter.fetch_add(batch_hashes.saturating_add(1), Ordering::Relaxed);
                        round_stop.store(true, Ordering::Relaxed);
                        let _ = found_tx.send(block);
                        return;
                    }
                    Ok(false) => {
                        let _ = events.send(MinerEvent::Status("Fast PoW hit failed consensus recheck and was ignored.".to_string()));
                    }
                    Err(err) => {
                        round_stop.store(true, Ordering::Relaxed);
                        let _ = events.send(MinerEvent::Status(format!("PoW verification warning: {err:#}")));
                        return;
                    }
                }
            }
            batch_hashes += 1;
            if batch_hashes >= batch_size {
                hash_counter.fetch_add(batch_hashes, Ordering::Relaxed);
                batch_hashes = 0;
                throttle_batch(
                    duty,
                    batch_start.elapsed(),
                    stop.as_ref(),
                    round_stop.as_ref(),
                );
                batch_start = Instant::now();
            }
            if nonce == u32::MAX { break; }
            nonce = nonce.wrapping_add(1);
        }
        if batch_hashes > 0 { hash_counter.fetch_add(batch_hashes, Ordering::Relaxed); }
        extra_nonce = extra_nonce.wrapping_add(step);
    }
}


#[allow(clippy::too_many_arguments)]
fn gpu_pool_mine_worker(
    candidate_parts: Arc<CandidateBlockParts>,
    pool_outputs: Arc<Vec<TxOut>>,
    pool_id: Hash256,
    pool_mode: PoolCandidateMode,
    gpu_percent: u8,
    gpu_work_items_override: usize,
    gpu_selector: String,
    gpu_index: usize,
    target_height: u32,
    hash_counter: Arc<AtomicU64>,
    session_totals: GpuSessionTotals,
    found_tx: mpsc::Sender<Block>,
    events: mpsc::Sender<MinerEvent>,
    stop: Arc<AtomicBool>,
    round_stop: Arc<AtomicBool>,
) {
    let mut backend = match gpu_miner::OpenClGpuMiner::new_for_selector(&gpu_selector) {
        Ok(backend) => backend,
        Err(err) => {
            let _ = events.send(MinerEvent::GpuStatus(format!("OpenCL GPU unavailable for pool mining selector {}. CPU pool mining continues. {err:#}", if gpu_selector.trim().is_empty() { gpu_miner::GPU_DEVICE_ALL } else { gpu_selector.trim() })));
            return;
        }
    };

    let device = backend.device_name().to_string();
    let workers = gpu_miner::initial_work_items(gpu_percent, gpu_work_items_override);
    let _ = events.send(MinerEvent::GpuStarted { device: device.clone(), workers, power: gpu_percent, target_height });
    let _exit_guard = GpuWorkerExitGuard {
        device: device.clone(),
        events: events.clone(),
    };

    let mut extra_nonce = 12_000_000_000u64.saturating_add((gpu_index as u64).saturating_mul(100_000_000));
    let mut last_report = Instant::now();
    let mut last_report_total = gpu_session_total(&session_totals, &device);
    let (mut tuner, reused_tuning) =
        GpuBatchTuner::new(&device, gpu_percent, gpu_work_items_override);
    if reused_tuning {
        let _ = events.send(MinerEvent::GpuStatus(format!(
            "GPU reused the session-tuned {} work-item batch on {}.",
            tuner.preferred_batch(),
            device
        )));
    }
    while !stop.load(Ordering::Relaxed) && !round_stop.load(Ordering::Relaxed) {
        let mut block = hf128_pool_block_from_parts(
            &candidate_parts,
            pool_outputs.as_slice(),
            pool_id,
            extra_nonce,
            pool_mode,
        );

        let serialized = block.header.serialize();
        if serialized.len() != 80 {
            let _ = events.send(MinerEvent::GpuStatus("GPU pool candidate header had unexpected size; CPU pool mining continues.".to_string()));
            return;
        }
        let mut prefix = [0u8; 76];
        prefix.copy_from_slice(&serialized[..76]);
        let target = match target_from_compact(block.header.bits) {
            Ok(target) => target,
            Err(err) => {
                let _ = events.send(MinerEvent::GpuStatus(format!("GPU pool target decode failed; CPU pool mining continues. {err:#}")));
                return;
            }
        };

        let mut start_nonce = 0u64;
        while start_nonce <= u32::MAX as u64 && !stop.load(Ordering::Relaxed) && !round_stop.load(Ordering::Relaxed) {
            let remaining = (u32::MAX as u64 + 1).saturating_sub(start_nonce);
            let dispatch_batch = tuner.preferred_batch();
            let batch = dispatch_batch.min(remaining as usize).max(1);
            let nonce_range_capped = batch < dispatch_batch;
            let scan_started = Instant::now();
            match backend.scan_nonce_range(&prefix, &target, start_nonce, batch) {
                Ok(scan) => {
                    let scan_duration = scan_started.elapsed();
                    let scan_elapsed = scan_duration.as_secs_f64().max(0.000_001);
                    if let Some((best_batch, best_hps)) = tuner.observe(
                        batch,
                        scan.hashes,
                        scan_elapsed,
                        nonce_range_capped,
                    ) {
                        let _ = events.send(MinerEvent::GpuStatus(format!(
                            "GPU stable auto-tune selected {} work items on {} from {} measured sample(s) per candidate (observed {}).",
                            best_batch,
                            device,
                            HF128_GPU_TUNE_SAMPLES_PER_BATCH,
                            format_hps(best_hps)
                        )));
                    }
                    hash_counter.fetch_add(scan.hashes, Ordering::Relaxed);
                    let session_total =
                        add_gpu_session_hashes(&session_totals, &device, scan.hashes);
                    if let Some(nonce) = scan.nonce {
                        block.header.nonce = nonce;
                        match verify_header_pow(&block.header) {
                            Ok(true) => {
                                round_stop.store(true, Ordering::Relaxed);
                                let _ = found_tx.send(block);
                                return;
                            }
                            Ok(false) => {
                                let _ = events.send(MinerEvent::GpuStatus("GPU pool candidate failed CPU PoW verification and was ignored.".to_string()));
                            }
                            Err(err) => {
                                let _ = events.send(MinerEvent::GpuStatus(format!("GPU pool candidate CPU verification failed: {err:#}")));
                            }
                        }
                    }
                    start_nonce = start_nonce.saturating_add(scan.hashes);
                    gpu_interruptible_duty_sleep(
                        gpu_percent,
                        scan_duration,
                        stop.as_ref(),
                        round_stop.as_ref(),
                    );
                    if scan.hashes > 0
                        && (last_report_total == 0
                            || last_report.elapsed() >= Duration::from_millis(250))
                    {
                        let elapsed = last_report.elapsed().as_secs_f64().max(0.001);
                        let delta = session_total.saturating_sub(last_report_total);
                        last_report_total = session_total;
                        last_report = Instant::now();
                        let _ = events.send(MinerEvent::GpuHashrate {
                            hps: delta as f64 / elapsed,
                            total_hashes: session_total,
                            workers: batch,
                            device: device.clone(),
                            target_height,
                        });
                    }
                }
                Err(err) => {
                    let _ = events.send(MinerEvent::GpuStatus(format!("OpenCL pool scan failed; CPU pool mining continues. {err:#}")));
                    return;
                }
            }
        }
        extra_nonce = extra_nonce.wrapping_add(1);
    }
}

fn pool_mine_worker(
    worker_id: usize,
    threads: usize,
    duty: u8,
    candidate_parts: Arc<CandidateBlockParts>,
    pool_outputs: Arc<Vec<TxOut>>,
    pool_id: Hash256,
    pool_mode: PoolCandidateMode,
    hash_counter: Arc<AtomicU64>,
    found_tx: mpsc::Sender<Block>,
    events: mpsc::Sender<MinerEvent>,
    stop: Arc<AtomicBool>,
    round_stop: Arc<AtomicBool>,
) {
    let mut extra_nonce = worker_id as u64;
    let step = threads.max(1) as u64;
    let batch_size = 8_192u64;

    while !stop.load(Ordering::Relaxed) && !round_stop.load(Ordering::Relaxed) {
        let mut block = hf128_pool_block_from_parts(
            &candidate_parts,
            pool_outputs.as_slice(),
            pool_id,
            extra_nonce,
            pool_mode,
        );
        let target = match target_from_compact(block.header.bits) {
            Ok(target) => target,
            Err(err) => {
                round_stop.store(true, Ordering::Relaxed);
                let _ = events.send(MinerEvent::Status(format!("Pool PoW target decode warning: {err:#}")));
                return;
            }
        };
        let mut header_bytes = match header_bytes_for_mining(&block.header) {
            Ok(bytes) => bytes,
            Err(err) => {
                round_stop.store(true, Ordering::Relaxed);
                let _ = events.send(MinerEvent::Status(format!("Pool header serialization warning: {err:#}")));
                return;
            }
        };
        let mut nonce = 0u32;
        let mut batch_hashes = 0u64;
        let mut batch_start = Instant::now();
        loop {
            if stop.load(Ordering::Relaxed) || round_stop.load(Ordering::Relaxed) {
                if batch_hashes > 0 { hash_counter.fetch_add(batch_hashes, Ordering::Relaxed); }
                return;
            }
            header_bytes[76..80].copy_from_slice(&nonce.to_le_bytes());
            if mining_header_meets_target(&header_bytes, &target) {
                block.header.nonce = nonce;
                match verify_header_pow(&block.header) {
                    Ok(true) => {
                        hash_counter.fetch_add(batch_hashes.saturating_add(1), Ordering::Relaxed);
                        round_stop.store(true, Ordering::Relaxed);
                        let _ = found_tx.send(block);
                        return;
                    }
                    Ok(false) => {
                        let _ = events.send(MinerEvent::Status("Fast pool PoW hit failed consensus recheck and was ignored.".to_string()));
                    }
                    Err(err) => {
                        round_stop.store(true, Ordering::Relaxed);
                        let _ = events.send(MinerEvent::Status(format!("Pool PoW verification warning: {err:#}")));
                        return;
                    }
                }
            }
            batch_hashes += 1;
            if batch_hashes >= batch_size {
                hash_counter.fetch_add(batch_hashes, Ordering::Relaxed);
                batch_hashes = 0;
                throttle_batch(
                    duty,
                    batch_start.elapsed(),
                    stop.as_ref(),
                    round_stop.as_ref(),
                );
                batch_start = Instant::now();
            }
            if nonce == u32::MAX { break; }
            nonce = nonce.wrapping_add(1);
        }
        if batch_hashes > 0 { hash_counter.fetch_add(batch_hashes, Ordering::Relaxed); }
        extra_nonce = extra_nonce.wrapping_add(step);
    }
}

fn header_bytes_for_mining(header: &BlockHeader) -> Result<[u8; 80]> {
    let serialized = header.serialize();
    if serialized.len() != 80 { anyhow::bail!("mining header must serialize to 80 bytes, got {}", serialized.len()); }
    let mut out = [0u8; 80];
    out.copy_from_slice(&serialized);
    Ok(out)
}

fn mining_header_meets_target(header: &[u8; 80], target: &[u8; 32]) -> bool {
    let first = Sha256::digest(header);
    let second = Sha256::digest(first);
    let mut hash_for_compare = [0u8; 32];
    hash_for_compare.copy_from_slice(&second);
    hash_for_compare.reverse();
    hash_for_compare.as_slice() <= target.as_slice()
}

fn benchmark_hashing(config_path: &str, payout: &str, seconds: u64) -> Result<(f64, f64)> {
    let settings = load_gui_settings(config_path)?;
    let chain = load_or_init_chain(&settings)?;
    let miner = Address::parse_with_prefix(payout, &settings.network.address_prefix)?;
    let mut block = build_candidate_block(&chain, &settings, &miner, 0)?;
    let pow_target = target_from_compact(block.header.bits)?;
    let target = Duration::from_secs(seconds.max(1));
    let started = Instant::now();
    let mut hashes = 0u64;
    let mut extra_nonce = 0u64;
    while started.elapsed() < target {
        let mut header_bytes = header_bytes_for_mining(&block.header)?;
        for nonce in 0..=u32::MAX {
            header_bytes[76..80].copy_from_slice(&nonce.to_le_bytes());
            std::hint::black_box(mining_header_meets_target(&header_bytes, &pow_target));
            hashes = hashes.saturating_add(1);
            if hashes % 65_536 == 0 && started.elapsed() >= target { break; }
        }
        extra_nonce = extra_nonce.wrapping_add(1);
        block = build_candidate_block(&chain, &settings, &miner, extra_nonce)?;
    }
    let elapsed = started.elapsed().as_secs_f64().max(0.001);
    Ok((hashes as f64 / elapsed, elapsed))
}

fn logical_cpus() -> usize {
    thread::available_parallelism().map(|n| n.get()).unwrap_or(1).max(1)
}

fn resource_plan(
    logical_cpus: usize,
    cpu_percent: u8,
    worker_override: usize,
) -> (usize, u8) {
    if worker_override > 0 {
        return (worker_override, cpu_percent.clamp(1, 100));
    }
    let cpu_percent_u8 = cpu_percent.clamp(1, 100);
    let cpu_percent = cpu_percent_u8 as f32;
    let logical = logical_cpus.max(1);
    // HF128 restores HF126's proven full-power nonce-lane saturation plan.
    // HF127 accidentally removed the 2x lane branch, halving the user's
    // automatic worker count exactly at 100%. There is no fixed 256-worker
    // ceiling: these are independent nonce lanes and all remain continuous at
    // 100%; lower percentages retain the ordinary logical-CPU capacity plan.
    let worker_capacity = if cpu_percent_u8 >= 100 {
        logical.saturating_mul(2).max(1)
    } else {
        logical
    };
    let desired_capacity = (worker_capacity as f32 * cpu_percent / 100.0).max(0.05);
    let threads = desired_capacity
        .ceil()
        .clamp(1.0, worker_capacity as f32) as usize;
    let duty = ((desired_capacity / threads as f32) * 100.0)
        .round()
        .clamp(1.0, 100.0) as u8;
    (threads.max(1), duty.max(1))
}

fn throttle_batch(
    duty: u8,
    work_elapsed: Duration,
    stop: &AtomicBool,
    round_stop: &AtomicBool,
) {
    if duty >= 100 { return; }
    let duty = duty.max(1) as f64;
    let sleep_secs = work_elapsed.as_secs_f64() * ((100.0 - duty) / duty);
    if sleep_secs > 0.000_5 {
        let deadline = Instant::now() + Duration::from_secs_f64(sleep_secs);
        while Instant::now() < deadline
            && !stop.load(Ordering::Relaxed)
            && !round_stop.load(Ordering::Relaxed)
        {
            let left = deadline.saturating_duration_since(Instant::now());
            thread::sleep(left.min(Duration::from_millis(10)));
        }
    }
}

fn install_optional_font(ctx: &egui::Context) {
    let Some(bytes) = read_asset_bytes(FONT_PATH) else { return; };
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "ubuntu_bold_italic".to_string(),
        Arc::new(egui::FontData::from_owned(bytes)),
    );
    fonts.families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "ubuntu_bold_italic".to_string());
    ctx.set_fonts(fonts);
}

fn load_window_icon() -> Option<egui::IconData> {
    let bytes = read_asset_bytes(LOGO_PATH)?;
    eframe::icon_data::from_png_bytes(&bytes).ok()
}

fn load_logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    load_asset_texture(ctx, LOGO_PATH, "qubit-coin-logo")
}

fn load_asset_texture(ctx: &egui::Context, path: &str, name: &str) -> Option<egui::TextureHandle> {
    let bytes = read_asset_bytes(path)?;
    let image = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let pixels = image.into_raw();
    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
    Some(ctx.load_texture(name, color_image, egui::TextureOptions::LINEAR))
}

fn load_gif_animation(ctx: &egui::Context, path: &str, name: &str) -> Option<AnimatedAsset> {
    let resolved = resolve_app_read_path(path);
    if !resolved.exists() { return None; }
    let file = std::fs::File::open(&resolved).ok()?;
    let reader = std::io::BufReader::new(file);
    let decoder = image::codecs::gif::GifDecoder::new(reader).ok()?;
    let frames = decoder.into_frames().collect_frames().ok()?;
    if frames.is_empty() { return None; }
    let mut textures = Vec::with_capacity(frames.len());
    let mut frame_ms = Vec::with_capacity(frames.len());
    let mut total_ms = 0u64;
    for (idx, frame) in frames.into_iter().enumerate() {
        let (num, den) = frame.delay().numer_denom_ms();
        let delay_ms = if den == 0 { 100 } else { ((num as u64 + den as u64 - 1) / den as u64).clamp(20, 1_000) };
        let image = frame.into_buffer();
        let size = [image.width() as usize, image.height() as usize];
        let pixels = image.into_raw();
        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
        textures.push(ctx.load_texture(format!("{name}-{idx}"), color_image, egui::TextureOptions::LINEAR));
        frame_ms.push(delay_ms);
        total_ms = total_ms.saturating_add(delay_ms);
    }
    Some(AnimatedAsset { frames: textures, frame_ms, total_ms })
}


fn detect_camera_devices() -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        let script = r#"
$items = Get-CimInstance Win32_PnPEntity | Where-Object { $_.Name -match 'camera|webcam|video|capture' } | Select-Object -ExpandProperty Name
if ($items) { $items | ForEach-Object { $_ } }
"#;
        let mut cmd = Command::new("powershell.exe");
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script]);
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                let devices = text.lines()
                    .map(|line| line.trim().to_string())
                    .filter(|line| !line.is_empty())
                    .collect::<Vec<_>>();
                if !devices.is_empty() { return devices; }
            }
        }
    }
    Vec::new()
}

fn open_windows_camera_app() {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmd.exe");
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.args(["/C", "start", "", "microsoft.windows.camera:"]).spawn();
    }
}

fn read_asset_bytes(path: &str) -> Option<Vec<u8>> {
    let direct = PathBuf::from(path);
    if direct.exists() { return std::fs::read(direct).ok(); }
    let base = app_base_dir().join(path);
    if base.exists() { return std::fs::read(base).ok(); }
    let exe = std::env::current_exe().ok()?;
    let beside_exe = exe.parent()?.join(path);
    if beside_exe.exists() { return std::fs::read(beside_exe).ok(); }
    let parent_assets = exe.parent()?.parent()?.join(path);
    if parent_assets.exists() { return std::fs::read(parent_assets).ok(); }
    None
}

fn apply_theme(ctx: &egui::Context, theme: &ThemeChoice) {
    match theme {
        ThemeChoice::Dark => ctx.set_theme(egui::ThemePreference::Dark),
        ThemeChoice::Light => ctx.set_theme(egui::ThemePreference::Light),
        ThemeChoice::System => ctx.set_theme(egui::ThemePreference::System),
    }
}

fn apply_visual_tuning(ctx: &egui::Context) {
    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 7.0);
    style.spacing.interact_size.y = style.spacing.interact_size.y.max(24.0);
    ctx.set_global_style(style);
}

fn peer_identity_label(peer: &PeerUiStatus) -> String {
    if let Some(name) = peer.qns_names.first() { return name.clone(); }
    let candidate = peer.miner_address.trim();
    if candidate.is_empty() {
        if peer.reachable { "Seed node".to_string() } else { "Guest".to_string() }
    } else { shorten_hash(candidate) }
}

fn peer_role_label(peer: &PeerUiStatus) -> String {
    let role = peer.role.trim();
    if role.is_empty() {
        if peer.user_agent.trim().is_empty() { "QUB Core".to_string() } else { peer.user_agent.clone() }
    } else {
        role.to_string()
    }
}

fn peer_status_color(peer: &PeerUiStatus, ui: &egui::Ui) -> egui::Color32 {
    if peer.reachable { egui::Color32::from_rgb(72, 168, 255) }
    else if peer.global_live { egui::Color32::from_rgb(66, 220, 120) }
    else { ui.visuals().weak_text_color() }
}

fn peer_status_text(peer: &PeerUiStatus) -> &'static str {
    if peer.reachable { " direct" }
    else if peer.global_live { " online" }
    else { " offline" }
}

fn peer_activity_text(peer: &PeerUiStatus) -> String {
    if peer.reachable { return format!("{} - direct", peer_role_label(peer)); }
    if peer.global_live { return format!("{} - online, seen {} ago", peer_role_label(peer), format_seen_age(peer.seen_age_secs)); }
    if peer.seen_age_secs.is_some() { return format!("last seen {} ago", format_seen_age(peer.seen_age_secs)); }
    "offline".to_string()
}

fn format_seen_age(age: Option<u64>) -> String {
    let Some(sec) = age else { return "unknown".to_string(); };
    if sec < 60 { format!("{}s", sec) }
    else if sec < 3600 { format!("{}m", sec / 60) }
    else { format!("{}h", sec / 3600) }
}

fn peer_region_key(peer: &PeerUiStatus) -> String {
    if !peer.node_id.trim().is_empty() { peer.node_id.clone() }
    else if !peer.miner_address.trim().is_empty() { peer.miner_address.clone() }
    else if !peer.listen_addr.trim().is_empty() { peer.listen_addr.clone() }
    else if !peer.observed_addr.trim().is_empty() { peer.observed_addr.clone() }
    else { peer.addr.clone() }
}

fn stable_hash64(input: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in input.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn privacy_region_position(key: &str, idx: usize, rect: egui::Rect, t: f32, local: bool) -> egui::Pos2 {
    // Coarse world buckets. This is intentionally privacy-preserving: it is not
    // IP geolocation and it must never be used as exact location evidence.
    const REGIONS: &[(f32, f32)] = &[
        (-100.0, 42.0), // North America
        (-62.0, -16.0), // South America
        (12.0, 50.0),   // Europe
        (22.0, 4.0),    // Africa
        (47.0, 28.0),   // Middle East
        (102.0, 34.0),  // Asia
        (136.0, -25.0), // Oceania
    ];
    let h = stable_hash64(key);
    let region = if local { REGIONS[(h as usize + 2) % REGIONS.len()] } else { REGIONS[(h as usize) % REGIONS.len()] };
    let jitter_lon = (((h >> 8) & 0xff) as f32 / 255.0 - 0.5) * 34.0;
    let jitter_lat = (((h >> 16) & 0xff) as f32 / 255.0 - 0.5) * 18.0;
    let drift_x = (t * 0.45 + idx as f32 * 1.37).sin() * 3.0;
    let drift_y = (t * 0.39 + idx as f32 * 0.91).cos() * 2.0;
    geo_project(rect, region.0 + jitter_lon, region.1 + jitter_lat) + egui::vec2(drift_x, drift_y)
}

fn geo_project(rect: egui::Rect, lon: f32, lat: f32) -> egui::Pos2 {
    let x = rect.left() + ((lon + 180.0) / 360.0).clamp(0.0, 1.0) * rect.width();
    let y = rect.top() + ((90.0 - lat) / 180.0).clamp(0.0, 1.0) * rect.height();
    egui::pos2(x, y)
}

fn draw_privacy_world_map(painter: &egui::Painter, rect: egui::Rect, dark: bool) {
    let ocean = if dark { egui::Color32::from_rgba_unmultiplied(20, 37, 55, 180) } else { egui::Color32::from_rgba_unmultiplied(210, 229, 244, 160) };
    let grid = if dark { egui::Color32::from_rgba_unmultiplied(90, 120, 150, 55) } else { egui::Color32::from_rgba_unmultiplied(80, 120, 150, 55) };
    let land = if dark { egui::Color32::from_rgba_unmultiplied(75, 92, 86, 120) } else { egui::Color32::from_rgba_unmultiplied(120, 155, 132, 115) };
    painter.rect_filled(rect, 10, ocean);
    for i in 1..6 {
        let x = rect.left() + rect.width() * i as f32 / 6.0;
        painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], egui::Stroke::new(0.6, grid));
    }
    for i in 1..4 {
        let y = rect.top() + rect.height() * i as f32 / 4.0;
        painter.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], egui::Stroke::new(0.6, grid));
    }
    // Stylized continent blobs, deliberately approximate.
    for (lon, lat, radius) in [
        (-105.0, 46.0, 34.0), (-76.0, 16.0, 18.0), (-60.0, -18.0, 24.0),
        (12.0, 48.0, 16.0), (22.0, 2.0, 28.0), (66.0, 35.0, 24.0),
        (105.0, 35.0, 34.0), (138.0, -25.0, 18.0),
    ] {
        let pos = geo_project(rect, lon, lat);
        painter.circle_filled(pos, radius, land);
    }
    painter.rect_stroke(rect, 10, egui::Stroke::new(1.0, grid), egui::StrokeKind::Inside);
}

fn draw_legend_dot(painter: &egui::Painter, pos: egui::Pos2, color: egui::Color32, label: &str, text: egui::Color32) {
    painter.circle_filled(pos, 4.0, color);
    painter.text(pos + egui::vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(11.0), text);
}

fn is_local_block(block: &SnapshotBlock, local_payout: &str) -> bool {
    if block.pool_block { return false; }
    block.local || (!local_payout.trim().is_empty() && block.miner_address.trim() == local_payout.trim())
}

fn block_miner_label(block: &SnapshotBlock, local_payout: &str) -> String {
    if block.pool_block {
        if !block.pool_name.trim().is_empty() { return block.pool_name.clone(); }
        if !block.pool_id.trim().is_empty() { return format!("pool {}", shorten_hash(&block.pool_id)); }
        return "pool".to_string();
    }
    if is_local_block(block, local_payout) { "you".to_string() }
    else if let Some(name) = block.miner_qns.first() { name.clone() }
    else if block.miner_address.trim().is_empty() || block.miner_address == "Guest" { "Guest".to_string() }
    else { shorten_hash(&block.miner_address) }
}

fn split_bootnodes(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|p| p.trim().trim_start_matches("tcp://").to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

fn write_wizard_config(profile: &SetupProfile, _bootnodes: &str, _advertise_addr: &str, _listen_for_peers: bool, _seed_node_mode: bool) -> Result<String> {
    let template = resolve_app_read_path(profile.template_config());
    let mut settings = Settings::load_from_path(&template)?;
    settings.p2p.enabled = true;

    // Normal users never type bootnodes or public IPs.
    // - regtest-lan: automatic UDP LAN discovery fills peers.json.
    // - testnet/mainnet: official DNS seed domains are shipped in config and reinforced in p2p::release_bootnodes().
    if matches!(profile, SetupProfile::RegtestLan) {
        settings.p2p.bootnodes.clear();
    }
    settings.p2p.advertise_addr.clear();
    let port = settings.network.default_port;
    settings.p2p.bind = format!("0.0.0.0:{port}");
    settings.mining.enabled = false;
    settings.mining.miner_address.clear();
    let rel_path = profile.generated_config().to_string();
    let path = app_write_path(&rel_path);
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    std::fs::write(&path, toml::to_string_pretty(&settings)?)?;
    Ok(rel_path)
}

fn shorten_hash(hash: &str) -> String {
    if hash.len() <= 18 { return hash.to_string(); }
    format!("{}...{}", &hash[..10], &hash[hash.len() - 8..])
}

fn ui_recent_block_cell(ui: &mut egui::Ui, text: impl Into<String>, pending_finality: bool, monospace: bool, hover: &str) {
    let mut rich = egui::RichText::new(text.into());
    if monospace { rich = rich.monospace(); }
    if pending_finality {
        rich = rich.color(egui::Color32::from_rgb(236, 190, 78)).italics().weak();
    }
    let response = ui.label(rich);
    if pending_finality { response.on_hover_text(hover); }
}

fn ui_recent_block_miner_cell(ui: &mut egui::Ui, block: &SnapshotBlock, text: impl Into<String>, pending_finality: bool, hover: &str) {
    let text = text.into();
    if block.pool_block {
        let bg = if pending_finality {
            egui::Color32::from_rgb(132, 94, 34)
        } else {
            egui::Color32::from_rgb(36, 104, 188)
        };
        let fg = if pending_finality {
            egui::Color32::from_rgb(255, 224, 132)
        } else {
            egui::Color32::from_rgb(230, 244, 255)
        };
        let mut rich = egui::RichText::new(format!("  {}  ", text))
            .strong()
            .color(fg)
            .background_color(bg);
        if pending_finality {
            rich = rich.italics();
        }
        let response = ui.label(rich);
        response.on_hover_text(format!("Pool-mined block by {text}. The colored pool pill distinguishes pooled rewards from solo miner addresses. {hover}"));
    } else {
        ui_recent_block_cell(ui, text, pending_finality, false, hover);
    }
}

fn block_age_secs(block: &SnapshotBlock) -> u64 {
    unix_time_u32().saturating_sub(block.time) as u64
}

fn format_block_age(block: &SnapshotBlock) -> String {
    let now = unix_time_u32();
    if block.time > now {
        format!("clock +{}s", block.time.saturating_sub(now))
    } else {
        format!("{}s", now.saturating_sub(block.time))
    }
}

fn format_hps(hps: f64) -> String {
    if hps >= 1_000_000_000.0 { format!("{:.2} GH/s", hps / 1_000_000_000.0) }
    else if hps >= 1_000_000.0 { format!("{:.2} MH/s", hps / 1_000_000.0) }
    else if hps >= 1_000.0 { format!("{:.2} kH/s", hps / 1_000.0) }
    else { format!("{:.0} H/s", hps) }
}

fn format_u64(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 { out.push(','); }
        out.push(ch);
    }
    out.chars().rev().collect()
}

#[cfg(target_os = "windows")]
fn hide_command_window(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(target_os = "windows")]
fn set_windows_autostart(enabled: bool) -> Result<()> {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    // Persisted Run-key identifier: retain it so upgrades cannot duplicate or lose autostart.
    let name = "Qubit Coin Core";
    if enabled {
        let exe = std::env::current_exe().context("current exe path unavailable")?;
        let value = format!("\"{}\"", exe.display());
        let mut command = Command::new("reg.exe");
        command.args(["ADD", key, "/v", name, "/t", "REG_SZ", "/d", &value, "/f"]);
        hide_command_window(&mut command);
        let status = command.status()?;
        if !status.success() { anyhow::bail!("reg.exe ADD failed"); }
    } else {
        let mut command = Command::new("reg.exe");
        command.args(["DELETE", key, "/v", name, "/f"]);
        hide_command_window(&mut command);
        let _ = command.status()?;
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn set_windows_autostart(_enabled: bool) -> Result<()> {
    anyhow::bail!("Windows autostart is only available on Windows builds")
}

#[cfg(target_os = "windows")]
static CORE_AUDIO: OnceLock<Option<gui_audio::AudioService>> = OnceLock::new();

#[cfg(target_os = "windows")]
fn preload_core_audio() {
    CORE_AUDIO.get_or_init(|| {
        let paths = [MINED_SOUND_PATH, NETWORK_MINED_SOUND_PATH, MINING_ON_SOUND_PATH].map(|path| {
            let resolved = resolve_app_read_path(path);
            if resolved.is_file() { resolved.to_str().map(str::to_owned) } else { None }
        });
        gui_audio::AudioService::start(move || {
            gui_audio::MciAudio::new(gui_audio_windows::WindowsMci, paths)
        }).ok()
    });
}

#[cfg(target_os = "windows")]
fn shutdown_core_audio() {
    if let Some(Some(audio)) = CORE_AUDIO.get() {
        audio.shutdown(Duration::from_secs(2));
    }
}

#[cfg(target_os = "windows")]
fn request_core_sound(sound: gui_audio::Sound) {
    if let Some(Some(audio)) = CORE_AUDIO.get() { audio.play(sound); }
}

#[cfg(target_os = "windows")]
fn play_block_sound() { request_core_sound(gui_audio::Sound::Mined); }
#[cfg(target_os = "windows")]
fn play_network_mined_sound() { request_core_sound(gui_audio::Sound::NetworkMined); }
#[cfg(target_os = "windows")]
fn play_mining_loop_tick_sound() { request_core_sound(gui_audio::Sound::MiningLoop); }
#[cfg(not(target_os = "windows"))]
fn preload_core_audio() {}
#[cfg(not(target_os = "windows"))]
fn shutdown_core_audio() {}
#[cfg(not(target_os = "windows"))]
fn play_block_sound() {}
#[cfg(not(target_os = "windows"))]
fn play_network_mined_sound() {}
#[cfg(not(target_os = "windows"))]
fn play_mining_loop_tick_sound() {}



fn qub_payout_address_warning(input: &str, prefix: &str) -> Option<String> {
    let trimmed = input.trim();
    // Wait for the active settings snapshot instead of guessing the build's
    // network. Mining itself still validates against the loaded configuration.
    if trimmed.is_empty() || prefix.is_empty() { return None; }
    if trimmed.to_ascii_lowercase().starts_with("0x") {
        return Some(format!("Wrong payout address format: Ethereum 0x... addresses cannot receive QUB mining rewards. Create/import a QUB Chain wallet for the active network, then use its {prefix}1... address here."));
    }
    if trimmed.contains(':') || trimmed.contains('@') || trimmed.contains('/') {
        return Some(format!("Wrong payout address format: use a {prefix}1... address for the active QUB network or a .qub QNS name for mining payout."));
    }
    if trimmed.ends_with(".qub") { return None; }
    match Address::parse_with_prefix(trimmed, prefix) {
        Ok(_) => None,
        Err(_) => Some(format!("Wrong payout address format: mining payout must be a {prefix}1... address for the active QUB network or a .qub name.")),
    }
}

fn ethereum_wallet_file_path() -> PathBuf { app_write_path(ETHEREUM_WALLETS_FILE) }


fn now_unix_secs() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() }

fn keccak256(data: &[u8]) -> [u8; 32] {
    let mut k = Keccak::v256();
    let mut out = [0u8; 32];
    k.update(data);
    k.finalize(&mut out);
    out
}

fn ethereum_address_from_secret(secret: &SecretKey) -> String {
    let secp = Secp256k1::new();
    let public = PublicKey::from_secret_key(&secp, secret);
    let uncompressed = public.serialize_uncompressed();
    let h = keccak256(&uncompressed[1..]);
    ethereum_checksum_address(&h[12..])
}

fn ethereum_checksum_address(addr20: &[u8]) -> String {
    let lower = hex::encode(addr20);
    let hash = hex::encode(keccak256(lower.as_bytes()));
    let mut out = String::from("0x");
    for (idx, ch) in lower.chars().enumerate() {
        let nibble = u8::from_str_radix(&hash[idx..idx+1], 16).unwrap_or(0);
        if ch.is_ascii_hexdigit() && ch.is_ascii_alphabetic() && nibble >= 8 { out.push(ch.to_ascii_uppercase()); }
        else { out.push(ch); }
    }
    out
}

fn normalize_eth_address(input: &str) -> Result<String> {
    let s = input.trim();
    let hexpart = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    if hexpart.len() != 40 || !hexpart.chars().all(|c| c.is_ascii_hexdigit()) { anyhow::bail!("invalid Ethereum address"); }
    let bytes = hex::decode(hexpart)?;
    Ok(ethereum_checksum_address(&bytes))
}

fn is_valid_eth_address(input: &str) -> bool { normalize_eth_address(input).is_ok() }

fn shorten_eth_address(input: &str) -> String {
    let s = input.trim();
    if s.len() <= 18 { return s.to_string(); }
    format!("{}...{}", &s[..10.min(s.len())], &s[s.len().saturating_sub(8)..])
}

fn ethereum_wallet_entry_from_private_key(input: &str, label: &str) -> Result<EthereumWalletEntry> {
    let key = input.trim().trim_start_matches("0x").trim_start_matches("0X");
    if key.len() != 64 || !key.chars().all(|c| c.is_ascii_hexdigit()) { anyhow::bail!("Ethereum private key must be 32 bytes hex"); }
    let bytes = hex::decode(key)?;
    let secret = SecretKey::from_slice(&bytes).context("invalid secp256k1 private key")?;
    let address = ethereum_address_from_secret(&secret);
    Ok(EthereumWalletEntry { address, private_key_hex: hex::encode(secret.secret_bytes()), label: if label.trim().is_empty() { "Ethereum wallet".to_string() } else { label.trim().to_string() }, created_unix: now_unix_secs() })
}

fn generate_ethereum_wallet_entry(label: &str) -> Result<EthereumWalletEntry> {
    let mut rng = rand::rngs::OsRng;
    let secret = SecretKey::new(&mut rng);
    let address = ethereum_address_from_secret(&secret);
    Ok(EthereumWalletEntry { address, private_key_hex: hex::encode(secret.secret_bytes()), label: if label.trim().is_empty() { "Ethereum wallet".to_string() } else { label.trim().to_string() }, created_unix: now_unix_secs() })
}

fn effective_eth_rpc_urls(custom: &str) -> Vec<String> {
    let mut out = Vec::new();
    let c = custom.trim();
    if !c.is_empty() { out.push(c.to_string()); }
    for url in ETHEREUM_DEFAULT_RPC_URLS { if !out.iter().any(|u| u == url) { out.push((*url).to_string()); } }
    out
}

fn ps_quote(s: &str) -> String { s.replace("'", "''") }

#[cfg(target_os = "windows")]
fn ethereum_rpc_call_hf102(rpc_url: &str, method: &str, params: serde_json::Value) -> Result<serde_json::Value> {
    let body = serde_json::json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string();
    let cmd = format!(
        "$body='{}'; $r=Invoke-WebRequest -Uri '{}' -Method POST -ContentType 'application/json' -Body $body -UseBasicParsing; [string]$r.Content",
        ps_quote(&body), ps_quote(rpc_url)
    );
    let value = powershell_json(&cmd)?;
    if let Some(err) = value.get("error") { anyhow::bail!("Ethereum RPC {method} error: {err}"); }
    Ok(value.get("result").cloned().unwrap_or(serde_json::Value::Null))
}

#[cfg(not(target_os = "windows"))]
fn ethereum_rpc_call_hf102(_rpc_url: &str, _method: &str, _params: serde_json::Value) -> Result<serde_json::Value> {
    anyhow::bail!("Ethereum JSON-RPC is enabled in the Windows GUI build")
}

fn ethereum_rpc_call_any_hf102(custom_rpc: &str, method: &str, params: serde_json::Value) -> Result<serde_json::Value> {
    let mut last = None;
    for url in effective_eth_rpc_urls(custom_rpc) {
        match ethereum_rpc_call_hf102(&url, method, params.clone()) {
            Ok(v) => return Ok(v),
            Err(err) => last = Some(format!("{url}: {err:#}")),
        }
    }
    anyhow::bail!("all Ethereum RPC endpoints failed: {}", last.unwrap_or_else(|| "no endpoint".to_string()))
}

fn hex_quantity_to_biguint(value: &str) -> Result<BigUint> {
    let h = value.trim().trim_start_matches("0x");
    if h.is_empty() { return Ok(BigUint::zero()); }
    Ok(BigUint::from_str_radix(h, 16)?)
}

fn biguint_to_quantity(v: &BigUint) -> String { if v.is_zero() { "0x0".to_string() } else { format!("0x{}", v.to_str_radix(16)) } }

fn parse_decimal_units(input: &str, decimals: u32) -> Result<BigUint> {
    let s = input.trim().replace('_', "");
    if s.is_empty() { anyhow::bail!("amount is required"); }
    let parts = s.split('.').collect::<Vec<_>>();
    if parts.len() > 2 { anyhow::bail!("invalid decimal amount"); }
    let whole = parts[0];
    if !whole.chars().all(|c| c.is_ascii_digit()) { anyhow::bail!("invalid whole amount"); }
    let mut units = BigUint::from_str_radix(if whole.is_empty() { "0" } else { whole }, 10)? * BigUint::from(10u32).pow(decimals);
    if parts.len() == 2 {
        let frac = parts[1];
        if frac.len() > decimals as usize { anyhow::bail!("too many decimals; {} supports {} decimals", input, decimals); }
        if !frac.chars().all(|c| c.is_ascii_digit()) { anyhow::bail!("invalid fractional amount"); }
        let mut padded = frac.to_string();
        while padded.len() < decimals as usize { padded.push('0'); }
        if !padded.is_empty() { units += BigUint::from_str_radix(&padded, 10)?; }
    }
    if units.is_zero() { anyhow::bail!("amount must be greater than zero"); }
    Ok(units)
}

fn format_decimal_units(units: &BigUint, decimals: u32, max_frac: usize) -> String {
    let base = BigUint::from(10u32).pow(decimals);
    let whole = units / &base;
    let frac = units % &base;
    if frac.is_zero() { return whole.to_str_radix(10); }
    let mut f = frac.to_str_radix(10);
    while f.len() < decimals as usize { f.insert(0, '0'); }
    while f.ends_with('0') { f.pop(); }
    if f.len() > max_frac { f.truncate(max_frac); }
    format!("{}.{}", whole.to_str_radix(10), f)
}

fn erc20_balance_call_data(address: &str) -> Result<String> {
    let mut data = String::from(ETHEREUM_ERC20_BALANCE_OF_SELECTOR);
    let addr = normalize_eth_address(address)?;
    data.push_str(&format!("{:0>64}", addr.trim_start_matches("0x")));
    Ok(format!("0x{data}"))
}

fn erc20_transfer_data(to: &str, amount: &BigUint) -> Result<Vec<u8>> {
    let addr = normalize_eth_address(to)?;
    let mut data = hex::decode(ETHEREUM_ERC20_TRANSFER_SELECTOR)?;
    data.extend_from_slice(&[0u8; 12]);
    data.extend_from_slice(&hex::decode(addr.trim_start_matches("0x"))?);
    let amount_bytes = amount.to_bytes_be();
    if amount_bytes.len() > 32 { anyhow::bail!("token amount too large"); }
    let mut padded = vec![0u8; 32 - amount_bytes.len()];
    padded.extend_from_slice(&amount_bytes);
    data.extend_from_slice(&padded);
    Ok(data)
}

fn fetch_ethereum_balances_hf102(rpc: &str, address: &str) -> Result<(String, String, String, String)> {
    let addr = normalize_eth_address(address)?;
    let eth_raw = ethereum_rpc_call_any_hf102(rpc, "eth_getBalance", serde_json::json!([addr, "latest"]))?;
    let eth_units = hex_quantity_to_biguint(eth_raw.as_str().unwrap_or("0x0"))?;
    let usdt_units = fetch_erc20_balance_hf102(rpc, ETHEREUM_USDT_ADDRESS, &addr)?;
    let usdc_units = fetch_erc20_balance_hf102(rpc, ETHEREUM_USDC_ADDRESS, &addr)?;
    Ok((
        format_decimal_units(&eth_units, 18, 6),
        format_decimal_units(&usdt_units, 6, 6),
        format_decimal_units(&usdc_units, 6, 6),
        format!("ETH RPC refreshed via {}", effective_eth_rpc_urls(rpc).first().cloned().unwrap_or_default()),
    ))
}

fn fetch_erc20_balance_hf102(rpc: &str, contract: &str, address: &str) -> Result<BigUint> {
    let data = erc20_balance_call_data(address)?;
    let res = ethereum_rpc_call_any_hf102(rpc, "eth_call", serde_json::json!([{ "to": contract, "data": data }, "latest"]))?;
    hex_quantity_to_biguint(res.as_str().unwrap_or("0x0"))
}

fn fetch_ethereum_balances_hf108(rpc: &str, address: &str, usdt_contract: &str, usdc_contract: &str, usdj_contract: &str, vault_contract: &str, eurc_contract: &str, eurs_contract: &str, eurj_contract: &str, eur_vault_contract: &str, paxg_contract: &str, xaut_contract: &str, xauj_contract: &str, xau_vault_contract: &str) -> Result<(String, String, String, String, String, String, String, String, String, String, String, String, String, String, String, String, String, String, String, String)> {
    let addr = normalize_eth_address(address)?;
    let eth_raw = ethereum_rpc_call_any_hf102(rpc, "eth_getBalance", serde_json::json!([addr, "latest"]))?;
    let eth_units = hex_quantity_to_biguint(eth_raw.as_str().unwrap_or("0x0"))?;
    let usdt_units = fetch_erc20_balance_hf102(rpc, usdt_contract, address)?;
    let usdc_units = fetch_erc20_balance_hf102(rpc, usdc_contract, address)?;
    let eth = format_decimal_units(&eth_units, 18, 6);
    let usdt = format_decimal_units(&usdt_units, 6, 6);
    let usdc = format_decimal_units(&usdc_units, 6, 6);
    let status = format!("ETH RPC refreshed via {}", effective_eth_rpc_urls(rpc).first().cloned().unwrap_or_default());

    let mut usdj_eth = "-".to_string();
    let mut usdt_reserve = "-".to_string();
    let mut usdc_reserve = "-".to_string();
    let mut reserve_status = "USDJ contracts not configured".to_string();
    if is_valid_eth_address(usdj_contract) {
        let units = fetch_erc20_balance_hf102(rpc, usdj_contract, address)?;
        usdj_eth = format_decimal_units(&units, StablecoinFamily::Usd.token_decimals(), 6);
    }
    if is_valid_eth_address(vault_contract) {
        let usdt_units = fetch_usdj_vault_reserve_hf107(rpc, vault_contract, 0).unwrap_or_else(|_| BigUint::zero());
        let usdc_units = fetch_usdj_vault_reserve_hf107(rpc, vault_contract, 1).unwrap_or_else(|_| BigUint::zero());
        usdt_reserve = format_decimal_units(&usdt_units, EthereumAsset::Usdt.decimals(), 6);
        usdc_reserve = format_decimal_units(&usdc_units, EthereumAsset::Usdc.decimals(), 6);
        reserve_status = format!("USDJ vault reserves refreshed from {}", shorten_eth_address(vault_contract));
    }

    let mut eurc = "-".to_string();
    let mut eurs = "-".to_string();
    let mut eurj_eth = "-".to_string();
    let mut eurc_reserve = "-".to_string();
    let mut eurs_reserve = "-".to_string();
    let mut eur_reserve_status = "EURJ contracts not configured".to_string();
    if is_valid_eth_address(eurc_contract) {
        eurc = format_decimal_units(&fetch_erc20_balance_hf102(rpc, eurc_contract, address)?, EthereumAsset::Eurc.decimals(), 6);
    }
    if is_valid_eth_address(eurs_contract) {
        eurs = format_decimal_units(&fetch_erc20_balance_hf102(rpc, eurs_contract, address)?, EthereumAsset::Eurs.decimals(), 2);
    }
    if is_valid_eth_address(eurj_contract) {
        eurj_eth = format_decimal_units(&fetch_erc20_balance_hf102(rpc, eurj_contract, address)?, StablecoinFamily::Eur.token_decimals(), 6);
    }
    if is_valid_eth_address(eur_vault_contract) {
        let eurc_units = fetch_usdj_vault_reserve_hf107(rpc, eur_vault_contract, 0).unwrap_or_else(|_| BigUint::zero());
        let eurs_units = fetch_usdj_vault_reserve_hf107(rpc, eur_vault_contract, 1).unwrap_or_else(|_| BigUint::zero());
        eurc_reserve = format_decimal_units(&eurc_units, EthereumAsset::Eurc.decimals(), 6);
        eurs_reserve = format_decimal_units(&eurs_units, EthereumAsset::Eurs.decimals(), 2);
        eur_reserve_status = format!("EURJ vault reserves refreshed from {}", shorten_eth_address(eur_vault_contract));
    }

    let mut paxg = "-".to_string();
    let mut xaut = "-".to_string();
    let mut xauj_eth = "-".to_string();
    let mut paxg_reserve = "-".to_string();
    let mut xaut_reserve = "-".to_string();
    let mut gold_reserve_status = "XAUJ contracts not configured".to_string();
    if is_valid_eth_address(paxg_contract) {
        paxg = format_decimal_units(&fetch_erc20_balance_hf102(rpc, paxg_contract, address)?, EthereumAsset::Paxg.decimals(), 6);
    }
    if is_valid_eth_address(xaut_contract) {
        xaut = format_decimal_units(&fetch_erc20_balance_hf102(rpc, xaut_contract, address)?, EthereumAsset::Xaut.decimals(), 6);
    }
    if is_valid_eth_address(xauj_contract) {
        xauj_eth = format_decimal_units(&fetch_erc20_balance_hf102(rpc, xauj_contract, address)?, StablecoinFamily::Gold.token_decimals(), 6);
    }
    if is_valid_eth_address(xau_vault_contract) {
        let paxg_units = fetch_usdj_vault_reserve_hf107(rpc, xau_vault_contract, 0).unwrap_or_else(|_| BigUint::zero());
        let xaut_units = fetch_usdj_vault_reserve_hf107(rpc, xau_vault_contract, 1).unwrap_or_else(|_| BigUint::zero());
        paxg_reserve = format_decimal_units(&paxg_units, EthereumAsset::Paxg.decimals(), 6);
        xaut_reserve = format_decimal_units(&xaut_units, EthereumAsset::Xaut.decimals(), 6);
        gold_reserve_status = format!("XAUJ vault reserves refreshed from {}", shorten_eth_address(xau_vault_contract));
    }

    Ok((eth, usdt, usdc, usdj_eth, usdt_reserve, usdc_reserve, eurc, eurs, eurj_eth, eurc_reserve, eurs_reserve, paxg, xaut, xauj_eth, paxg_reserve, xaut_reserve, reserve_status, eur_reserve_status, gold_reserve_status, status))
}

fn function_selector_hex(signature: &str) -> String {
    let h = keccak256(signature.as_bytes());
    hex::encode(&h[0..4])
}

fn abi_word_biguint(value: &BigUint) -> Result<Vec<u8>> {
    let bytes = value.to_bytes_be();
    if bytes.len() > 32 { anyhow::bail!("ABI integer too large"); }
    let mut out = vec![0u8; 32 - bytes.len()];
    out.extend_from_slice(&bytes);
    Ok(out)
}

fn abi_word_u8(value: u8) -> Vec<u8> {
    let mut out = vec![0u8; 32];
    out[31] = value;
    out
}

fn abi_word_address(address: &str) -> Result<Vec<u8>> {
    let addr = normalize_eth_address(address)?;
    let mut out = vec![0u8; 12];
    out.extend_from_slice(&hex::decode(addr.trim_start_matches("0x"))?);
    Ok(out)
}

fn usdj_vault_reserve_call_data_hf107(asset_id: u8) -> Vec<u8> {
    let mut data = hex::decode(function_selector_hex("reserveOf(uint8)")).unwrap_or_default();
    data.extend_from_slice(&abi_word_u8(asset_id));
    data
}

fn fetch_usdj_vault_reserve_hf107(rpc: &str, vault: &str, asset_id: u8) -> Result<BigUint> {
    let data = format!("0x{}", hex::encode(usdj_vault_reserve_call_data_hf107(asset_id)));
    let res = ethereum_rpc_call_any_hf102(rpc, "eth_call", serde_json::json!([{ "to": normalize_eth_address(vault)?, "data": data }, "latest"]))?;
    hex_quantity_to_biguint(res.as_str().unwrap_or("0x0"))
}

fn erc20_approve_data_hf107(spender: &str, amount: &BigUint) -> Result<Vec<u8>> {
    let mut data = hex::decode("095ea7b3")?;
    data.extend_from_slice(&abi_word_address(spender)?);
    data.extend_from_slice(&abi_word_biguint(amount)?);
    Ok(data)
}

fn usdj_vault_action_data_hf107(mode: UsdjVaultMode, asset: EthereumAsset, amount: &BigUint, receiver: &str) -> Result<Vec<u8>> {
    let signature = match mode { UsdjVaultMode::Infuse => "infuse(uint8,uint256,address)", UsdjVaultMode::Melt => "melt(uint8,uint256,address)" };
    let mut data = hex::decode(function_selector_hex(signature))?;
    let asset_id = asset.reserve_asset_id();
    data.extend_from_slice(&abi_word_u8(asset_id));
    data.extend_from_slice(&abi_word_biguint(amount)?);
    data.extend_from_slice(&abi_word_address(receiver)?);
    Ok(data)
}

fn execute_usdj_vault_action_hf107(rpc: &str, chain_id: u64, wallet: &EthereumWalletEntry, usdj_contract: &str, vault_contract: &str, stable_contract: &str, mode: UsdjVaultMode, asset: EthereumAsset, amount_text: &str, receiver: &str, gas_price_gwei: &str) -> Result<Vec<String>> {
    let usdj_contract = normalize_eth_address(usdj_contract)?;
    let vault_contract = normalize_eth_address(vault_contract)?;
    let receiver = normalize_eth_address(receiver)?;
    let asset = match asset { EthereumAsset::Usdc => EthereumAsset::Usdc, EthereumAsset::Eurc => EthereumAsset::Eurc, EthereumAsset::Eurs => EthereumAsset::Eurs, EthereumAsset::Paxg => EthereumAsset::Paxg, EthereumAsset::Xaut => EthereumAsset::Xaut, _ => EthereumAsset::Usdt };
    let stable_contract = normalize_eth_address(stable_contract)?;
    let amount_decimals = match mode {
        UsdjVaultMode::Infuse => asset.decimals(),
        UsdjVaultMode::Melt => asset.family().unwrap_or(StablecoinFamily::Usd).token_decimals(),
    };
    let amount = parse_decimal_units(amount_text, amount_decimals)?;
    let nonce_val = ethereum_rpc_call_any_hf102(rpc, "eth_getTransactionCount", serde_json::json!([wallet.address.clone(), "pending"]))?;
    let mut nonce = hex_quantity_to_biguint(nonce_val.as_str().unwrap_or("0x0"))?.to_u64().ok_or_else(|| anyhow::anyhow!("nonce too large"))?;
    let gas_price = if gas_price_gwei.trim().is_empty() {
        let gp = ethereum_rpc_call_any_hf102(rpc, "eth_gasPrice", serde_json::json!([]))?;
        hex_quantity_to_biguint(gp.as_str().unwrap_or("0x0"))?
    } else {
        parse_decimal_units(gas_price_gwei, 9)?
    };
    let mut txids = Vec::new();
    if mode == UsdjVaultMode::Infuse {
        let approve = erc20_approve_data_hf107(&vault_contract, &amount)?;
        let raw = sign_ethereum_legacy_tx_hf102(wallet, chain_id, nonce, &gas_price, FIATJ_APPROVE_GAS_LIMIT, &stable_contract, &BigUint::zero(), &approve)?;
        let sent = ethereum_rpc_call_any_hf102(rpc, "eth_sendRawTransaction", serde_json::json!([format!("0x{}", hex::encode(raw))]))?;
        let txid = sent.as_str().unwrap_or_default().to_string();
        if txid.is_empty() { anyhow::bail!("Ethereum RPC returned empty approve transaction hash"); }
        txids.push(txid);
        nonce = nonce.saturating_add(1);
    }
    let data = usdj_vault_action_data_hf107(mode, asset, &amount, &receiver)?;
    let gas_limit = match mode { UsdjVaultMode::Infuse => FIATJ_INFUSE_GAS_LIMIT, UsdjVaultMode::Melt => FIATJ_MELT_GAS_LIMIT };
    let raw = sign_ethereum_legacy_tx_hf102(wallet, chain_id, nonce, &gas_price, gas_limit, &vault_contract, &BigUint::zero(), &data)?;
    let sent = ethereum_rpc_call_any_hf102(rpc, "eth_sendRawTransaction", serde_json::json!([format!("0x{}", hex::encode(raw))]))?;
    let txid = sent.as_str().unwrap_or_default().to_string();
    if txid.is_empty() { anyhow::bail!("Ethereum RPC returned empty vault transaction hash"); }
    txids.push(txid);
    let _ = usdj_contract; // explicit normalization check; balance refresh uses this address after broadcast
    Ok(txids)
}


fn rlp_len_prefix(offset: u8, len: usize) -> Vec<u8> {
    if len < 56 { vec![offset + len as u8] } else {
        let mut be = Vec::new();
        let mut n = len;
        let mut stack = Vec::new();
        while n > 0 { stack.push((n & 0xff) as u8); n >>= 8; }
        for b in stack.iter().rev() { be.push(*b); }
        let mut out = vec![offset + 55 + be.len() as u8];
        out.extend(be);
        out
    }
}

fn rlp_encode_bytes(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() == 1 && bytes[0] < 0x80 { return vec![bytes[0]]; }
    let mut out = rlp_len_prefix(0x80, bytes.len());
    out.extend_from_slice(bytes);
    out
}

fn rlp_encode_biguint(v: &BigUint) -> Vec<u8> { if v.is_zero() { rlp_encode_bytes(&[]) } else { rlp_encode_bytes(&v.to_bytes_be()) } }
fn rlp_encode_u64(v: u64) -> Vec<u8> { rlp_encode_biguint(&BigUint::from(v)) }
fn rlp_encode_list(items: &[Vec<u8>]) -> Vec<u8> { let payload = items.concat(); let mut out = rlp_len_prefix(0xc0, payload.len()); out.extend(payload); out }

fn sign_ethereum_legacy_tx_hf102(wallet: &EthereumWalletEntry, chain_id: u64, nonce: u64, gas_price: &BigUint, gas_limit: u64, to: &str, value: &BigUint, data: &[u8]) -> Result<Vec<u8>> {
    let to_norm = normalize_eth_address(to)?;
    let to_bytes = hex::decode(to_norm.trim_start_matches("0x"))?;
    let unsigned = rlp_encode_list(&[
        rlp_encode_u64(nonce),
        rlp_encode_biguint(gas_price),
        rlp_encode_u64(gas_limit),
        rlp_encode_bytes(&to_bytes),
        rlp_encode_biguint(value),
        rlp_encode_bytes(data),
        rlp_encode_u64(chain_id),
        rlp_encode_u64(0),
        rlp_encode_u64(0),
    ]);
    let hash = keccak256(&unsigned);
    let secret = secret_key_from_hex(wallet.private_key_hex.trim_start_matches("0x"))?;
    let secp = Secp256k1::new();
    let msg = Message::from_digest_slice(&hash)?;
    let sig: RecoverableSignature = secp.sign_ecdsa_recoverable(&msg, &secret);
    let (rec_id, compact) = sig.serialize_compact();
    let v = BigUint::from((rec_id.to_i32() as u64) + 35 + chain_id * 2);
    let r = BigUint::from_bytes_be(&compact[0..32]);
    let ss = BigUint::from_bytes_be(&compact[32..64]);
    let signed = rlp_encode_list(&[
        rlp_encode_u64(nonce),
        rlp_encode_biguint(gas_price),
        rlp_encode_u64(gas_limit),
        rlp_encode_bytes(&to_bytes),
        rlp_encode_biguint(value),
        rlp_encode_bytes(data),
        rlp_encode_biguint(&v),
        rlp_encode_biguint(&r),
        rlp_encode_biguint(&ss),
    ]);
    Ok(signed)
}

fn execute_ethereum_sends_hf102(rpc: &str, chain_id: u64, wallet: &EthereumWalletEntry, asset: EthereumAsset, token_contract: Option<&str>, jobs: Vec<(String, String)>, gas_price_gwei: &str) -> Result<Vec<String>> {
    let nonce_val = ethereum_rpc_call_any_hf102(rpc, "eth_getTransactionCount", serde_json::json!([wallet.address.clone(), "pending"]))?;
    let mut nonce = hex_quantity_to_biguint(nonce_val.as_str().unwrap_or("0x0"))?.to_u64().ok_or_else(|| anyhow::anyhow!("nonce too large"))?;
    let gas_price = if gas_price_gwei.trim().is_empty() {
        let gp = ethereum_rpc_call_any_hf102(rpc, "eth_gasPrice", serde_json::json!([]))?;
        hex_quantity_to_biguint(gp.as_str().unwrap_or("0x0"))?
    } else {
        parse_decimal_units(gas_price_gwei, 9)?
    };
    let mut txids = Vec::new();
    for (recipient, amount_text) in jobs {
        let recipient = normalize_eth_address(&recipient)?;
        let units = parse_decimal_units(&amount_text, asset.decimals())?;
        let (to, value, data) = if asset != EthereumAsset::Eth {
            let contract = token_contract.ok_or_else(|| anyhow::anyhow!("Paste a valid {} token contract before sending.", asset.symbol()))?;
            (normalize_eth_address(contract)?, BigUint::zero(), erc20_transfer_data(&recipient, &units)?)
        } else {
            (recipient.clone(), units, Vec::new())
        };
        let raw = sign_ethereum_legacy_tx_hf102(wallet, chain_id, nonce, &gas_price, asset.gas_limit(), &to, &value, &data)?;
        let raw_hex = format!("0x{}", hex::encode(raw));
        let sent = ethereum_rpc_call_any_hf102(rpc, "eth_sendRawTransaction", serde_json::json!([raw_hex]))?;
        let txid = sent.as_str().unwrap_or_default().to_string();
        if txid.is_empty() { anyhow::bail!("Ethereum RPC returned empty transaction hash"); }
        txids.push(txid);
        nonce = nonce.saturating_add(1);
    }
    Ok(txids)
}

fn update_button_caption(dialog: &UpdateDialog) -> String {
    match dialog.status {
        UpdateStatus::Ready => format!("Update {} ready", dialog.latest_version),
        UpdateStatus::Checking => "Checking updates".to_string(),
        UpdateStatus::Installing => "Installing update".to_string(),
        UpdateStatus::Failed => "Update issue".to_string(),
        UpdateStatus::UpToDate | UpdateStatus::Idle => "Updates".to_string(),
    }
}

fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    fn parts(s: &str) -> Vec<u32> {
        s.trim_start_matches('v')
            .split(|c: char| !c.is_ascii_digit())
            .filter(|p| !p.is_empty())
            .map(|p| p.parse::<u32>().unwrap_or(0))
            .collect()
    }
    let mut av = parts(a);
    let mut bv = parts(b);
    let n = av.len().max(bv.len());
    av.resize(n, 0);
    bv.resize(n, 0);
    av.cmp(&bv)
}

#[cfg(target_os = "windows")]
fn powershell_json(command: &str) -> Result<serde_json::Value> {
    powershell_json_bounded(command, Duration::from_secs(45))
}

#[cfg(target_os = "windows")]
fn powershell_json_bounded(
    command: &str,
    timeout: Duration,
) -> Result<serde_json::Value> {
    use std::io::Read as _;

    const POWERSHELL_CAPTURE_MAX_BYTES: u64 = 2 * 1024 * 1024;
    let mut powershell = Command::new("powershell.exe");
    powershell.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", command]);
    powershell.stdout(Stdio::piped()).stderr(Stdio::piped());
    hide_command_window(&mut powershell);
    let mut child = powershell.spawn().context("spawn powershell")?;
    let stdout = child.stdout.take().context("capture powershell stdout")?;
    let stderr = child.stderr.take().context("capture powershell stderr")?;
    let stdout_reader = thread::spawn(move || -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        stdout
            .take(POWERSHELL_CAPTURE_MAX_BYTES.saturating_add(1))
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    });
    let stderr_reader = thread::spawn(move || -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        stderr
            .take(POWERSHELL_CAPTURE_MAX_BYTES.saturating_add(1))
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    });

    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child.try_wait().context("poll powershell")? {
            break status;
        }
        if started.elapsed() >= timeout.max(Duration::from_secs(1)) {
            timed_out = true;
            let _ = child.kill();
            break child.wait().context("reap timed-out powershell")?;
        }
        thread::sleep(Duration::from_millis(25));
    };
    let stdout = stdout_reader
        .join()
        .map_err(|_| anyhow::anyhow!("powershell stdout reader panicked"))??;
    let stderr = stderr_reader
        .join()
        .map_err(|_| anyhow::anyhow!("powershell stderr reader panicked"))??;
    if timed_out {
        anyhow::bail!(
            "PowerShell command timed out after {} seconds",
            timeout.as_secs().max(1)
        );
    }
    if stdout.len() as u64 > POWERSHELL_CAPTURE_MAX_BYTES
        || stderr.len() as u64 > POWERSHELL_CAPTURE_MAX_BYTES
    {
        anyhow::bail!("PowerShell output exceeded the 2 MiB safety limit");
    }
    if !status.success() {
        anyhow::bail!("PowerShell command failed: {}", String::from_utf8_lossy(&stderr));
    }
    let stdout = String::from_utf8(stdout).context("powershell stdout utf8")?;
    let cleaned = stdout
        .trim()
        .trim_start_matches('\u{feff}')
        .trim_start();
    let json_start = cleaned
        .find(|c| c == '{' || c == '[')
        .ok_or_else(|| anyhow::anyhow!("PowerShell returned no JSON. stdout='{}' stderr='{}'", cleaned, String::from_utf8_lossy(&stderr)))?;
    let json = &cleaned[json_start..];
    Ok(serde_json::from_str(json).context("parse powershell json")?)
}

#[cfg(target_os = "windows")]
fn windows_check_and_stage_update(url: &str, current_version: &str, last_signature: &str, allow_unsigned_update: bool) -> Result<UpdateEvent> {
    let update_url = url.trim();
    let update_path = update_url
        .split(|ch: char| matches!(ch, '?' | '#'))
        .next()
        .unwrap_or(update_url);
    if update_path.to_ascii_lowercase().ends_with(".json") {
        return windows_check_and_stage_manifest_update(update_url, current_version, last_signature, allow_unsigned_update);
    }
    windows_check_and_stage_legacy_exe_update(update_url, current_version, last_signature, allow_unsigned_update)
}

#[cfg(target_os = "windows")]
fn hf128_https_origin(url: &str, label: &str) -> Result<String> {
    let value = url.trim();
    let scheme_end = value
        .find("://")
        .ok_or_else(|| anyhow::anyhow!("{} must be an absolute HTTPS URL", label))?;
    if !value[..scheme_end].eq_ignore_ascii_case("https") {
        anyhow::bail!("{} must use HTTPS", label);
    }
    let remainder = &value[scheme_end.saturating_add(3)..];
    let authority_end = remainder
        .find(|ch: char| matches!(ch, '/' | '?' | '#'))
        .unwrap_or(remainder.len());
    let authority = &remainder[..authority_end];
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('\\')
        || authority.chars().any(|ch| ch.is_whitespace() || ch.is_control())
    {
        anyhow::bail!("{} contains an invalid HTTPS authority", label);
    }

    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let close = bracketed
            .find(']')
            .ok_or_else(|| anyhow::anyhow!("{} contains an invalid IPv6 authority", label))?;
        let host = &bracketed[..close];
        let suffix = &bracketed[close.saturating_add(1)..];
        let port = if suffix.is_empty() {
            443
        } else {
            suffix
                .strip_prefix(':')
                .context("invalid HTTPS IPv6 port separator")?
                .parse::<u16>()
                .with_context(|| format!("{} contains an invalid HTTPS port", label))?
        };
        if host.is_empty()
            || !host
                .chars()
                .all(|ch| ch.is_ascii_hexdigit() || matches!(ch, ':' | '.'))
        {
            anyhow::bail!("{} contains an invalid IPv6 host", label);
        }
        (format!("[{host}]"), port)
    } else {
        if authority.matches(':').count() > 1 {
            anyhow::bail!("{} must bracket an IPv6 host", label);
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, raw_port)) => (
                host,
                raw_port
                    .parse::<u16>()
                    .with_context(|| format!("{} contains an invalid HTTPS port", label))?,
            ),
            None => (authority, 443),
        };
        let host = host.to_ascii_lowercase();
        if host.is_empty()
            || host.starts_with('.')
            || host.ends_with('.')
            || host.contains("..")
            || !host
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-'))
        {
            anyhow::bail!("{} contains an invalid HTTPS host", label);
        }
        (host, port)
    };
    if port == 0 {
        anyhow::bail!("{} contains an invalid HTTPS port", label);
    }
    Ok(format!("https://{host}:{port}"))
}

#[cfg(target_os = "windows")]
fn hf128_official_update_origin() -> &'static str {
    "https://download.qubit-coin.io:443"
}

#[cfg(target_os = "windows")]
fn hf128_unique_update_temp(prefix: &str, suffix: &str) -> PathBuf {
    let nonce = HF128_UPDATE_TEMP_NONCE.fetch_add(1, Ordering::Relaxed);
    app_write_path(&format!(
        "data/updater/{}-{}-{}-{}.{}",
        hf128_safe_update_component(prefix),
        std::process::id(),
        hf85_now_ms(),
        nonce,
        suffix.trim_start_matches('.')
    ))
}

#[cfg(target_os = "windows")]
fn hf128_curl_download(
    url: &str,
    destination: &Path,
    max_time_secs: u64,
    max_bytes: u64,
    required_effective_origin: Option<&str>,
) -> Result<()> {
    let requested_origin = hf128_https_origin(url, "Update URL")?;
    if let Some(required) = required_effective_origin {
        if requested_origin != required {
            anyhow::bail!("Update URL origin mismatch: got {}, expected {}", requested_origin, required);
        }
    }
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut failures = Vec::new();
    let max_time = max_time_secs.max(30).to_string();
    let max_filesize = max_bytes.max(1).to_string();
    for attempt in 1..=3 {
        let _ = std::fs::remove_file(destination);
        let mut curl = Command::new("curl.exe");
        curl.args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--tlsv1.2",
            "--max-redirs",
            "5",
            "--connect-timeout",
            "15",
            "--max-time",
            &max_time,
            "--max-filesize",
            &max_filesize,
            "--write-out",
            "%{url_effective}",
            "--output",
        ])
        .arg(destination)
        .arg(url);
        hide_command_window(&mut curl);
        match curl.output() {
            Ok(output) if output.status.success() => {
                let effective_url = String::from_utf8_lossy(&output.stdout).trim().to_string();
                let effective_origin = hf128_https_origin(
                    &effective_url,
                    "Effective update download URL",
                );
                match (required_effective_origin, effective_origin) {
                    (Some(required), Ok(origin)) if origin == required => return Ok(()),
                    (Some(required), Ok(origin)) => failures.push(format!(
                        "attempt {attempt}: redirect origin {} did not match required {}",
                        origin, required
                    )),
                    (Some(_), Err(err)) => failures.push(format!(
                        "attempt {attempt}: could not verify redirect origin: {err:#}"
                    )),
                    (None, _) => return Ok(()),
                }
            }
            Ok(output) => failures.push(format!(
                "attempt {attempt}: curl exit {}; {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )),
            Err(err) => failures.push(format!("attempt {attempt}: could not start curl.exe: {err}")),
        }
        if attempt < 3 {
            thread::sleep(Duration::from_secs(attempt));
        }
    }
    let _ = std::fs::remove_file(destination);
    anyhow::bail!("Update download failed after 3 bounded attempts: {}", failures.join(" | "))
}

fn hf128_sha256_file(path: &Path) -> Result<String> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("open staged update {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[cfg(target_os = "windows")]
fn hf128_safe_update_component(value: &str) -> String {
    let sanitized = value
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') { ch } else { '_' })
        .collect::<String>();
    if sanitized.is_empty() { "unknown".to_string() } else { sanitized }
}

#[cfg(target_os = "windows")]
fn hf128_validate_update_file_size(path: &Path, expected: Option<u64>, max: u64) -> Result<u64> {
    let bytes = std::fs::metadata(path)
        .with_context(|| format!("stat staged update {}", path.display()))?
        .len();
    if bytes == 0 || bytes > max {
        anyhow::bail!("Staged update has invalid size: {} bytes", bytes);
    }
    if let Some(expected) = expected.filter(|value| *value > 0) {
        if bytes != expected {
            anyhow::bail!("Staged update size mismatch: got {}, expected {} bytes", bytes, expected);
        }
    }
    Ok(bytes)
}

#[cfg(target_os = "windows")]
fn hf128_staged_file_matches(
    path: &Path,
    expected_bytes: u64,
    expected_sha256: &str,
) -> bool {
    hf128_validate_update_file_size(
        path,
        Some(expected_bytes),
        UPDATE_INSTALLER_MAX_BYTES,
    )
    .is_ok()
        && hf128_sha256_file(path)
            .map(|hash| hash == expected_sha256)
            .unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn hf128_commit_verified_staged_file(
    part: &Path,
    destination: &Path,
    expected_bytes: u64,
    expected_sha256: &str,
) -> Result<()> {
    if destination.exists()
        && hf128_staged_file_matches(destination, expected_bytes, expected_sha256)
    {
        let _ = std::fs::remove_file(part);
        return Ok(());
    }
    if destination.exists() {
        if let Err(err) = std::fs::remove_file(destination) {
            if err.kind() != std::io::ErrorKind::NotFound {
                return Err(err).with_context(|| {
                    format!("remove invalid staged update {}", destination.display())
                });
            }
        }
    }
    match std::fs::rename(part, destination) {
        Ok(()) => Ok(()),
        Err(_rename_error)
            if destination.exists()
                && hf128_staged_file_matches(
                    destination,
                    expected_bytes,
                    expected_sha256,
                ) =>
        {
            // Another bounded updater worker committed the exact same verified
            // artifact after our existence check. Its file is equally valid.
            let _ = std::fs::remove_file(part);
            Ok(())
        }
        Err(rename_error) => Err(rename_error)
            .with_context(|| format!("commit verified staged update {}", destination.display())),
    }
}

// BEGIN QUB_INSTALLER_PRODUCT_IDENTITY
#[cfg(any(target_os = "windows", test))]
fn hf189_installer_product_identity_matches(product_name: Option<&str>, testnet: bool) -> bool {
    // Inno Setup fills fixed-size VERSIONINFO strings with trailing ASCII spaces.
    // Keep an exact product/channel match after removing only that padding.
    product_name.map(|name| name.trim_end_matches(' '))
        == Some(if testnet { "QUB Core Testnet" } else { "QUB Core" })
}
// END QUB_INSTALLER_PRODUCT_IDENTITY

#[cfg(target_os = "windows")]
fn hf128_installer_metadata(path: &Path) -> Result<(String, String, String, String, bool)> {
    let escaped = path.display().to_string().replace('\'', "''");
    let command = format!(
        "$item=Get-Item -LiteralPath '{}'; $sig=Get-AuthenticodeSignature -LiteralPath '{}'; [pscustomobject]@{{version=[string]$item.VersionInfo.ProductVersion; product_name=[string]$item.VersionInfo.ProductName; signature_status=[string]$sig.Status; signer=if($sig.SignerCertificate){{$sig.SignerCertificate.Subject}}else{{''}}; certificate_sha256=if($sig.SignerCertificate){{([BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($sig.SignerCertificate.RawData))).Replace('-','')}}else{{''}}; timestamped=($null -ne $sig.TimeStamperCertificate)}} | ConvertTo-Json -Compress",
        escaped, escaped
    );
    let metadata = powershell_json_bounded(&command, Duration::from_secs(45))?;
    if !hf189_installer_product_identity_matches(
        metadata.get("product_name").and_then(|v| v.as_str()),
        build_channel() == "testnet",
    ) {
        anyhow::bail!("Executable product identity mismatch");
    }
    Ok((
        metadata.get("version").and_then(|v| v.as_str()).unwrap_or_default().trim().to_string(),
        metadata.get("signature_status").and_then(|v| v.as_str()).unwrap_or_default().trim().to_string(),
        metadata.get("signer").and_then(|v| v.as_str()).unwrap_or_default().trim().to_string(),
        metadata.get("certificate_sha256").and_then(|v|v.as_str()).unwrap_or_default().trim().to_string(),
        metadata.get("timestamped").and_then(|v|v.as_bool()).unwrap_or(false),
    ))
}

#[cfg(target_os = "windows")]
fn hf128_validate_installer_signature(status: &str, signer: &str, certificate_sha256: &str, timestamped: bool, allow_unsigned_update: bool) -> Result<()> {
    qubd::windows_signing::validate_windows_update_signature(status, signer, certificate_sha256, timestamped, allow_unsigned_update)
}

#[cfg(target_os = "windows")]
fn windows_check_and_stage_manifest_update(manifest_url: &str, current_version: &str, last_signature: &str, allow_unsigned_update: bool) -> Result<UpdateEvent> {
    let manifest_origin = hf128_https_origin(manifest_url, "Update manifest URL")?;
    let manifest_required_origin = if allow_unsigned_update
        && manifest_origin == hf128_official_update_origin()
    {
        Some(manifest_origin.as_str())
    } else {
        None
    };
    let manifest_path = hf128_unique_update_temp("manifest-download", "json.part");
    hf128_curl_download(
        manifest_url,
        &manifest_path,
        60,
        UPDATE_MANIFEST_MAX_BYTES,
        manifest_required_origin,
    )?;
    let manifest_read = (|| -> Result<(u64, String)> {
        let bytes = hf128_validate_update_file_size(
            &manifest_path,
            None,
            UPDATE_MANIFEST_MAX_BYTES,
        )?;
        let body = std::fs::read_to_string(&manifest_path)
            .with_context(|| format!("read update manifest {}", manifest_path.display()))?;
        Ok((bytes, body))
    })();
    let _ = std::fs::remove_file(&manifest_path);
    let (manifest_bytes, manifest_body) = manifest_read?;
    let manifest: serde_json::Value = serde_json::from_str(&manifest_body)
        .context("parse update manifest JSON")?;
    let version = manifest.get("version").and_then(|v| v.as_str()).unwrap_or_default().trim().to_string();
    let artifact_url = manifest.get("url").and_then(|v| v.as_str()).unwrap_or_default().trim().to_string();
    let sha256 = manifest.get("sha256").and_then(|v| v.as_str()).unwrap_or_default().trim().to_ascii_lowercase();
    let channel = manifest.get("channel").and_then(|v| v.as_str()).unwrap_or_default().trim().to_string();
    let network = manifest.get("network").and_then(|v| v.as_str()).unwrap_or_default().trim().to_string();
    let published_at = manifest.get("published_at").and_then(|v| v.as_str()).unwrap_or_default().trim().to_string();

    if version.is_empty() {
        anyhow::bail!("Update manifest is missing version");
    }
    if artifact_url.is_empty() {
        anyhow::bail!("Update manifest is missing installer URL");
    }
    let artifact_origin = hf128_https_origin(&artifact_url, "Update installer URL")?;
    if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        anyhow::bail!("Update manifest must contain a 64-character SHA256 digest");
    }
    let expected_channel = format!("{}-windows-x64", build_channel());
    if channel != expected_channel {
        anyhow::bail!("Update manifest channel mismatch: {}, expected {}", channel, expected_channel);
    }
    if network != build_channel() {
        anyhow::bail!("Update manifest network mismatch: {}, expected {}", network, build_channel());
    }

    // Legacy unsigned-update compatibility is deliberately narrow: both the
    // manifest and its artifact must come from the exact official HTTPS origin.
    // Custom URLs remain available, but their installers must pass the pinned
    // Authenticode signer check before they can enter Ready state.
    let installer_allow_unsigned = allow_unsigned_update
        && manifest_origin == hf128_official_update_origin()
        && artifact_origin == manifest_origin;

    let signature = format!("manifest|{}|{}|{}|{}|{}", channel, version, sha256, published_at, manifest_bytes);
    if !signature.is_empty() && signature == last_signature && compare_versions(&version, current_version) != std::cmp::Ordering::Greater {
        return Ok(UpdateEvent::UpToDate { signature, message: format!("Current version {} is up to date.", current_version) });
    }
    if compare_versions(&version, current_version) != std::cmp::Ordering::Greater {
        return Ok(UpdateEvent::UpToDate { signature, message: format!("Current version {} is up to date.", current_version) });
    }

    let expected_bytes = manifest.get("size").and_then(|value| value.as_u64())
        .or_else(|| manifest.get("bytes").and_then(|value| value.as_u64()));
    let file_name = format!(
        "QUB-Core-{}-{}.exe",
        hf128_safe_update_component(&version),
        &sha256[..12]
    );
    let dest = app_write_path(&format!("data/updater/{file_name}"));
    let mut staged_bytes = None;
    if dest.exists() {
        let size = hf128_validate_update_file_size(
            &dest,
            expected_bytes,
            UPDATE_INSTALLER_MAX_BYTES,
        )
        .ok();
        let hash_ok = size.is_some()
            && hf128_sha256_file(&dest)
                .map(|hash| hash == sha256)
                .unwrap_or(false);
        if hash_ok {
            staged_bytes = size;
        } else {
            std::fs::remove_file(&dest)
                .with_context(|| format!("remove invalid staged update {}", dest.display()))?;
        }
    }
    if staged_bytes.is_none() {
        let part = hf128_unique_update_temp("installer-download", "exe.part");
        let staged_result = (|| -> Result<u64> {
            hf128_curl_download(
                &artifact_url,
                &part,
                4 * 60,
                UPDATE_INSTALLER_MAX_BYTES,
                if installer_allow_unsigned {
                    Some(artifact_origin.as_str())
                } else {
                    None
                },
            )?;
            let bytes = hf128_validate_update_file_size(
                &part,
                expected_bytes,
                UPDATE_INSTALLER_MAX_BYTES,
            )?;
            let downloaded_sha = hf128_sha256_file(&part)?;
            if downloaded_sha != sha256 {
                anyhow::bail!(
                    "Downloaded installer SHA256 mismatch: got {}, expected {}",
                    downloaded_sha,
                    sha256
                );
            }
            hf128_commit_verified_staged_file(&part, &dest, bytes, &sha256)?;
            Ok(bytes)
        })();
        if staged_result.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        staged_bytes = Some(staged_result?);
    }
    let staged_bytes = staged_bytes.context("verified installer size unavailable")?;

    let (downloaded_version, sig_status, signer, certificate_sha256, timestamped) = hf128_installer_metadata(&dest)?;
    if downloaded_version.is_empty() {
        anyhow::bail!("Downloaded installer is missing ProductVersion metadata");
    }
    if compare_versions(&downloaded_version, &version) != std::cmp::Ordering::Equal {
        anyhow::bail!("Downloaded installer version mismatch: got {}, manifest says {}", downloaded_version, version);
    }
    hf128_validate_installer_signature(&sig_status, &signer, &certificate_sha256, timestamped, installer_allow_unsigned)?;

    Ok(UpdateEvent::Ready {
        version: version.clone(),
        installer_path: dest.to_string_lossy().to_string(),
        installer_sha256: sha256.clone(),
        installer_bytes: staged_bytes,
        installer_allow_unsigned,
        signature,
        message: format!(
            "QUB Core {} was staged atomically and verified against manifest SHA256{}.",
            version,
            if installer_allow_unsigned && sig_status != "Valid" { " (unsigned update from the official HTTPS origin; publisher identity is not certified)" } else { "" }
        ),
    })
}

#[cfg(target_os = "windows")]
fn windows_check_and_stage_legacy_exe_update(url: &str, current_version: &str, _last_signature: &str, allow_unsigned_update: bool) -> Result<UpdateEvent> {
    let update_origin = hf128_https_origin(url, "Legacy update URL")?;
    let installer_allow_unsigned =
        allow_unsigned_update && update_origin == hf128_official_update_origin();
    let head_cmd = format!(
        "$r = Invoke-WebRequest -Uri '{}' -Method Head -UseBasicParsing -TimeoutSec 30; $etag=[string]$r.Headers['ETag']; $lm=[string]$r.Headers['Last-Modified']; $len=[string]$r.Headers['Content-Length']; if([string]::IsNullOrWhiteSpace($len)){{$len='0'}}; [pscustomobject]@{{signature=($etag+'|'+$lm+'|'+$len); bytes=[int64]$len}} | ConvertTo-Json -Compress",
        url.replace("'", "''")
    );
    let head = powershell_json_bounded(&head_cmd, Duration::from_secs(45))?;
    let signature = head.get("signature").and_then(|v| v.as_str()).unwrap_or_default().to_string();

    let expected_bytes = head.get("bytes").and_then(|value| value.as_u64());
    let part = hf128_unique_update_temp("legacy-installer-download", "exe.part");
    let stage_result = (|| -> Result<(u64, String, String, String, String, String, bool)> {
        hf128_curl_download(
            url,
            &part,
            4 * 60,
            UPDATE_INSTALLER_MAX_BYTES,
            if installer_allow_unsigned {
                Some(update_origin.as_str())
            } else {
                None
            },
        )?;
        let bytes = hf128_validate_update_file_size(
            &part,
            expected_bytes,
            UPDATE_INSTALLER_MAX_BYTES,
        )?;
        let sha256 = hf128_sha256_file(&part)?;
        let (version, sig_status, signer, certificate_sha256, timestamped) = hf128_installer_metadata(&part)?;
        // Preserve the certificate pin and timestamp evidence outside the staging
        // closure so the legacy EXE path enforces the same policy as manifests.
        Ok((bytes, sha256, version, sig_status, signer, certificate_sha256, timestamped))
    })();
    if stage_result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    let (staged_bytes, sha256, version, sig_status, signer, certificate_sha256, timestamped) = stage_result?;
    if version.is_empty() {
        let _ = std::fs::remove_file(&part);
        anyhow::bail!("Downloaded legacy installer is missing ProductVersion metadata");
    }
    if compare_versions(&version, current_version) != std::cmp::Ordering::Greater {
        let _ = std::fs::remove_file(&part);
        return Ok(UpdateEvent::UpToDate { signature, message: format!("Current version {} is up to date.", current_version) });
    }
    if let Err(err) =
        hf128_validate_installer_signature(&sig_status, &signer, &certificate_sha256, timestamped, installer_allow_unsigned)
    {
        let _ = std::fs::remove_file(&part);
        return Err(err);
    }
    let dest = app_write_path(&format!(
        "data/updater/QUB-Core-legacy-{}-{}.exe",
        hf128_safe_update_component(&version),
        &sha256[..12]
    ));
    if let Err(err) =
        hf128_commit_verified_staged_file(&part, &dest, staged_bytes, &sha256)
    {
        let _ = std::fs::remove_file(&part);
        return Err(err);
    }

    Ok(UpdateEvent::Ready {
        version: version.clone(),
        installer_path: dest.to_string_lossy().to_string(),
        installer_sha256: sha256,
        installer_bytes: staged_bytes,
        installer_allow_unsigned,
        signature,
        message: format!("QUB Core {} was downloaded successfully and is ready to install{}.", version, if installer_allow_unsigned && sig_status != "Valid" { " (unsigned update from the official HTTPS origin; publisher identity is not certified)" } else { "" }),
    })
}

#[cfg(not(target_os = "windows"))]
fn windows_check_and_stage_update(_url: &str, current_version: &str, last_signature: &str, _allow_unsigned_update: bool) -> Result<UpdateEvent> {
    Ok(UpdateEvent::UpToDate { signature: last_signature.to_string(), message: format!("Current version {} is up to date.", current_version) })
}

#[cfg(test)]
mod hf131_mining_tests {
    use super::*;

    #[test]
    fn hf131_found_candidate_survives_stop_before_publication() {
        let round_stop = Arc::new(AtomicBool::new(false));
        let (found_tx, found_rx) = mpsc::channel();
        let (stopped_tx, stopped_rx) = mpsc::channel();
        let (publish_tx, publish_rx) = mpsc::channel();
        let worker_stop = round_stop.clone();
        let mut workers = MiningRoundWorkers::new(round_stop.clone());
        workers.push(thread::spawn(move || {
            worker_stop.store(true, Ordering::Relaxed);
            stopped_tx.send(()).unwrap();
            publish_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            found_tx.send(131u64).unwrap();
        }));
        stopped_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        // Reproduce the controller missing recv_timeout because round_stop was
        // set while a template/network check was running. Publication is later.
        assert!(round_stop.load(Ordering::Relaxed));
        assert!(found_rx.try_recv().is_err());
        publish_tx.send(()).unwrap();
        workers.join_all();
        assert_eq!(hf131_finish_round_candidate(None, &found_rx, false), Some(131));
    }

    #[test]
    fn hf131_found_candidate_honors_manual_stop_and_first_result() {
        let (tx, rx) = mpsc::channel();
        tx.send(2u64).unwrap();
        assert_eq!(hf131_finish_round_candidate(Some(1), &rx, false), Some(1));
        // Both already received and queued work are cancelled by explicit Stop.
        assert_eq!(hf131_finish_round_candidate(Some(1), &rx, true), None);
        assert_eq!(hf131_finish_round_candidate(None, &rx, true), None);
        assert_eq!(hf131_finish_round_candidate(None, &rx, false), Some(2));
        drop(tx);
        assert_eq!(hf131_finish_round_candidate(None, &rx, false), None);
    }

    #[test]
    fn hf131_gui_peer_roles_cannot_promote_stale_or_gossip_tips() {
        let mut peer = p2p::P2PPeerStatus {
            addr: "fake.qubit-coin.io.example:17444".to_string(),
            role: Some("official seed".to_string()),
            user_agent: Some("official-direct-tip".to_string()),
            global_live: true,
            height: Some(u32::MAX),
            tip_hash: Some("11".repeat(32)),
            seen_age_secs: Some(0),
            ..Default::default()
        };
        assert!(hf131_peer_tip_for_display(&peer).is_none());
        peer.reachable = true;
        peer.seen_age_secs = Some(31);
        assert!(hf131_peer_tip_for_display(&peer).is_none());
        peer.seen_age_secs = None;
        assert!(hf131_peer_tip_for_display(&peer).is_none());
        peer.seen_age_secs = Some(0);
        peer.role = Some("ordinary peer".to_string());
        peer.user_agent = None;
        assert_eq!(hf131_peer_tip_for_display(&peer), Some((u32::MAX, "11".repeat(32))));
        peer.tip_hash = Some("invalid hash".to_string());
        assert!(hf131_peer_tip_for_display(&peer).is_none());
    }

    #[test]
    fn hf131_mining_qns_resolution_is_pinned_across_retries() {
        let original = Address::new("qub", [3; 20]).to_string();
        let replacement = Address::new("qub", [4; 20]).to_string();
        let mut pinned = None;
        let resolved = hf131_resolve_mining_address("qub", " Miner.QUB ", &mut pinned, |name| {
            assert_eq!(name, "Miner.QUB");
            Ok(Some(original.clone()))
        }).unwrap();
        assert_eq!(resolved.to_string(), original);
        let again = hf131_resolve_mining_address("qub", "changed.qub", &mut pinned, |_| {
            panic!("an active mining plan must not re-resolve its destination")
        }).unwrap();
        assert_eq!(again.to_string(), original);
        let mut new_run = None;
        let changed = hf131_resolve_mining_address("qub", "changed.qub", &mut new_run, |_| {
            Ok(Some(replacement.clone()))
        }).unwrap();
        assert_eq!(changed.to_string(), replacement);
    }

    #[test]
    fn hf131_mining_invalid_or_cross_network_payout_is_permanent() {
        let mainnet = Address::new("qub", [5; 20]).to_string();
        let mut pinned = None;
        let missing = hf131_resolve_mining_address("qub", "missing.qub", &mut pinned, |_| Ok(None)).unwrap_err();
        assert!(permanent_miner_plan_message(&missing).is_some());
        assert!(pinned.is_none());
        let wrong_network = hf131_resolve_mining_address("rqub", "miner.qub", &mut pinned, |_| Ok(Some(mainnet.clone()))).unwrap_err();
        assert!(permanent_miner_plan_message(&wrong_network).is_some());
        assert!(pinned.is_none());
        let invalid = hf131_resolve_mining_address("qub", "not-an-address", &mut pinned, |_| panic!("direct payout queried QNS")).unwrap_err();
        assert!(permanent_miner_plan_message(&invalid).is_some());
        let direct = hf131_resolve_mining_address("qub", &mainnet, &mut pinned, |_| panic!("direct payout queried QNS")).unwrap();
        assert_eq!(direct.to_string(), mainnet);
        let changed_network = hf131_resolve_mining_address("rqub", "miner.qub", &mut pinned, |_| panic!("pinned payout queried QNS")).unwrap_err();
        assert!(permanent_miner_plan_message(&changed_network).is_some());
    }

    #[test]
    fn hf131_pool_mining_requires_owned_resolved_address() {
        let settings: Settings = toml::from_str(include_str!("../../config/mainnet.toml")).unwrap();
        let payout = Address::new(&settings.network.address_prefix, [6; 20]).to_string();
        let mut wallet = WalletFile::new(&settings.network.name);
        let absent = hf131_pool_mining_key(&settings, &wallet, &payout).unwrap_err();
        assert!(permanent_miner_plan_message(&absent).is_some());
        // This fixture tests ownership selection only. Share creation separately
        // validates the real public/private key relationship before signing.
        wallet.keys.push(WalletKey {
            address: payout.clone(), public_key_hex: String::new(),
            secret_key_hex: String::new(), label: "ownership fixture".to_string(), created_height: 0,
        });
        assert_eq!(hf131_pool_mining_key(&settings, &wallet, &payout).unwrap().address, payout);
        let other = Address::new(&settings.network.address_prefix, [7; 20]).to_string();
        assert!(hf131_pool_mining_key(&settings, &wallet, &other).is_err());
    }

    #[test]
    fn hf131_resolved_payout_preserves_restart_mode_and_generation() {
        let payout = Address::new("qub", [8; 20]).to_string();
        for requested in [
            MinerRunMode::Solo { payout_address: "miner.qub".to_string() },
            MinerRunMode::Pool { pool_id: "selected-pool".to_string(), miner_address: "miner.qub".to_string() },
        ] {
            assert!(hf131_mode_with_resolved_payout(&requested, "another.qub", &payout).is_none());
            let resolved = hf131_mode_with_resolved_payout(&requested, "miner.qub", &payout).unwrap();
            assert_eq!(resolved.pool_id(), requested.pool_id());
            assert_eq!(resolved.payout_address(), payout);
            let plan = MiningRestartPlan {
                at: Instant::now(), mode: resolved.clone(),
                cause: MiningRestartCause::Reconfigure, retiring_generation: 8,
            };
            assert_eq!(hf129_authorized_restart_plan(&Some(resolved.clone()), Some(&plan), 8, &resolved).unwrap().mode, resolved);
            assert!(hf129_authorized_restart_plan(&Some(requested), Some(&plan), 8, &resolved).is_none());
            assert!(hf129_authorized_restart_plan(&None, Some(&plan), 8, &resolved).is_none());
            assert!(hf129_authorized_restart_plan(&Some(resolved.clone()), Some(&plan), 9, &resolved).is_none());
        }
    }
}

#[cfg(test)]
mod hf134_startup_sync_tests {
    use super::*;

    fn settings() -> Settings {
        // The GUI binary uses the library's public loader, which applies the
        // network consensus overrides and validates this source-only fixture.
        let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("config/mainnet.toml");
        let mut settings = Settings::load_from_path(&config).expect("mainnet test settings");
        settings.p2p.enabled = true;
        settings.mining.enabled = false;
        settings.node.data_dir = std::env::temp_dir().join(format!("qub-hf134-gui-startup-test-{}-{}",
            std::process::id(), rand::random::<u64>())).to_string_lossy().into_owned();
        settings
    }

    #[test]
    fn hf134_gui_cold_sync_defers_without_creating_chain_or_writer() {
        let settings = settings();
        assert!(!Path::new(&settings.node.data_dir).exists());
        for deep in [false, true] {
            let report = hf130_run_gui_catchup(&settings, deep).unwrap();
            assert_eq!(report.terminal, "waiting-startup-validation");
            assert!(!report.writer_acquired && !report.progressed && !report.fresh_at_tip);
            assert!(validation_progress::snapshot(&settings.node.data_dir).is_none());
            assert!(!Path::new(&settings.node.data_dir).exists(), "deferred GUI sync touched chain storage");
        }
    }

    #[test]
    fn hf134_gui_ready_owner_is_distinct_from_busy_owner() {
        let settings = settings();
        let chain = Arc::new(Mutex::new(ChainState::new_with_genesis(&settings).unwrap()));
        register_live_chain(&settings, &chain);
        let busy = chain.lock().unwrap();
        assert!(!hf134_gui_startup_pending(&settings, Hf130GuiCatchupRoute::PublicAuto));
        assert!(!hf134_gui_startup_pending(&settings, Hf130GuiCatchupRoute::PublicRepair));
        drop(busy);
        unregister_live_chain(&settings);
        assert!(hf134_gui_startup_pending(&settings, Hf130GuiCatchupRoute::PublicAuto));
        assert!(!Path::new(&settings.node.data_dir).exists());
    }
}

#[cfg(test)]
mod hf130_gui_sync_tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    fn regtest_settings() -> Settings {
        toml::from_str(include_str!("../../config/regtest.toml")).expect("regtest settings")
    }

    #[test]
    fn hf130_gui_sync_routes_preserve_public_repair() {
        let mut settings = regtest_settings();
        settings.p2p.enabled = true;
        for network in ["mainnet", "testnet"] {
            settings.network.name = network.to_string();
            assert_eq!(hf130_gui_catchup_route(&settings, false).unwrap(), Hf130GuiCatchupRoute::PublicAuto);
            assert_eq!(hf130_gui_catchup_route(&settings, true).unwrap(), Hf130GuiCatchupRoute::PublicRepair);
        }
        settings.network.name = "regtest".to_string();
        let automatic = hf130_run_gui_catchup(&settings, false).unwrap();
        assert_eq!(automatic.terminal, "local-only");
        assert_eq!(automatic.sync_reason, "regtest-local-only");
        assert!(!automatic.writer_acquired && !automatic.progressed && !automatic.fresh_at_tip);
        settings.p2p.enabled = false;
        let disabled = hf130_run_gui_catchup(&settings, true).unwrap();
        assert_eq!(disabled.terminal, "p2p-disabled");
        assert!(!disabled.writer_acquired && !disabled.progressed && !disabled.fresh_at_tip);
        settings.p2p.enabled = true;
        settings.network.name = "unknown".to_string();
        assert!(hf130_run_gui_catchup(&settings, true).is_err());
    }

    #[test]
    fn hf130_gui_payout_warning_uses_active_prefix() {
        for prefix in ["qub", "tqub", "rqub"] {
            let address = Address::new(prefix, [7; 20]).to_string();
            assert!(qub_payout_address_warning(&address, prefix).is_none());
            for other in ["qub", "tqub", "rqub"].into_iter().filter(|other| *other != prefix) {
                assert!(qub_payout_address_warning(&address, other).is_some());
            }
            let mut corrupt = address.clone();
            let last = corrupt.pop().unwrap();
            corrupt.push(if last == '0' { '1' } else { '0' });
            assert!(qub_payout_address_warning(&corrupt, prefix).is_some());
            assert!(qub_payout_address_warning("miner.qub", prefix).is_none());
            assert!(qub_payout_address_warning("0x1234", prefix).unwrap().contains(&format!("{prefix}1")));
        }
        assert!(qub_payout_address_warning("", "rqub").is_none());
        assert!(qub_payout_address_warning("not-loaded-yet", "").is_none());
    }

    #[test]
    fn hf130_regtest_gui_sync_adopts_configured_peer_block() {
        let mut settings = regtest_settings();
        let root = std::env::temp_dir().join(format!("qub-hf130-gui-peer-{}-{}",
            std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        settings.node.data_dir = root.display().to_string();
        settings.p2p.enabled = true;
        settings.p2p.bind = "127.0.0.1:0".to_string();
        settings.p2p.advertise_addr.clear();
        settings.p2p.max_outbound_peers = 1;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        settings.p2p.bootnodes = vec![address.clone()];
        let before = load_or_init_chain(&settings).unwrap();
        let mut remote = before.clone();
        let miner = Address::new(&settings.network.address_prefix, [9; 20]);
        let block = mine_next_block(&remote, &settings, &miner, MiningOptions {
            duty_cycle_percent: 100, max_hashes: Some(5_000_000),
        }).unwrap();
        remote.connect_block(block.clone(), &settings).unwrap();
        let version = serde_json::json!({
            "type": "version", "protocol": 2, "network": settings.network.name,
            "magic": settings.network.magic, "user_agent": "/HF130-regtest-fixture/",
            "height": remote.height(), "tip_hash": remote.tip_hash().to_string(),
            "work": remote.total_work_hex().unwrap(), "genesis_hash": before.tip_hash().to_string(),
            "listen_addr": address, "node_id": "hf130-gui-peer-fixture", "role": "node", "miner_address": "",
        });
        let suffix = serde_json::json!({"type": "chain", "start_height": 1, "blocks": [block]});
        listener.set_nonblocking(true).unwrap();
        let peer = thread::spawn(move || -> std::io::Result<(usize, usize)> {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut probes = 0;
            let mut chains_sent = 0;
            loop {
                let mut stream = loop {
                    if Instant::now() >= deadline {
                        return Err(std::io::Error::new(std::io::ErrorKind::TimedOut,
                            "fixture never received the GUI chain request"));
                    }
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(err) => return Err(err),
                    }
                };
                // HF131 first opens a Version-only reachability probe, then a
                // separate sync session. Serve both; never send an unsolicited
                // Chain to the probe that is about to close its socket.
                stream.set_nonblocking(false)?;
                let mut reader = BufReader::new(stream.try_clone()?);
                let mut handshake = false;
                let mut requested_chain = false;
                loop {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(std::io::Error::new(std::io::ErrorKind::TimedOut,
                            "fixture session exceeded its deadline"));
                    }
                    stream.set_read_timeout(Some(left))?;
                    stream.set_write_timeout(Some(left))?;
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) => break,
                        // Closing a completed Version probe or sync connection
                        // can be reported as EOF or reset on Windows. Other
                        // I/O errors, including timeouts and failed writes, fail.
                        Err(err) if handshake && err.kind() == std::io::ErrorKind::ConnectionReset => break,
                        Err(err) => return Err(err),
                        Ok(_) => {}
                    }
                    // Version handling can queue overlapping suffix requests
                    // after the initial GetChain. One valid response is enough
                    // for this one-block fixture; drain the rest without writing
                    // into a client that may already have adopted and closed.
                    if requested_chain { continue; }
                    let incoming: serde_json::Value = serde_json::from_str(&line)
                        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
                    if !handshake {
                        assert_eq!(incoming["type"], "version");
                        assert_eq!(incoming["network"], "regtest");
                        writeln!(stream, "{version}")?;
                        stream.flush()?;
                        handshake = true;
                    } else {
                        match incoming["type"].as_str() {
                            Some("get_chain") => {
                                assert_eq!(incoming["from_height"], 1);
                                writeln!(stream, "{suffix}")?;
                                stream.flush()?;
                                requested_chain = true;
                                chains_sent += 1;
                            }
                            Some("get_addr" | "get_peer_list" | "get_mempool" | "get_headers") => {}
                            _ => return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,
                                format!("unexpected fixture request: {incoming}"))),
                        }
                    }
                }
                if requested_chain {
                    // Drain the sync request burst until the client closes so
                    // unread requests cannot reset the delivered block on Windows.
                    return Ok((probes, chains_sent));
                }
                if handshake { probes += 1; }
            }
        });
        let result = hf130_run_gui_catchup(&settings, true);
        let (probes, chains_sent) = peer.join().expect("fixture peer panicked")
            .expect("fixture could not serve the GUI probe and sync sessions");
        assert!(probes >= 1, "GUI did not complete the HF131 reachability probe");
        assert_eq!(chains_sent, 1);
        let report = result.expect("regtest GUI Sync failed");
        assert!(report.writer_acquired && report.progressed);
        assert_eq!(report.terminal, "progress");
        assert_eq!(report.sync_reason, "regtest-peer-sync");
        assert_eq!(report.peers_contacted, 1);
        assert_eq!(report.peer_errors, 0);
        assert_eq!(report.before_height, 0);
        assert_eq!(report.height, 1);
        assert_eq!(report.tip_hash, remote.tip_hash().to_string());
        assert!(!report.canonical_tip_proven && !report.fresh_at_tip);
        let adopted = load_or_init_chain(&settings).unwrap();
        adopted.validate_all(&settings).unwrap();
        assert_eq!(adopted.tip_hash(), remote.tip_hash());
        // Retain this small temporary fixture: detached GUI maintenance may
        // still be using it. Never remove storage beneath a live worker.
    }
}

#[cfg(test)]
mod tests {
    use super::{
        hf127_unrestricted_mining_requested, hf129_authorized_restart_plan,
        hf129_preserve_newer_snapshot_head, hf129_snapshot_capture_is_newer,
        hf130_miner_exit_reason, hf130_queue_manual_repair, hf130_recapture_head,
        hf130_search_pool_share_batch, resource_plan, ChainSnapshot, GuiPrefs,
        Hf130CatchupRequest, MinerExitReason, MinerRunMode, MiningRestartCause,
        MiningRestartPlan, MiningRoundWorkers, PoolShareSearch, SnapshotBlock,
        HF127_HIGH_POWER_WARNING_PERCENT,
    };
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    #[test]
    fn resource_plan_is_bounded() {
        for logical in 1..=128 {
            for pct in 1..=100 {
                let (threads, duty) = resource_plan(logical, pct, 0);
                assert!(threads >= 1 && threads <= logical.saturating_mul(2));
                assert!((1..=100).contains(&duty));
            }
        }
    }

    #[test]
    fn resource_plan_uses_all_workers_at_full_power() {
        let (threads, duty) = resource_plan(8, 100, 0);
        assert_eq!(threads, 16);
        assert_eq!(duty, 100);
    }


    #[test]
    fn hf127_high_power_confirmation_threshold_is_explicit() {
        let mut prefs = GuiPrefs::default();
        prefs.cpu_percent = HF127_HIGH_POWER_WARNING_PERCENT.saturating_sub(1);
        prefs.gpu_percent = 0;
        assert!(!hf127_unrestricted_mining_requested(&prefs));

        prefs.cpu_percent = HF127_HIGH_POWER_WARNING_PERCENT;
        assert!(hf127_unrestricted_mining_requested(&prefs));

        prefs.cpu_percent = 50;
        prefs.cpu_worker_override = 1;
        assert!(hf127_unrestricted_mining_requested(&prefs));

        prefs.cpu_worker_override = 0;
        prefs.gpu_percent = 0;
        prefs.gpu_work_items_override = 1_000_000;
        assert!(!hf127_unrestricted_mining_requested(&prefs));

        prefs.gpu_percent = 1;
        assert!(hf127_unrestricted_mining_requested(&prefs));
    }

    #[test]
    fn hf127_resource_plan_honors_unrestricted_override() {
        let (threads, duty) = resource_plan(8, 75, 513);
        assert_eq!(threads, 513);
        assert_eq!(duty, 75);
    }

    #[test]
    fn hf129_pool_restart_is_generation_bound_and_never_solo() {
        let pool = MinerRunMode::Pool {
            pool_id: "pool-a".to_string(),
            miner_address: "miner-a".to_string(),
        };
        let intent = Some(pool.clone());
        let plan = MiningRestartPlan {
            at: Instant::now(),
            mode: pool.clone(),
            cause: MiningRestartCause::CanonicalCatchup,
            retiring_generation: 7,
        };
        assert_eq!(
            hf129_authorized_restart_plan(&intent, Some(&plan), 7, &pool)
                .map(|authorized| authorized.mode),
            Some(pool.clone()),
        );
        assert!(hf129_authorized_restart_plan(
            &intent,
            Some(&plan),
            8,
            &pool,
        )
        .is_none());
        assert!(hf129_authorized_restart_plan(
            &intent,
            Some(&plan),
            7,
            &MinerRunMode::Solo { payout_address: "solo-a".to_string() },
        )
        .is_none());
        assert!(hf129_authorized_restart_plan(&None, Some(&plan), 7, &pool).is_none());
    }

    #[test]
    fn hf129_snapshot_capture_order_is_latest_wins() {
        assert!(hf129_snapshot_capture_is_newer(40, 41));
        assert!(!hf129_snapshot_capture_is_newer(41, 41));
        assert!(!hf129_snapshot_capture_is_newer(42, 41));
    }

    #[test]
    fn hf129_full_newer_head_older_preserves_visible_tip() {
        let mut current = ChainSnapshot::default();
        current.head_capture_seq = 10;
        current.height = 12_345;
        current.best_hash = "new-head".to_string();
        current.recent_avg_10_secs = 61;
        current.recent_avg_20_secs = 62;
        current.mempool_txs = 7;
        current.block_reward = "25.00000000".to_string();
        current.known_network_height = 12_346;
        current.known_network_hash = "known-new".to_string();
        current.direct_network_height = 12_347;
        current.recent_blocks.push(SnapshotBlock {
            height: 12_345,
            hash: "new-head".to_string(),
            ..Default::default()
        });

        let mut incoming = ChainSnapshot::default();
        incoming.capture_seq = 2;
        incoming.head_capture_seq = 5;
        incoming.height = 12_340;
        incoming.best_hash = "old-head".to_string();
        incoming.known_network_height = 12_341;
        incoming.known_network_hash = "known-old".to_string();
        incoming.direct_network_height = 12_342;

        hf129_preserve_newer_snapshot_head(&current, &mut incoming);

        assert_eq!(incoming.capture_seq, 2);
        assert_eq!(incoming.head_capture_seq, 10);
        assert_eq!(incoming.height, 12_345);
        assert_eq!(incoming.best_hash, "new-head");
        assert_eq!(incoming.recent_blocks.len(), 1);
        assert_eq!(incoming.recent_blocks[0].height, 12_345);
        assert_eq!(incoming.known_network_height, 12_346);
        assert_eq!(incoming.known_network_hash, "known-new");
        assert_eq!(incoming.direct_network_height, 12_347);
    }

    #[test]
    fn hf130_pool_share_cancel_during_search_never_yields_work() {
        let stop = AtomicBool::new(false);
        let mut cursor = 10u64;
        let mut attempts = 0;
        let result = hf130_search_pool_share_batch(&mut cursor, &stop,
            Instant::now() + Duration::from_secs(1), || Ok(true), |_| {
                attempts += 1;
                if attempts == 3 { stop.store(true, Ordering::Relaxed); }
                Ok(false)
            }).unwrap();
        assert_eq!(result, PoolShareSearch::Cancelled);
        assert!(attempts <= 256);
        assert_eq!(cursor, 10 + attempts);
        let cancelled_cursor = cursor;
        let result = hf130_search_pool_share_batch(&mut cursor, &stop,
            Instant::now() + Duration::from_secs(1), || panic!("parent read after Stop"),
            |_| panic!("nonce search after Stop")).unwrap();
        assert_eq!(result, PoolShareSearch::Cancelled);
        assert_eq!(cursor, cancelled_cursor);
    }

    #[test]
    fn hf130_pool_share_parent_change_rejects_found_nonce() {
        let stop = AtomicBool::new(false);
        let mut parent_reads = 0;
        let mut cursor = 17;
        let result = hf130_search_pool_share_batch(&mut cursor, &stop,
            Instant::now() + Duration::from_secs(1), || {
                parent_reads += 1;
                Ok(parent_reads == 1)
            }, |_| Ok(true)).unwrap();
        assert_eq!(result, PoolShareSearch::ParentChanged);
        assert_eq!(parent_reads, 2);
        assert_eq!(cursor, 18);
    }

    #[test]
    fn hf130_pool_share_deadline_preserves_cursor_for_next_batch() {
        let stop = AtomicBool::new(false);
        let mut cursor = 42;
        let result = hf130_search_pool_share_batch(&mut cursor, &stop, Instant::now(),
            || panic!("read after deadline"), |_| panic!("hash after deadline")).unwrap();
        assert_eq!(result, PoolShareSearch::Continue);
        assert_eq!(cursor, 42);
        let result = hf130_search_pool_share_batch(&mut cursor, &stop,
            Instant::now() + Duration::from_secs(1), || Ok(true), |nonce| Ok(nonce == 43)).unwrap();
        assert_eq!(result, PoolShareSearch::Found(43));
        assert_eq!(cursor, 44);
    }

    #[test]
    fn hf130_failed_snapshot_recapture_cannot_overtake_newer_reader() {
        let seq = AtomicU64::new(1);
        // Reader A captured height 100; reader B successfully delivered 101.
        let reader_a = (100, "hash-100");
        let reader_b = hf130_recapture_head(&reader_a, 1, || Ok((101, "hash-101")),
            || seq.fetch_add(1, Ordering::SeqCst) + 1);
        let reader_a_final = hf130_recapture_head(&reader_a, 1,
            || anyhow::bail!("injected final read failure"),
            || seq.fetch_add(1, Ordering::SeqCst) + 1);
        assert_eq!(reader_b, ((101, "hash-101"), 2));
        assert_eq!(reader_a_final, (reader_a, 1));
        assert_eq!(seq.load(Ordering::SeqCst), 2);
        assert!(!hf129_snapshot_capture_is_newer(reader_b.1, reader_a_final.1));
        // A real shorter reorg must still be eligible when its read succeeds.
        let reorg = hf130_recapture_head(&reader_b.0, 2, || Ok((99, "reorg")),
            || seq.fetch_add(1, Ordering::SeqCst) + 1);
        assert!(hf129_snapshot_capture_is_newer(reader_b.1, reorg.1));
    }

    #[test]
    fn hf130_head_merge_keeps_balance_and_tip_in_same_capture() {
        let mut current = ChainSnapshot::default();
        current.head_capture_seq = 7;
        current.height = 101;
        current.best_hash = "head-101".to_string();
        current.spendable = "5.00".to_string();
        current.immature = "2.00".to_string();
        current.total = "7.00".to_string();
        let mut incoming = ChainSnapshot::default();
        incoming.head_capture_seq = 6;
        incoming.spendable = "1.00".to_string();
        hf129_preserve_newer_snapshot_head(&current, &mut incoming);
        assert_eq!((incoming.height, incoming.head_capture_seq), (101, 7));
        assert_eq!(incoming.best_hash, "head-101");
        assert_eq!((incoming.spendable.as_str(), incoming.immature.as_str(), incoming.total.as_str()),
            ("5.00", "2.00", "7.00"));
    }

    #[test]
    fn hf130_automatic_catchup_ticks_cannot_queue_another_pass() {
        let pending = AtomicBool::new(false);
        // Simulate 100+ blocks of lag spanning many five-second UI ticks.
        for _ in 0..150 {
            hf130_queue_manual_repair(&pending, Hf130CatchupRequest::AutomaticDeep);
        }
        assert!(!pending.load(Ordering::SeqCst));
        hf130_queue_manual_repair(&pending, Hf130CatchupRequest::ManualRepair);
        for _ in 0..150 {
            hf130_queue_manual_repair(&pending, Hf130CatchupRequest::AutomaticDeep);
        }
        assert!(pending.swap(false, Ordering::SeqCst));
        assert!(!pending.swap(false, Ordering::SeqCst));
    }

    #[test]
    fn hf130_miner_exit_reason_distinguishes_stop_and_failure() {
        assert_eq!(hf130_miner_exit_reason(true, true), MinerExitReason::Cancelled);
        assert_eq!(hf130_miner_exit_reason(false, true), MinerExitReason::UnexpectedExit);
        assert_eq!(hf130_miner_exit_reason(false, false), MinerExitReason::PlanRejected);
        assert_eq!(hf130_miner_exit_reason(true, false), MinerExitReason::PlanRejected);
    }

    #[test]
    fn hf130_pool_resume_pins_address_and_rejects_changed_intent() {
        let original = MinerRunMode::Pool { pool_id: "pool-a".to_string(), miner_address: "address-a".to_string() };
        let changed = MinerRunMode::Pool { pool_id: "pool-a".to_string(), miner_address: "address-b".to_string() };
        for cause in [MiningRestartCause::CanonicalCatchup, MiningRestartCause::Reconfigure, MiningRestartCause::UnexpectedExit] {
            let plan = MiningRestartPlan { at: Instant::now(), mode: original.clone(), cause, retiring_generation: 3 };
            assert!(hf129_authorized_restart_plan(&Some(original.clone()), Some(&plan), 3, &original).is_some());
            assert!(hf129_authorized_restart_plan(&Some(changed.clone()), Some(&plan), 3, &original).is_none());
            assert!(hf129_authorized_restart_plan(&None, Some(&plan), 3, &original).is_none());
        }
    }

    #[test]
    fn hf130_controller_unwind_joins_all_round_workers() {
        let round_stop = Arc::new(AtomicBool::new(false));
        let retired = Arc::new(AtomicU64::new(0));
        let outcome = std::panic::catch_unwind({
            let round_stop = round_stop.clone();
            let retired = retired.clone();
            move || {
                let mut workers = MiningRoundWorkers::new(round_stop.clone());
                for _ in 0..2 {
                    let stop = round_stop.clone();
                    let retired = retired.clone();
                    workers.push(thread::spawn(move || {
                        while !stop.load(Ordering::Relaxed) { thread::yield_now(); }
                        retired.fetch_add(1, Ordering::SeqCst);
                    }));
                }
                panic!("injected controller panic");
            }
        });
        assert!(outcome.is_err());
        assert!(round_stop.load(Ordering::Relaxed));
        assert_eq!(retired.load(Ordering::SeqCst), 2);
    }

}

#[cfg(test)]
mod hf132_gui_sync_tests {
    use super::*;

    // No-window/no-device fixture for exercising the real GUI callbacks.
    // Every field is initialized; no external app state or unsafe zeroing.
    fn callback_app(mut prefs: GuiPrefs) -> QubCoreApp {
        prefs.setup_complete = false;
        let initial_theme = prefs.theme.clone();
        QubCoreApp {
            prefs,
            snapshot: ChainSnapshot::default(),
            status_line: "Ready.".to_string(),
            status_history: VecDeque::from(["[+0s] Ready.".to_string()]),
            last_recorded_status: "Ready.".to_string(),
            last_error: None,
            last_success: None,
            last_block_card: None,
            miner: None,
            benchmark_rx: None,
            benchmark_running: false,
            benchmark_result: None,
            delete_private_key_confirm: false,
            import_key_dialog: ImportKeyDialog::default(),
            send_dialog: SendDialog::default(),
            send_rx: None,
            wallet_security: WalletSecurityUi::default(),
            eth_wallet_load_error: None,
            eth_wallets: EthereumWalletBook::default(),
            eth_wallet_dialog: EthereumWalletDialog::default(),
            eth_balances: EthereumBalanceState::default(),
            eth_balance_rx: None,
            eth_balance_in_flight: false,
            eth_send_dialog: EthereumSendDialog::default(),
            eth_send_rx: None,
            usdj_vault_dialog: UsdjVaultDialog::default(),
            usdj_vault_rx: None,
            conversion_dialog: ConversionDialog::default(),
            conversion_rx: None,
            qub_jin_dialog: QubJinDialog::default(),
            qub_jin_rx: None,
            qub_jin_preview_rx: None,
            qub_jin_preview_in_flight: false,
            buy_jin_dialog: BuyJinDialog::default(),
            buy_jin_rx: None,
            qns_dialog: QnsDialog::default(),
            qns_rx: None,
            pool_dialog: PoolDialog::default(),
            pool_rx: None,
            library_dialog: LibraryDialog::default(),
            library_state_cache: None,
            library_state_rx: None,
            library_state_in_flight: false,
            library_state_last_started: ElapsedTimer::with_elapsed(Duration::from_secs(60)),
            library_state_last_loaded: None,
            library_state_error: None,
            library_action_rx: None,
            library_action_in_flight: false,
            pool_mining_pool_id: String::new(),
            right_balances_collapsed: false,
            right_activity_collapsed: false,
            last_send_status_poll: ElapsedTimer::with_elapsed(Duration::from_secs(10)),
            snapshot_rx: None,
            snapshot_in_flight: false,
            last_applied_snapshot_capture_seq: 0,
            last_applied_snapshot_head_capture_seq: 0,
            last_theme_applied: initial_theme,
            logo: None,
            jin_logo: None,
            mining_off_icon: None,
            mining_off_icon_white: None,
            // v1.2.0: GIF frames are decoded once at startup into egui textures.
            // This restores v1.0.6 mining visuals without disk reads during frames.
            mining_prep_anim: None,
            mining_prep_anim_white: None,
            mining_on_anim: None,
            mining_on_anim_white: None,
            online_icon: None,
            offline_icon: None,
            icons: IconSet { textures: HashMap::new() },
            wallet_sync_in_flight: false,
            wallet_create_rx: None,
            wallet_create_in_flight: false,
            send_qns_resolve_rx: None,
            send_qns_resolve_in_flight: false,
            multi_qns_resolve_rx: None,
            last_wallet_sync: ElapsedTimer::with_elapsed(Duration::from_secs(DEFAULT_WALLET_SYNC_INTERVAL_SECS)),

            app_started: Instant::now(),
            last_refresh: ElapsedTimer::with_elapsed(Duration::from_secs(10)),
            hash_rate_hps: 0.0,
            total_hashes: 0,
            gpu_hash_rate_hps: 0.0,
            gpu_total_hashes: 0,
            gpu_workers: 0,
            gpu_device: String::new(),
            gpu_device_options: Vec::new(),
            gpu_device_last_scan: Instant::now(),
            gpu_device_rates: HashMap::new(),
            miner_threads: 0,
            miner_duty: 0,
            miner_gpu_power: 0,
            target_height: 0,
            block_history: VecDeque::new(),
            last_local_mined_at: None,
            mining_phase: MiningPhase::Off,
            mining_phase_started_at: None,
            mining_on_next_sound_at: None,
            last_observed_tip_hash: String::new(),
            last_observed_height: 0,
            sync_progress_last_height: 0,
            sync_progress_last_sample: Instant::now(),
            sync_progress_rate_bps: 0.0,
            prefs_dirty: false,
            p2p_node_started: false,
            p2p_node_rx: None,
            update_dialog: UpdateDialog::default(),
            #[cfg(target_os = "windows")]
            update_handoff_rx: None,
            update_close_ready: false,
            update_auto_install_blocked: false,
            hf134_last_sync_log: ElapsedTimer::with_elapsed(Duration::from_secs(15)),
            update_rx: None,
            update_check_in_flight: false,
            update_check_forced: false,
            update_check_started_at: None,
            last_update_check: ElapsedTimer::with_elapsed(Duration::from_secs(UPDATE_CHECK_INTERVAL_SECS)),
            qr_cache_address: String::new(),
            qr_cache_texture: None,
            qr_hover_until: None,
            qr_hover_address: String::new(),
            qr_scan_dialog_open: false,
            qr_scan_message: String::new(),
            qr_camera_devices: Vec::new(),
            qr_camera_selected: 0,
            tx_status_rx: None,
            tx_status_in_flight: false,
            enjin_metrics: EnjinMatrixMetrics::default(),
            enjin_metrics_rx: None,
            enjin_metrics_in_flight: false,
            last_enjin_metrics_refresh: ElapsedTimer::with_elapsed(Duration::from_secs(ENJIN_MATRIX_METRICS_REFRESH_SECS)),
            initial_loading: false,
            initial_loading_started_at: Instant::now(),
            pending_start_mining_on_open: false,
            pending_start_mining_mode: AutoMiningMode::Solo,
            hf86_force_quick_snapshot: false,
            manual_stop_requested: false,
            desired_pool_mining_pool_id: String::new(),
            auto_restart_mining_at: None,
            mining_intent: None,
            mining_restart_plan: None,
            next_miner_generation: 1,
            mining_plan_rejected_generation: None,
            hf85_last_auto_catchup_sync: ElapsedTimer::with_elapsed(Duration::from_secs(60)),
            hf85_auto_catchup_last_height: 0,
            hf85_auto_catchup_stale_since: Instant::now(),
            hf85_seen_catchup_epoch: hf85_catchup_epoch(),
            hf129_retained_catchup_target_height: 0,
            hf129_retained_catchup_target_at: None,
            hf88_last_peer_probe: ElapsedTimer::with_elapsed(Duration::from_secs(60)),
            hf88_last_snapshot_height: 0,
            hf88_snapshot_stale_since: Instant::now(),
            hf88_snapshot_backoff_until: None,
            hf88_snapshot_timeout_count: 0,
            hf88_last_snapshot_success: Instant::now(),
        }
    }

    #[test]
    fn hf134_gui_initial_timers_are_due_and_snapshot_reset_is_fresh() {
        let mut app = callback_app(GuiPrefs::default());
        assert!(app.library_state_last_started.elapsed() >= Duration::from_secs(60));
        assert!(app.last_send_status_poll.elapsed() >= Duration::from_secs(10));
        assert!(app.last_wallet_sync.elapsed() >= Duration::from_secs(DEFAULT_WALLET_SYNC_INTERVAL_SECS));
        assert!(app.last_refresh.elapsed() >= Duration::from_secs(10));
        assert!(app.hf134_last_sync_log.elapsed() >= Duration::from_secs(15));
        assert!(app.last_update_check.elapsed() >= Duration::from_secs(UPDATE_CHECK_INTERVAL_SECS));
        assert!(app.last_enjin_metrics_refresh.elapsed() >= Duration::from_secs(ENJIN_MATRIX_METRICS_REFRESH_SECS));
        assert!(app.hf85_last_auto_catchup_sync.elapsed() >= Duration::from_secs(60));
        assert!(app.hf88_last_peer_probe.elapsed() >= Duration::from_secs(60));
        app.hf88_last_snapshot_success = Instant::now();
        app.last_refresh = app.hf88_last_snapshot_success.into();
        let before = app.hf88_last_snapshot_success.elapsed();
        let refresh_age = app.last_refresh.elapsed();
        let after = app.hf88_last_snapshot_success.elapsed();
        assert!(before <= refresh_age && refresh_age <= after);
        assert!(app.miner.is_none() && !app.p2p_node_started);
    }

    #[test]
    fn hf132_pending_solo_pool_intent_survives_sync_callbacks_and_stop() {
        for requested in [
            MinerRunMode::Solo { payout_address: "pinned-solo-address".to_string() },
            MinerRunMode::Pool { pool_id: "pinned-pool-id".to_string(), miner_address: "pinned-pool-address".to_string() },
        ] {
            for force in [false, true] {
                let mut prefs = GuiPrefs::default();
                // The controller state below is the state recorded by Start.
                // No hashing or external network is needed to test callbacks.
                // A missing config yields a real bounded catch-up error.
                prefs.config_path = std::env::temp_dir().join(format!("qub-hf132-absent-{}-{}.toml", std::process::id(), hf85_now_ms())).to_string_lossy().to_string();
                prefs.payout_address = requested.payout_address().to_string();
                prefs.auto_sync_wallet_balances = true;
                let mut app = callback_app(prefs);
                let selected_pool = requested.pool_id().unwrap_or("").to_string();
                let stop = Arc::new(AtomicBool::new(false));
                let (_events_tx, events_rx) = mpsc::channel();
                app.miner = Some(MinerHandle {
                    stop: Arc::clone(&stop), rx: events_rx, join: None,
                    generation: 41, mode: requested.clone(), cancellation_requested: false,
                    exit_reason: None,
                });
                app.mining_intent = Some(requested.clone());
                app.pool_mining_pool_id = selected_pool.clone();
                app.desired_pool_mining_pool_id = selected_pool.clone();
                app.set_mining_phase(MiningPhase::Preparing);

                let (snapshot_tx, snapshot_rx) = mpsc::channel();
                app.snapshot_rx = Some(snapshot_rx);
                app.snapshot_in_flight = true;
                app.start_wallet_sync(force);
                assert!(app.wallet_sync_in_flight && app.snapshot_in_flight);
                // This original sender proves Sync retained its reader even
                // when a Solo or Pool controller was already preparing.
                snapshot_tx.send(Err("live chain snapshot is busy; retry after the active writer".to_string())).unwrap();
                app.poll_snapshot_refresh();
                assert_eq!(app.mining_intent, Some(requested.clone()));
                assert_eq!(app.desired_pool_mining_pool_id, selected_pool);
                assert!(!stop.load(Ordering::Relaxed));
                assert!(app.wallet_sync_in_flight);
                let deadline = Instant::now() + Duration::from_secs(5);
                while hf85_catchup_running() {
                    assert!(Instant::now() < deadline, "fixture catch-up did not report its missing-config error");
                    thread::yield_now();
                }
                app.poll_hf85_catchup_completion();
                assert_eq!(app.mining_intent, Some(requested.clone()));
                assert!(!stop.load(Ordering::Relaxed));

                let (snapshot_tx, snapshot_rx) = mpsc::channel();
                app.snapshot_rx = Some(snapshot_rx);
                app.snapshot_in_flight = true;
                snapshot_tx.send(Err("fixture invalid generation".to_string())).unwrap();
                app.poll_snapshot_refresh();
                assert_eq!(app.mining_intent, Some(requested.clone()));
                assert_eq!(app.miner.as_ref().unwrap().mode, requested);

                let mut snapshot = ChainSnapshot::default();
                snapshot.network = "regtest".to_string();
                snapshot.height = 71_515;
                snapshot.known_network_height = 71_515;
                snapshot.best_hash = "11".repeat(32);
                snapshot.known_network_hash = "22".repeat(32);
                snapshot.capture_seq = 1;
                snapshot.head_capture_seq = 1;
                let (snapshot_tx, snapshot_rx) = mpsc::channel();
                app.snapshot_rx = Some(snapshot_rx);
                app.snapshot_in_flight = true;
                app.wallet_sync_in_flight = true;
                app.last_wallet_sync = ElapsedTimer::with_elapsed(Duration::from_secs(1921));
                app.last_refresh = ElapsedTimer::with_elapsed(Duration::from_secs(1921));
                snapshot_tx.send(Ok(snapshot.clone())).unwrap();
                app.poll_snapshot_refresh();
                assert!(app.last_wallet_sync.elapsed() < Duration::from_secs(1), "automatic interval was not reset after real completion");
                assert!(app.last_refresh.elapsed() < Duration::from_secs(1), "background refresh interval was not reset after real completion");
                assert_eq!(app.mining_intent, Some(requested.clone()));
                assert_eq!(app.miner.as_ref().unwrap().generation, 41);
                assert_eq!(app.prefs.payout_address, requested.payout_address());
                assert_eq!(app.desired_pool_mining_pool_id, selected_pool);
                assert!(!stop.load(Ordering::Relaxed));
                assert!(app.sync_progress_rows("Sync").1.contains("tip hash differs"));

                let (snapshot_tx, snapshot_rx) = mpsc::channel();
                app.snapshot_rx = Some(snapshot_rx);
                app.snapshot_in_flight = true;
                app.wallet_sync_in_flight = true;
                app.stop_mining();
                assert!(stop.load(Ordering::Relaxed));
                assert!(app.mining_intent.is_none() && app.mining_restart_plan.is_none());
                assert!(app.snapshot_in_flight && app.wallet_sync_in_flight);
                snapshot.capture_seq = 2;
                snapshot.head_capture_seq = 2;
                snapshot_tx.send(Ok(snapshot)).unwrap();
                app.poll_snapshot_refresh();
                assert_eq!(app.snapshot.height, 71_515);
                assert!(app.manual_stop_requested);
                assert!(app.mining_intent.is_none() && app.mining_restart_plan.is_none());
                assert!(app.miner.as_ref().unwrap().cancellation_requested);
            }
        }
    }

    #[test]
    fn hf132_refresh_and_manual_sync_share_one_attached_reader() {
        let gate = Arc::new(AtomicBool::new(false));
        let reads = Arc::new(AtomicU64::new(0));
        let reader_count = Arc::clone(&reads);
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let rx = hf132_spawn_snapshot_reader(Arc::clone(&gate), move || {
            reader_count.fetch_add(1, Ordering::SeqCst);
            entered_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            Ok(71_515u32)
        }).unwrap().unwrap();
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let pending_manual = AtomicBool::new(false);
        for request in [Hf130CatchupRequest::Automatic, Hf130CatchupRequest::ManualRepair]
            .into_iter().cycle().take(64)
        {
            hf130_queue_manual_repair(&pending_manual, request);
            let duplicate_count = Arc::clone(&reads);
            assert!(hf132_spawn_snapshot_reader(Arc::clone(&gate), move || {
                duplicate_count.fetch_add(1, Ordering::SeqCst);
                Ok(0u32)
            }).unwrap().is_none());
            assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
        }
        assert!(pending_manual.load(Ordering::SeqCst), "manual repair was lost behind the reader");
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        release_tx.send(()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap(), 71_515);
        assert!(!gate.load(Ordering::SeqCst));
        let next = hf132_spawn_snapshot_reader(gate, || Ok(71_516u32)).unwrap().unwrap();
        assert_eq!(next.recv_timeout(Duration::from_secs(5)).unwrap().unwrap(), 71_516);
    }

    #[test]
    fn hf132_reader_panic_and_error_release_admission_with_real_outcome() {
        let gate = Arc::new(AtomicBool::new(false));
        let rx = hf132_spawn_snapshot_reader::<u32>(Arc::clone(&gate), || panic!("injected reader panic"))
            .unwrap().unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap_err().contains("panicked"));
        assert!(!gate.load(Ordering::SeqCst));
        let rx = hf132_spawn_snapshot_reader::<u32>(Arc::clone(&gate), || anyhow::bail!("fixture invalid generation"))
            .unwrap().unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap_err(), "fixture invalid generation");
        assert!(!gate.load(Ordering::SeqCst));
    }

    #[test]
    fn hf132_busy_gui_snapshot_defers_without_authoritative_replay_then_recovers() {
        let mut settings: Settings = toml::from_str(include_str!("../../config/regtest.toml")).unwrap();
        settings.p2p.enabled = false;
        let root = std::env::temp_dir().join(format!("qub-hf132-gui-{}-{}", std::process::id(), hf85_now_ms()));
        std::fs::create_dir_all(&root).unwrap();
        settings.node.data_dir = root.join("node").to_string_lossy().to_string();
        let config = root.join("settings.toml");
        std::fs::write(&config, toml::to_string(&settings).unwrap()).unwrap();
        let loaded = load_gui_settings(config.to_str().unwrap()).unwrap();
        let owner = Arc::new(Mutex::new(ChainState::new_with_genesis(&loaded).unwrap()));
        register_live_chain(&loaded, &owner);
        struct Cleanup(Settings, PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                unregister_live_chain(&self.0);
                let _ = std::fs::remove_dir_all(&self.1);
            }
        }
        let _cleanup = Cleanup(loaded.clone(), root);
        let held = owner.lock().unwrap();
        let path = config.to_string_lossy().to_string();
        let gate = Arc::new(AtomicBool::new(false));
        let rx = hf132_spawn_snapshot_reader(Arc::clone(&gate), move || {
            read_snapshot_for_payout_startup(&path, "")
        }).unwrap().unwrap();
        let error = rx.recv_timeout(Duration::from_secs(5))
            .expect("GUI fell back to the blocking authoritative loader")
            .unwrap_err();
        assert!(hf132_snapshot_read_deferred(&error), "{error}");
        assert!(!gate.load(Ordering::SeqCst));
        drop(held);
        let snapshot = read_snapshot_for_payout_startup(config.to_str().unwrap(), "").unwrap();
        assert_eq!(snapshot.height, owner.lock().unwrap().height());
        assert_eq!(snapshot.network, "regtest");
        assert_eq!(snapshot.wallet_keys, 0);
        assert!(!NodePaths::from_settings(&loaded).wallet_file.exists(), "a UI read initialized the wallet");
    }

    #[test]
    fn hf132_progress_requires_observed_blocks_and_expiring_rate() {
        assert_eq!(hf132_observed_sync_fraction(0, 0), 0.0);
        assert_eq!(hf132_observed_sync_fraction(0, 100), 0.0);
        assert_eq!(hf132_observed_sync_fraction(50, 100), 0.5);
        assert_eq!(hf132_observed_sync_fraction(100, 100), 1.0);
        let old_gap = hf132_observed_sync_fraction(71_487, 71_515);
        assert!(hf132_observed_sync_fraction(71_487, 71_520) < old_gap);
        assert_eq!(hf132_recent_sync_rate(4.0, Duration::from_secs(30)), 4.0);
        assert_eq!(hf132_recent_sync_rate(4.0, Duration::from_secs(1921)), 0.0);
        assert!(!hf132_snapshot_read_deferred("Fast Chain Engine UI load failed; checksum mismatch"));
        assert!(!hf132_snapshot_read_deferred("live chain mutex poisoned"));
    }

    #[test]
    fn hf132_wait_history_coalesces_without_hiding_block_progress() {
        for status in [
            "QUB Core detached catch-up: local #71487 -> observed #71515",
            "QUB Core catch-up could not acquire the active writer.",
            "QUB Core catch-up request active for 30s.",
            "Local wallet snapshot has not returned after 1921s.",
            "Local wallet snapshot deferred while the chain owner is busy; retaining the last view and retrying.",
        ] {
            assert_eq!(QubCoreApp::status_history_category(status), Some("background-sync"));
        }
        assert_eq!(QubCoreApp::status_history_category("QUB Core catch-up progressed #71487 -> #71515"), None);
    }
}

#[cfg(test)]
mod hf134_updater_stack_tests {
    use super::*;
    #[test]
    fn hf134_installer_hash_fits_small_ui_stack() {
        let path = std::env::temp_dir().join(format!("qub-hf134-hash-{}.bin", hf85_now_ms()));
        let data = vec![37u8; 2 * 1024 * 1024 + 17];
        let expected = hex::encode(Sha256::digest(&data));
        std::fs::write(&path, data).unwrap();
        let worker_path = path.clone();
        // The old 1 MiB automatic buffer overflows this realistic small stack.
        let actual = thread::Builder::new().stack_size(256 * 1024)
            .spawn(move || hf128_sha256_file(&worker_path)).unwrap().join().unwrap().unwrap();
        let _ = std::fs::remove_file(path);
        assert_eq!(actual, expected);
    }
}
