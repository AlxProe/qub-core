//! Full Core startup/render/security integration in a marked disposable directory.
//! Debug-only Cargo feature, refused in release profiles; never a public executable.
use super::*;
use qubd::wallet_vault::{self as vault, State};
use std::io::Write;

const MARKER: &str = "QUB-CORE-INTEGRATION-REVIEW.json";
const PURPOSE: &str = "qub-full-core-synthetic-integration";
const PASS: &str = "Public QUB fixture only 2026!";

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}
fn reject_links(path: &Path) -> Result<()> {
    for ancestor in path.ancestors() {
        let meta = match std::fs::symlink_metadata(ancestor) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        if meta.file_type().is_symlink() { anyhow::bail!("Linked fixture path refused") }
        #[cfg(windows)] {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 { anyhow::bail!("Reparse fixture path refused") }
        }
    }
    Ok(())
}
fn root_checked(raw: &Path) -> Result<PathBuf> {
    if std::env::var("COMPUTERNAME").unwrap_or_default().eq_ignore_ascii_case("XPROE") {
        anyhow::bail!("The validator laptop must not run this review")
    }
    if !raw.is_absolute() { anyhow::bail!("An explicit absolute fixture directory is required") }
    reject_links(raw)?;
    reject_links(&raw.join(MARKER))?;
    let marker: serde_json::Value = serde_json::from_slice(&std::fs::read(raw.join(MARKER))?)?;
    if marker["schema"] != 1 || marker["purpose"] != PURPOSE { anyhow::bail!("Missing fixture ownership marker") }
    let root = raw.canonicalize()?;
    let declared = marker["root"].as_str().context("Fixture root missing")?;
    if Path::new(declared).canonicalize()? != root { anyhow::bail!("Fixture marker root mismatch") }
    for relative in ["config/mainnet.toml", "data", "data/mainnet", "data/mainnet/wallet.json", "data/mainnet/wallet.json.vault", "data/ethereum-wallets.json", "data/ethereum-wallets.json.vault", "data/qub-core-gui-settings.json"] {
        reject_links(&root.join(relative))?;
    }
    Ok(root)
}
fn fixture_native(settings: &Settings) -> WalletFile {
    let mut wallet = WalletFile::new("mainnet");
    for byte in [73u8, 74] {
        let secret = SecretKey::from_slice(&[byte; 32]).unwrap();
        let public = public_key_from_secret(&secret);
        wallet.keys.push(WalletKey {
            address: address_from_public_key(&settings.network.address_prefix, &public).to_string(),
            public_key_hex: hex::encode(public.serialize()), secret_key_hex: hex::encode(secret.secret_bytes()),
            label: "PUBLIC TEST FIXTURE - NEVER FUND".into(), created_height: 0,
        });
    }
    wallet.default_index = Some(0);
    wallet
}
fn fixture_eth() -> EthereumWalletBook {
    let mut book = EthereumWalletBook::default();
    book.rpc_url = "http://127.0.0.1:1".into();
    for byte in [75u8, 76] {
        let secret = SecretKey::from_slice(&[byte; 32]).unwrap();
        book.wallets.push(EthereumWalletEntry {
            address: ethereum_address_from_secret(&secret), private_key_hex: hex::encode(secret.secret_bytes()),
            label: "PUBLIC TEST FIXTURE - NEVER FUND".into(), created_unix: 0,
        });
    }
    book
}
fn checked_settings(root: &Path) -> Result<Settings> {
    let settings = load_gui_settings(root.join("config/mainnet.toml").to_str().context("Config encoding")?)?;
    if settings.network.name != "mainnet" || settings.p2p.enabled || !settings.p2p.bootnodes.is_empty()
        || settings.rpc.enabled || settings.mining.enabled
        || Path::new(&settings.node.data_dir).canonicalize()? != root.join("data/mainnet").canonicalize()? {
        anyhow::bail!("Fixture isolation settings changed")
    }
    Ok(settings)
}
fn prepare(root: &Path) -> Result<()> {
    // This command is invoked only for a newly installed, marked fixture.
    let mut settings: Settings = toml::from_str(include_str!("../../../config/mainnet.toml"))?;
    settings.node.data_dir = root.join("data/mainnet").to_string_lossy().to_string();
    settings.p2p.enabled = false; settings.p2p.bootnodes.clear();
    settings.rpc.enabled = false; settings.mining.enabled = false;
    std::fs::create_dir(root.join("data"))?;
    std::fs::create_dir(root.join("data/mainnet"))?;
    let native = fixture_native(&settings);
    write_new(&NodePaths::from_settings(&settings).wallet_file, &serde_json::to_vec_pretty(&native)?)?;
    write_new(&ethereum_wallet_file_path(), &serde_json::to_vec_pretty(&fixture_eth())?)?;
    std::fs::write(root.join("config/mainnet.toml"), toml::to_string_pretty(&settings)?)?;
    let mut prefs = GuiPrefs::default();
    prefs.config_path = root.join("config/mainnet.toml").to_string_lossy().to_string();
    prefs.payout_address = native.default_address().unwrap().to_string();
    prefs.setup_complete = true;
    prefs.start_mining_on_open = false; prefs.start_mining_after_update_restart = false;
    prefs.hf105_auto_restart_default_applied = true;
    prefs.auto_check_updates = false; prefs.auto_download_updates = false; prefs.auto_install_updates = false;
    prefs.sound_enabled = false; prefs.network_sound_enabled = false; prefs.mining_loop_sound_enabled = false;
    prefs.auto_sync_wallet_balances = false; prefs.auto_start_windows = false;
    prefs.cpu_percent = 10; prefs.gpu_percent = 0;
    write_new(&app_write_path(PREFS_FILE), &serde_json::to_vec_pretty(&prefs)?)?;
    let _ = load_or_init_chain(&settings)?;
    let _ = checked_settings(root)?;
    Ok(())
}
fn assert_public_identity(core: &QubCoreApp, settings: &Settings) -> Result<()> {
    let expected = fixture_native(settings);
    let wallet = load_wallet(settings, true)?;
    if wallet.default_index != Some(0) || wallet.keys.len() != 2 || wallet.keys.iter().zip(&expected.keys).any(|(a,b)|a.address != b.address || a.public_key_hex != b.public_key_hex || !a.secret_key_hex.is_empty()) {
        anyhow::bail!("QUB public wallet identity mismatch or private key in public view")
    }
    let expected = fixture_eth();
    if core.eth_wallets.wallets.len() != 2 || core.eth_wallets.selected_index != 0
        || core.eth_wallets.wallets.iter().zip(&expected.wallets).any(|(a,b)|a.address != b.address || !a.private_key_hex.is_empty()) {
        anyhow::bail!("Ethereum public wallet identity mismatch or private key in GUI view")
    }
    Ok(())
}
fn assert_full_identity(core: &QubCoreApp, settings: &Settings) -> Result<()> {
    require_native_wallet_unlocked(settings)?;
    let wallet = load_wallet(settings, false)?;
    if wallet.keys.iter().zip(&fixture_native(settings).keys).any(|(a,b)|a.secret_key_hex != b.secret_key_hex) { anyhow::bail!("QUB authenticated keys changed") }
    let signing = core.selected_ethereum_signing_wallet()?;
    if signing.private_key_hex != fixture_eth().wallets[0].private_key_hex { anyhow::bail!("Ethereum signing selection changed") }
    assert_public_identity(core, settings)
}
fn assert_locked(core: &QubCoreApp, settings: &Settings) -> Result<()> {
    if wallet_security_state(settings)? != State::Locked || integration_eth_state()? != State::Locked
        || require_native_wallet_unlocked(settings).is_ok() || core.selected_ethereum_signing_wallet().is_ok() {
        anyhow::bail!("Locked Core still allows signing access")
    }
    assert_public_identity(core, settings)
}

#[derive(Serialize)]
struct Receipt {
    schema: u32, version: String, phase: u8, status: String,
    full_core_constructed: bool, first_local_snapshot: bool, logo_loaded: bool,
    public_views_redacted: bool, authenticated_keys_preserved: bool,
    locked_signing_rejected: bool, mining_scope_enforced: bool, reopened_locked: bool,
    visual_confirmed: bool, production_authorized: bool, public_signing_ready: bool,
    error: Option<String>,
}
struct Review {
    core: QubCoreApp, root: PathBuf, settings: Settings, receipt: Receipt,
    stage: u8, busy: bool, ready: bool, finished: bool, started: Instant,
}
impl Review {
    fn new(cc: &eframe::CreationContext<'_>, root: PathBuf, phase: u8) -> Result<Self> {
        let settings = checked_settings(&root)?;
        if phase == 2 && (wallet_security_state(&settings)? != State::Locked || integration_eth_state()? != State::Locked) {
            anyhow::bail!("Fresh-process startup did not find both fixture wallets locked")
        }
        let core = QubCoreApp::new(cc);
        assert_public_identity(&core, &settings)?;
        Ok(Self { receipt: Receipt {
            schema: 1, version: "1.8.9".into(), phase, status: "REVIEW_REQUIRED".into(),
            full_core_constructed: true, first_local_snapshot: false, logo_loaded: core.logo.is_some(),
            public_views_redacted: true, authenticated_keys_preserved: false,
            locked_signing_rejected: false, mining_scope_enforced: false, reopened_locked: phase == 2,
            visual_confirmed: false, production_authorized: false, public_signing_ready: false, error: None,
        }, core, root, settings, stage: if phase == 1 {0} else {2}, busy: false, ready: false, finished: false, started: Instant::now() })
    }
    fn step(&mut self) -> Result<()> {
        if self.ready { return Ok(()) }
        if self.started.elapsed() > Duration::from_secs(180) { anyhow::bail!("Integration stage timeout; no pass recorded") }
        if self.core.miner.is_some() || self.core.p2p_node_started || self.core.eth_balance_in_flight || self.core.enjin_metrics_in_flight || self.core.update_check_in_flight {
            anyhow::bail!("Unexpected worker started in isolated review")
        }
        if let Some(error) = &self.core.last_error { anyhow::bail!("Core startup/integration error: {error}") }
        if self.core.initial_loading || self.core.snapshot_in_flight { return Ok(()) }
        if self.core.snapshot.network != "mainnet" || self.core.snapshot.wallet_keys != 2
            || self.core.snapshot.default_address != fixture_native(&self.settings).default_address().unwrap()
            || !self.receipt.logo_loaded { anyhow::bail!("Core startup snapshot or logo is incomplete") }
        self.receipt.first_local_snapshot = true;
        if integration_busy(&self.core) { return Ok(()) }
        if self.busy {
            if integration_message(&self.core).starts_with("Action failed:") { anyhow::bail!("Wallet integration job failed: {}", integration_message(&self.core)) }
            self.busy = false; self.stage += 1;
        }
        match self.stage {
            0 => { integration_job(&mut self.core, false, "encrypt", PASS); self.busy = true; }
            1 => { integration_job(&mut self.core, true, "encrypt", PASS); self.busy = true; }
            2 => {
                // Successful encryption intentionally grants a short Full session.
                // Exercise the real deferred-lock callback before checking access.
                if self.receipt.phase == 1 && (wallet_security_state(&self.settings)? != State::Locked || integration_eth_state()? != State::Locked) {
                    integration_lock(&mut self.core); return Ok(());
                }
                assert_locked(&self.core, &self.settings)?; self.receipt.locked_signing_rejected = true;
                integration_job(&mut self.core, false, "unlock", PASS); self.busy = true;
            }
            3 => { integration_job(&mut self.core, true, "unlock", PASS); self.busy = true; }
            4 => { assert_full_identity(&self.core, &self.settings)?; self.receipt.authenticated_keys_preserved = true; integration_lock(&mut self.core); self.busy = true; }
            5 => { assert_locked(&self.core, &self.settings)?; integration_job(&mut self.core, false, "mining", PASS); self.busy = true; }
            6 => {
                if wallet_security_state(&self.settings)? != State::MiningOnly || require_native_wallet_unlocked(&self.settings).is_ok() { anyhow::bail!("Mining-only access leaked transaction access") }
                let wallet = load_wallet_for_mining(&self.settings)?;
                if wallet.keys.len() != 2 || wallet.keys.iter().zip(&fixture_native(&self.settings).keys).any(|(a,b)|a.secret_key_hex != b.secret_key_hex) { anyhow::bail!("Mining-only keys changed") }
                self.receipt.mining_scope_enforced = true;
                integration_lock(&mut self.core); self.busy = true;
            }
            _ => { assert_locked(&self.core, &self.settings)?; self.ready = true; }
        }
        Ok(())
    }
    fn save(&mut self) {
        if self.receipt.error.is_some() {
            self.receipt.status = "FAILED_FULL_CORE_ISOLATED".into();
        } else if self.finished && self.ready && self.receipt.visual_confirmed {
            self.receipt.status = "PASS_FULL_CORE_ISOLATED".into();
        }
        let path = self.root.join(format!("full-core-phase-{}.json",self.receipt.phase));
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.receipt) { let _ = std::fs::write(path, bytes); }
    }
}
impl Drop for Review { fn drop(&mut self) { self.save(); vault::lock_all(); } }
impl eframe::App for Review {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.core.logic(ctx, frame);
        if self.receipt.error.is_none() {
            if let Err(error) = self.step() { self.receipt.error = Some(format!("{error:#}")); }
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("private_review_banner").show_inside(ui, |ui| {
            ui.heading(format!("PRIVATE OFFLINE REVIEW — phase {}/2",self.receipt.phase));
            ui.label("Synthetic wallets only. No mining or network workers. Never fund these addresses.");
            if let Some(error) = &self.receipt.error {
                ui.colored_label(egui::Color32::LIGHT_RED,error);
                if ui.button("Close and collect failure report").clicked() { ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close); }
            } else if self.ready {
                ui.colored_label(egui::Color32::LIGHT_GREEN,"Automatic startup, wallet access and identity checks passed. Both wallets are locked.");
                ui.checkbox(&mut self.receipt.visual_confirmed,"The full Core window, QUB Core title/version, logo and balances are readable and responsive.");
                if ui.add_enabled(self.receipt.visual_confirmed,egui::Button::new("Accept this view and continue")).clicked() {
                    self.finished = true; ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            } else { ui.horizontal(|ui|{ui.spinner();ui.label(format!("Checking real Core startup and wallet callbacks — step {}",self.stage+1));}); }
        });
        // The real Core renders its normal view. Transaction/mining controls are
        // noninteractive in this private fixture; wallet actions above use the
        // exact production asynchronous job and polling implementations.
        ui.add_enabled_ui(false, |ui| self.core.ui(ui,frame));
    }
}

pub(super) fn run() -> eframe::Result<()> {
    let setup = (|| -> Result<(PathBuf,String)> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        if args.len() != 3 || args[0] != "--hf189-review" { anyhow::bail!("Use 04-Core-and-Installer-Review.cmd; this private executable has no normal launch mode") }
        let mode = args[1].to_str().context("Invalid review phase")?.to_owned();
        if !matches!(mode.as_str(),"prepare"|"1"|"2") { anyhow::bail!("Invalid review phase") }
        let root = root_checked(Path::new(&args[2]))?;
        std::env::set_current_dir(&root)?;
        Ok((root,mode))
    })().map_err(|e|eframe::Error::AppCreation(e.into()))?;
    let (root,mode) = setup;
    if mode == "prepare" { return prepare(&root).map_err(|e|eframe::Error::AppCreation(e.into())); }
    let phase = mode.parse::<u8>().unwrap();
    let mut viewport = egui::ViewportBuilder::default().with_title(format!("QUB Core {} — private integration",APP_VERSION)).with_inner_size([1260.0,980.0]).with_min_inner_size([1000.0,800.0]);
    if let Some(icon) = load_window_icon() { viewport = viewport.with_icon(icon); }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let result = eframe::run_native("QUB Core integration review", options, Box::new(move |cc| Ok(Box::new(Review::new(cc,root,phase)?))));
    shutdown_core_audio();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::App;
    #[test]
    fn full_core_headless_startup_render_wallet_jobs_and_reopen() {
        // Run this filter with --test-threads=1: the GUI resolves its local
        // installation relative to cwd, exactly as the installed application.
        struct RestoreDir(PathBuf);
        impl Drop for RestoreDir { fn drop(&mut self) { vault::lock_all(); let _ = std::env::set_current_dir(&self.0); } }
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let dir = tempfile::tempdir().unwrap();
        let _restore = RestoreDir(std::env::current_dir().unwrap());
        std::fs::create_dir(dir.path().join("config")).unwrap();
        fn copy_tree(from: &Path, to: &Path) {
            std::fs::create_dir(to).unwrap();
            for entry in std::fs::read_dir(from).unwrap() {
                let entry = entry.unwrap(); let target = to.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() { copy_tree(&entry.path(), &target); }
                else { std::fs::copy(entry.path(), target).unwrap(); }
            }
        }
        copy_tree(&source.join("assets"), &dir.path().join("assets"));
        write_new(&dir.path().join(MARKER), &serde_json::to_vec(&serde_json::json!({"schema":1,"purpose":PURPOSE,"root":dir.path()})).unwrap()).unwrap();
        let root = root_checked(dir.path()).unwrap();
        std::env::set_current_dir(&root).unwrap();
        eprintln!("fixture: prepare");
        prepare(&root).unwrap();
        assert!(prepare(&root).is_err(), "refuse reinitializing an existing wallet fixture");
        for phase in [1,2] {
            eprintln!("fixture: constructing Core phase {phase}");
            let ctx = egui::Context::default();
            let cc = eframe::CreationContext::_new_kittest(ctx.clone());
            let mut frame = eframe::Frame::_new_kittest();
            let mut review = Review::new(&cc,root.clone(),phase).unwrap();
            eprintln!("fixture: Core constructed phase {phase}");
            let deadline = Instant::now()+Duration::from_secs(120);
            let mut shown_stage = 255;
            while !review.ready {
                if shown_stage != review.stage { eprintln!("fixture: phase {phase} stage {}",review.stage); shown_stage = review.stage; }
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1280.0,1000.0))), ..Default::default() };
                let _ = ctx.run(input, |ctx| {
                    review.logic(ctx,&mut frame);
                    egui::CentralPanel::default().show(ctx,|ui|review.ui(ui,&mut frame));
                });
                assert!(review.receipt.error.is_none(), "{:?}",review.receipt.error);
                assert!(Instant::now()<deadline,"integration stalled at stage {}",review.stage);
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(review.receipt.authenticated_keys_preserved && review.receipt.mining_scope_enforced);
            assert!(review.receipt.first_local_snapshot && review.receipt.logo_loaded);
            assert_locked(&review.core,&review.settings).unwrap();
            // Headless checks cannot grant native visual acceptance.
            if phase == 2 { review.receipt.error = Some("Synthetic failure-status check".into()); }
            drop(review);
            let receipt: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join(format!("full-core-phase-{phase}.json"))).unwrap()).unwrap();
            assert_eq!(receipt["status"],if phase == 1 {"REVIEW_REQUIRED"} else {"FAILED_FULL_CORE_ISOLATED"});
            assert_eq!(receipt["visual_confirmed"],false);
        }
    }
    #[test]
    fn full_core_fixture_requires_explicit_matching_marker() {
        assert!(root_checked(Path::new("relative")).is_err());
        let dir = tempfile::tempdir().unwrap();
        assert!(root_checked(dir.path()).is_err());
        write_new(&dir.path().join(MARKER), &serde_json::to_vec(&serde_json::json!({"schema":1,"purpose":PURPOSE,"root":dir.path()})).unwrap()).unwrap();
        assert!(root_checked(dir.path()).is_ok());
        std::fs::write(dir.path().join(MARKER), br#"{"schema":1,"purpose":"wrong"}"#).unwrap();
        assert!(root_checked(dir.path()).is_err());
    }
}
