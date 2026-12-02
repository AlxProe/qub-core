//! Isolated manual review of the production wallet-security panel.
//! No Core startup, chain reader, node, miner, updater or RPC worker is invoked.
use anyhow::{bail, Context, Result};
use eframe::egui;
use qubd::*;
use qubd::wallet_vault::{self as vault, Access, State};
use secp256k1::{PublicKey, Secp256k1, SecretKey};
use serde::Serialize;
use std::{path::{Path, PathBuf}, sync::{mpsc, OnceLock}, thread, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use tiny_keccak::{Hasher, Keccak};

const CONFIG_ID: &str = "OFFLINE_SYNTHETIC_WALLET_REVIEW";
const MARKER: &str = "QUB-WALLET-GUI-REVIEW.json";
const OLD_PASS: &str = "QUB review only 2026!";
const NEW_PASS: &str = "QUB review changed 2026!";
const ETHEREUM_DEFAULT_RPC_URLS: &[&str] = &["http://127.0.0.1:1"];
const ETHEREUM_CHAIN_ID: u64 = 1;
include!(concat!(env!("OUT_DIR"), "/models.rs"));

struct ReviewContext { root: PathBuf, settings: Settings }
static REVIEW: OnceLock<ReviewContext> = OnceLock::new();
fn context() -> &'static ReviewContext { REVIEW.get().expect("review context validated before GUI") }
fn load_gui_settings(id: &str) -> Result<Settings> {
    if id != CONFIG_ID { bail!("External configuration is not allowed in this review") }
    Ok(context().settings.clone())
}
fn ethereum_wallet_file_path() -> PathBuf { context().root.join("ethereum.json") }

// Only the surrounding app services are replaced. The panel and its job
// implementation below are copied verbatim from the reviewed production file.
struct GuiPrefs { config_path: String }
#[derive(Default)] struct ImportDialog { secret_key_hex: String }
#[derive(Default)] struct EthDialog { import_private_key: String }
struct NoMiner { mode: NoMiningMode }
struct NoMiningMode;
impl NoMiningMode { fn pool_id(&self) -> Option<&str> { None } }
struct QubCoreApp {
    prefs: GuiPrefs, wallet_security: WalletSecurityUi,
    eth_wallets: EthereumWalletBook, eth_wallet_load_error: Option<String>,
    wallet_create_in_flight: bool, library_action_in_flight: bool,
    send_rx: Option<()>, eth_send_rx: Option<()>, usdj_vault_rx: Option<()>,
    conversion_rx: Option<()>, qub_jin_rx: Option<()>, buy_jin_rx: Option<()>,
    qns_rx: Option<()>, pool_rx: Option<()>, miner: Option<NoMiner>,
    import_key_dialog: ImportDialog, eth_wallet_dialog: EthDialog,
}
impl QubCoreApp {
    fn new() -> Result<Self> {
        Ok(Self {
            prefs:GuiPrefs{config_path:CONFIG_ID.into()},wallet_security:WalletSecurityUi::default(),
            eth_wallets:load_ethereum_wallet_book()?,eth_wallet_load_error:None,
            wallet_create_in_flight:false,library_action_in_flight:false,
            send_rx:None,eth_send_rx:None,usdj_vault_rx:None,conversion_rx:None,
            qub_jin_rx:None,buy_jin_rx:None,qns_rx:None,pool_rx:None,miner:None,
            import_key_dialog:ImportDialog::default(),eth_wallet_dialog:EthDialog::default(),
        })
    }
    fn selected_ethereum_wallet(&self) -> Option<&EthereumWalletEntry> {
        self.eth_wallets.wallets.get(self.eth_wallets.selected_index)
    }
    fn start_background_snapshot_refresh(&mut self) {
        // The review has no chain, snapshot, network or background sync worker.
    }
    fn stop_mining(&mut self) { assert!(self.miner.is_none(),"review must never own a miner"); }
}
mod core_wallet_security {
    include!(concat!(env!("OUT_DIR"), "/security_panel.rs"));
    pub(super) fn review_busy(ui:&WalletSecurityUi)->bool { ui.rx.is_some() || ui.pending_lock }
    pub(super) fn review_message(ui:&WalletSecurityUi)->&str { &ui.message }
    pub(super) fn review_eth_keys_match(path:&Path)->Result<bool> {
        let book=read_eth(path,false)?;
        Ok(super::eth_matches(&book,true))
    }
    pub(super) fn review_unlock_eth(path:&Path,password:&str)->Result<()> {
        vault::unlock(path,ETH_CONTEXT,password,Access::Full,validate_eth_payload)
    }
    pub(super) fn review_eth_state(path:&Path)->Result<State> { vault::state(path,ETH_CONTEXT) }
    pub(super) fn review_eth_backup(path:&Path)->Result<PathBuf> { vault::backup(path,ETH_CONTEXT) }
    #[cfg(test)]
    pub(super) fn review_encrypt_eth(path:&Path,password:&str)->Result<PathBuf> { encrypt_eth(path,password) }
    #[cfg(test)]
    pub(super) fn review_rotate_eth(path:&Path,old:&str,new:&str)->Result<PathBuf> { vault::change_password(path,ETH_CONTEXT,old,new,validate_eth_payload) }
}
use core_wallet_security::*;

fn native_fixture(settings:&Settings)->WalletFile {
    let mut wallet=WalletFile::new("mainnet");
    for byte in [49u8,50] {
        let secret=SecretKey::from_slice(&[byte;32]).unwrap();
        let public=public_key_from_secret(&secret);
        wallet.keys.push(WalletKey{address:address_from_public_key(&settings.network.address_prefix,&public).to_string(),public_key_hex:hex::encode(public.serialize()),secret_key_hex:hex::encode(secret.secret_bytes()),label:"OFFLINE REVIEW - NEVER FUND".into(),created_height:0});
    }
    wallet.default_index=Some(0); wallet
}
fn eth_fixture()->EthereumWalletBook {
    let mut book=EthereumWalletBook::default();
    for byte in [65u8,66] {
        let secret=SecretKey::from_slice(&[byte;32]).unwrap();
        book.wallets.push(EthereumWalletEntry{address:ethereum_address_from_secret(&secret),private_key_hex:hex::encode(secret.secret_bytes()),label:"OFFLINE REVIEW - NEVER FUND".into(),created_unix:0});
    }
    book
}
fn native_matches(wallet:&WalletFile,settings:&Settings,secret:bool)->bool {
    let expected=native_fixture(settings);
    wallet.network==expected.network && wallet.version==expected.version && wallet.default_index==expected.default_index && wallet.keys.len()==expected.keys.len()
        && wallet.keys.iter().zip(&expected.keys).all(|(a,b)|a.address==b.address && a.public_key_hex==b.public_key_hex && (!secret || a.secret_key_hex==b.secret_key_hex))
}
fn eth_matches(book:&EthereumWalletBook,secret:bool)->bool {
    let expected=eth_fixture();
    book.selected_index==0 && book.wallets.len()==expected.wallets.len() && book.wallets.iter().zip(&expected.wallets).all(|(a,b)|a.address==b.address && (!secret || a.private_key_hex==b.private_key_hex))
}
fn write_new(path:&Path,bytes:&[u8])->Result<()> {
    use std::io::Write;
    let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?; file.sync_all()?; Ok(())
}
fn reject_links(path:&Path)->Result<()> {
    for ancestor in path.ancestors() {
        let meta=std::fs::symlink_metadata(ancestor)?;
        if meta.file_type().is_symlink() { bail!("Linked review paths are not allowed") }
        #[cfg(windows)] {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 { bail!("Reparse points are not allowed in review paths") }
        }
    }
    Ok(())
}
fn prepare(root:&Path,phase:u8)->Result<()> {
    if !root.is_absolute() { bail!("Review root must be absolute") }
    reject_links(root)?;
    let marker:serde_json::Value=serde_json::from_slice(&std::fs::read(root.join(MARKER))?)?;
    if marker["purpose"]!="qub-synthetic-wallet-gui" || marker["schema"]!=1 { bail!("Invalid review marker") }
    let canonical=root.canonicalize()?;
    let mut settings:Settings=toml::from_str(include_str!("../../../config/mainnet.toml"))?;
    settings.node.data_dir=canonical.join("native").to_string_lossy().to_string();
    settings.p2p.enabled=false; settings.p2p.bootnodes.clear(); settings.rpc.enabled=false; settings.mining.enabled=false;
    REVIEW.set(ReviewContext{root:canonical,settings}).map_err(|_|anyhow::anyhow!("Review already initialized"))?;
    let ctx=context(); let native=NodePaths::from_settings(&ctx.settings).wallet_file;
    if phase==1 {
        // A fresh run is mandatory. Never overwrite or adopt an existing wallet.
        std::fs::create_dir(native.parent().unwrap())?;
        write_new(&native,&serde_json::to_vec_pretty(&native_fixture(&ctx.settings))?)?;
        write_new(&ethereum_wallet_file_path(),&serde_json::to_vec_pretty(&eth_fixture())?)?;
    } else {
        reject_links(&native)?; reject_links(&vault::vault_path(&native))?;
        reject_links(&ethereum_wallet_file_path())?; reject_links(&vault::vault_path(&ethereum_wallet_file_path()))?;
        if wallet_security_state(&ctx.settings)?!=State::Locked || review_eth_state(&ethereum_wallet_file_path())?!=State::Locked {
            bail!("Both fixture wallets must reopen locked")
        }
    }
    if !native_matches(&load_wallet(&ctx.settings,true)?,&ctx.settings,false) || !eth_matches(&load_ethereum_wallet_book()?,false) {
        bail!("Wallet identity differs from the built-in synthetic fixture; nothing was reset")
    }
    Ok(())
}

#[derive(Default,Serialize)]
struct Observed { encrypted:bool, locked:bool, wrong_password_rejected:bool, full_keys_preserved:bool, password_changed:bool, backup_button_completed:bool }
#[derive(Serialize)]
struct Audit {
    schema:u32,phase:u8,status:String,version:String,
    native:Observed,ethereum:Observed,mining_scope_enforced:bool,
    reopened_locked:bool,backup_restore_verified:bool,visual_confirmed:bool,
    gui_panel_complete:bool,full_core_gui_accepted:bool,public_signing_ready:bool,production_authorized:bool,
}
impl Audit {
    fn new(phase:u8)->Self { Self {schema:1,phase,status:"REVIEW_REQUIRED".into(),version:"1.8.9".into(),native:Observed::default(),ethereum:Observed::default(),mining_scope_enforced:false,reopened_locked:phase==2,backup_restore_verified:false,visual_confirmed:false,gui_panel_complete:false,full_core_gui_accepted:false,public_signing_ready:false,production_authorized:false} }
    fn ready(&self)->bool {
        if self.phase==1 {
            [&self.native,&self.ethereum].iter().all(|v|v.encrypted && v.locked && v.wrong_password_rejected && v.full_keys_preserved && v.password_changed && v.backup_button_completed) && self.mining_scope_enforced
        } else { self.reopened_locked && self.native.full_keys_preserved && self.ethereum.full_keys_preserved && self.backup_restore_verified }
    }
}
struct ReviewApp {
    core:QubCoreApp,audit:Audit,checked:Instant,busy_previous:bool,
    restore_rx:Option<mpsc::Receiver<Result<()>>>,error:String,finished:bool,
}
impl ReviewApp {
    fn new(phase:u8)->Result<Self> { Ok(Self{core:QubCoreApp::new()?,audit:Audit::new(phase),checked:Instant::now()-Duration::from_secs(2),busy_previous:false,restore_rx:None,error:String::new(),finished:false}) }
    fn observe(&mut self)->Result<()> {
        let ctx=context(); let native=wallet_security_state(&ctx.settings)?; let eth=review_eth_state(&ethereum_wallet_file_path())?;
        self.audit.native.locked|=native==State::Locked; self.audit.ethereum.locked|=eth==State::Locked;
        if native==State::Unlocked {
            if !native_matches(&load_wallet(&ctx.settings,false)?,&ctx.settings,true) { bail!("Unlocked QUB fixture identity or keys changed") }
            self.audit.native.full_keys_preserved=true;
        }
        if eth==State::Unlocked {
            if !review_eth_keys_match(&ethereum_wallet_file_path())? { bail!("Unlocked Ethereum fixture identity or keys changed") }
            self.audit.ethereum.full_keys_preserved=true;
        }
        if native==State::MiningOnly {
            let path=NodePaths::from_settings(&ctx.settings).wallet_file;
            self.audit.mining_scope_enforced|=vault::read_secret(&path,&wallet_context(&ctx.settings),Access::Full).is_err()
                && native_matches(&load_wallet_for_mining(&ctx.settings)?,&ctx.settings,true);
        }
        Ok(())
    }
    fn record_job(&mut self) {
        let native=!self.core.wallet_security.ethereum;
        let observed=if native {&mut self.audit.native}else{&mut self.audit.ethereum};
        let message=review_message(&self.core.wallet_security);
        observed.encrypted|=message.starts_with("Encrypted and verified.");
        observed.password_changed|=message.starts_with("Passphrase changed;");
        observed.backup_button_completed|=message.starts_with("Encrypted backup copied:");
        let locked=if native {wallet_security_state(&context().settings)}else{review_eth_state(&ethereum_wallet_file_path())};
        observed.wrong_password_rejected|=message.contains("Wrong passphrase or damaged wallet.") && matches!(locked,Ok(State::Locked));
    }
    fn save(&mut self) {
        if self.finished && self.audit.ready() && self.audit.visual_confirmed {
            self.audit.status=if self.audit.phase==1 {"READY_FOR_REOPEN"}else{"GUI_PANEL_PASS"}.into();
            self.audit.gui_panel_complete=self.audit.phase==2;
        }
        let file=context().root.join(format!("gui-phase-{}.json",self.audit.phase));
        if let Ok(bytes)=serde_json::to_vec_pretty(&self.audit) { if let Err(e)=std::fs::write(file,bytes) { eprintln!("Review receipt write failed: {e}"); } }
    }
}
impl Drop for ReviewApp { fn drop(&mut self) { self.save(); vault::lock_all(); } }

fn verify_backup_recovery()->Result<()> {
    let ctx=context(); let dest=ctx.root.join("restore-check"); std::fs::create_dir(&dest)?;
    let mut restored=ctx.settings.clone(); restored.node.data_dir=dest.join("native").to_string_lossy().to_string();
    std::fs::create_dir(&restored.node.data_dir)?;
    let original=NodePaths::from_settings(&ctx.settings).wallet_file;
    let backup=vault::backup(&original,&wallet_context(&ctx.settings))?;
    let native=NodePaths::from_settings(&restored).wallet_file;
    write_new(&vault::vault_path(&native),&std::fs::read(&backup)?)?;
    if unlock_wallet(&restored,OLD_PASS,Access::Full).is_ok() { bail!("Old fixture password still unlocks the rotated QUB backup") }
    unlock_wallet(&restored,NEW_PASS,Access::Full).context("Use the exact new review passphrase for both fixture wallets")?;
    if !native_matches(&load_wallet(&restored,false)?,&restored,true) { bail!("Restored QUB keys differ") }
    vault::lock(&native)?;
    let eth=dest.join("ethereum.json"); let backup=review_eth_backup(&ethereum_wallet_file_path())?;
    write_new(&vault::vault_path(&eth),&std::fs::read(backup)?)?;
    if review_unlock_eth(&eth,OLD_PASS).is_ok() { bail!("Old fixture password still unlocks the rotated Ethereum backup") }
    review_unlock_eth(&eth,NEW_PASS).context("Use the exact new review passphrase for both fixture wallets")?;
    if !review_eth_keys_match(&eth)? { bail!("Restored Ethereum keys differ") }
    vault::lock(&eth)?; Ok(())
}
fn check_row(ui:&mut egui::Ui,label:&str,ok:bool) {
    ui.colored_label(if ok {egui::Color32::LIGHT_GREEN}else{ui.visuals().text_color()},format!("{}  {label}",if ok {"PASS"}else{"WAIT"}));
}
impl eframe::App for ReviewApp {
    fn logic(&mut self,ctx:&egui::Context,_frame:&mut eframe::Frame) {
        self.core.poll_wallet_security();
        let busy=review_busy(&self.core.wallet_security);
        if self.busy_previous && !busy { self.record_job(); }
        self.busy_previous=busy;
        if self.checked.elapsed()>=Duration::from_millis(500) {
            self.checked=Instant::now(); if let Err(e)=self.observe(){self.error=format!("{e:#}");}
        }
        if let Some(result)=self.restore_rx.as_ref().map(|r|r.try_recv()) {
            match result {
                Ok(Ok(()))=>{self.audit.backup_restore_verified=true;self.restore_rx=None;},
                Ok(Err(e))=>{self.error=format!("Backup verification: {e:#}");self.restore_rx=None;},
                Err(mpsc::TryRecvError::Disconnected)=>{self.error="Backup verification worker stopped".into();self.restore_rx=None;},
                Err(mpsc::TryRecvError::Empty)=>{},
            }
        }
        if (busy || self.restore_rx.is_some()) && ctx.input(|i|i.viewport().close_requested()) {ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);}
        ctx.request_repaint_after(Duration::from_millis(100));
    }
    fn ui(&mut self,ui:&mut egui::Ui,_frame:&mut eframe::Frame) {
        egui::ScrollArea::vertical().show(ui, |ui| {
        ui.heading("QUB Core v1.8.9 - isolated wallet review");
        ui.colored_label(egui::Color32::YELLOW,"SYNTHETIC WALLETS ONLY. Never import keys, reuse real passwords, or fund these addresses.");
        ui.label("This is the actual Wallet security panel. The surrounding review app has no node, miner, updater, network workers or transaction forms.");
        ui.separator();
        ui.horizontal(|ui|{ui.label("Initial test passphrase:");ui.monospace(OLD_PASS);if ui.button("Copy initial").clicked(){ui.ctx().copy_text(OLD_PASS.into());}});
        ui.horizontal(|ui|{ui.label("Replacement test passphrase:");ui.monospace(NEW_PASS);if ui.button("Copy replacement").clicked(){ui.ctx().copy_text(NEW_PASS.into());}});
        let busy=review_busy(&self.core.wallet_security)||self.restore_rx.is_some();
        if ui.add_enabled(!busy,egui::Button::new("Open Wallet security")).clicked(){self.core.wallet_security.open=true;}
        ui.small("You can drag the Wallet security window aside to keep this checklist visible.");
        if self.audit.phase==1 {
            ui.label("For EACH wallet tab: encrypt with the initial phrase; lock; try a wrong password; unlock correctly; change to the replacement phrase; create an encrypted backup.");
            ui.label("For QUB also: while locked, enter the current phrase and choose Unlock for pool mining only. This does not start mining.");
            ui.columns(2,|cols|{
                for (column,label,seen) in [(&mut cols[0],"QUB / JIN",&self.audit.native)] { column.heading(label);rows(column,seen); }
                cols[1].heading("Ethereum");rows(&mut cols[1],&self.audit.ethereum);
            });
            check_row(ui,"QUB mining-only scope blocks full signing access",self.audit.mining_scope_enforced);
        } else {
            ui.label("Both wallets have reopened in a new process. Unlock EACH with the replacement phrase. Then verify backup recovery below.");
            check_row(ui,"Both wallets reopened locked",self.audit.reopened_locked);
            check_row(ui,"QUB keys and addresses preserved after reopening",self.audit.native.full_keys_preserved);
            check_row(ui,"Ethereum keys and addresses preserved after reopening",self.audit.ethereum.full_keys_preserved);
            if ui.add_enabled(!busy && !self.audit.backup_restore_verified && self.audit.native.full_keys_preserved && self.audit.ethereum.full_keys_preserved,egui::Button::new("Verify encrypted backup recovery")).clicked(){
                let(tx,rx)=mpsc::channel();self.restore_rx=Some(rx);thread::spawn(move||{let _=tx.send(verify_backup_recovery());});
            }
            if self.restore_rx.is_some(){ui.spinner();}
            check_row(ui,"Encrypted copies restore exact keys; old password rejected",self.audit.backup_restore_verified);
        }
        ui.checkbox(&mut self.audit.visual_confirmed,"I checked the panel: controls and messages are readable, and the window stays responsive.");
        if !self.error.is_empty(){ui.colored_label(egui::Color32::LIGHT_RED,&self.error);}
        if ui.add_enabled(!busy && self.error.is_empty() && self.audit.ready() && self.audit.visual_confirmed,egui::Button::new(if self.audit.phase==1 {"Finish phase 1 and reopen"}else{"Finish review and create report"})).clicked(){self.finished=true;ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);}
        ui.small("Closing before all checks finish produces REVIEW_REQUIRED. It does not report a pass.");
        });
        self.core.ui_wallet_security(ui.ctx());
        // A button may have started work during this UI pass.
        self.busy_previous=review_busy(&self.core.wallet_security);
    }
}
fn rows(ui:&mut egui::Ui,v:&Observed){
    check_row(ui,"Encryption completed",v.encrypted);check_row(ui,"Locked state observed",v.locked);
    check_row(ui,"Wrong password rejected while locked",v.wrong_password_rejected);
    check_row(ui,"Authenticated original keys/addresses preserved",v.full_keys_preserved);
    check_row(ui,"Passphrase change completed",v.password_changed);check_row(ui,"Backup button completed",v.backup_button_completed);
}
fn main()->Result<()> {
    let args:Vec<_>=std::env::args_os().skip(1).collect();
    if args.len()!=2 {bail!("Use 02-Wallet-GUI-Review.cmd; direct default-wallet launch is disabled")}
    if std::env::var("COMPUTERNAME").unwrap_or_default().eq_ignore_ascii_case("XPROE"){bail!("Do not run this review on the validator laptop")}
    let phase=args[1].to_str().and_then(|s|s.parse::<u8>().ok()).filter(|p|*p==1||*p==2).context("Invalid review phase")?;
    prepare(Path::new(&args[0]),phase)?;
    let app=ReviewApp::new(phase)?;
    let options=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([1260.0,880.0]).with_min_inner_size([800.0,600.0]).with_maximized(true),..Default::default()};
    eframe::run_native("QUB Core v1.8.9 - Wallet security review",options,Box::new(move|cc|{cc.egui_ctx.set_visuals(egui::Visuals::dark());Ok(Box::new(app))})).map_err(|e|anyhow::anyhow!(e.to_string()))
}

#[cfg(test)]
mod review_tests {
    use super::*;
    #[test]
    fn incomplete_observations_cannot_pass_either_phase() {
        let mut a=Audit::new(1); assert!(!a.ready());
        for v in [&mut a.native,&mut a.ethereum] {*v=Observed{encrypted:true,locked:true,wrong_password_rejected:true,full_keys_preserved:true,password_changed:true,backup_button_completed:true};}
        assert!(!a.ready());a.mining_scope_enforced=true;assert!(a.ready());
        a.ethereum.wrong_password_rejected=false;assert!(!a.ready());
        let mut b=Audit::new(2);assert!(!b.ready());
        b.native.full_keys_preserved=true;b.ethereum.full_keys_preserved=true;assert!(!b.ready());
        b.backup_restore_verified=true;assert!(b.ready());b.reopened_locked=false;assert!(!b.ready());
    }
    #[test]
    fn isolated_fixture_backup_recovery_preserves_both_key_sets() {
        let dir=tempfile::tempdir().unwrap();
        write_new(&dir.path().join(MARKER),br#"{"schema":1,"purpose":"qub-synthetic-wallet-gui"}"#).unwrap();
        prepare(dir.path(),1).unwrap();
        let s=&context().settings;
        assert!(!s.p2p.enabled && !s.rpc.enabled && !s.mining.enabled && s.p2p.bootnodes.is_empty());
        assert!(Path::new(&s.node.data_dir).starts_with(dir.path().canonicalize().unwrap()));
        assert!(native_matches(&load_wallet(s,false).unwrap(),s,true));
        assert!(review_eth_keys_match(&ethereum_wallet_file_path()).unwrap());
        encrypt_wallet(s,OLD_PASS).unwrap();review_encrypt_eth(&ethereum_wallet_file_path(),OLD_PASS).unwrap();
        change_wallet_password(s,OLD_PASS,NEW_PASS).unwrap();review_rotate_eth(&ethereum_wallet_file_path(),OLD_PASS,NEW_PASS).unwrap();
        assert_eq!(wallet_security_state(s).unwrap(),State::Locked);
        assert_eq!(review_eth_state(&ethereum_wallet_file_path()).unwrap(),State::Locked);
        verify_backup_recovery().unwrap();
        assert_eq!(wallet_security_state(s).unwrap(),State::Locked);
        assert_eq!(review_eth_state(&ethereum_wallet_file_path()).unwrap(),State::Locked);
        // A second verification refuses to overwrite the previous restore fixture.
        assert!(verify_backup_recovery().is_err());
    }
}
