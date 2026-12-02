use super::*;
use qubd::wallet_vault::{self as vault, Access, State};
use zeroize::{Zeroize, Zeroizing};

// egui's password rendering masks text but its undo history still copies it.
// Discard that history every frame so cleared secrets cannot reappear via Undo.
pub(super) fn secret_edit(ui: &mut egui::Ui, text: &mut String, width: f32) -> egui::Response {
    let mut output = egui::TextEdit::singleline(text)
        .password(true)
        .char_limit(1024)
        .desired_width(width)
        .show(ui);
    output.state.clear_undoer();
    output.state.store(ui.ctx(), output.response.id);
    output.response.response
}

const ETH_CONTEXT: &str = "qub-core:ethereum-wallet-book:v1";

impl std::fmt::Debug for EthereumWalletEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EthereumWalletEntry")
            .field("address", &self.address)
            .field("private_key_hex", &"[REDACTED]")
            .finish()
    }
}
impl Drop for EthereumWalletEntry {
    fn drop(&mut self) {
        self.private_key_hex.zeroize();
    }
}
fn eth_public(book: &EthereumWalletBook) -> EthereumWalletBook {
    let mut copy = book.clone();
    for entry in &mut copy.wallets {
        entry.private_key_hex.zeroize();
    }
    copy
}
fn eth_index(book: &EthereumWalletBook) -> Result<serde_json::Value> {
    Ok(serde_json::to_value(eth_public(book))?)
}
fn validate_eth(book: &EthereumWalletBook) -> Result<()> {
    if !book.wallets.is_empty() && book.selected_index >= book.wallets.len() {
        anyhow::bail!("Invalid Ethereum selected address");
    }
    if book.wallets.is_empty() && book.selected_index != 0 {
        anyhow::bail!("Invalid empty Ethereum wallet");
    }
    let mut addresses = std::collections::HashSet::new();
    for entry in &book.wallets {
        let secret = secret_key_from_hex(&entry.private_key_hex)?;
        if !ethereum_address_from_secret(&secret).eq_ignore_ascii_case(&entry.address) {
            anyhow::bail!("Ethereum key/address mismatch; no migration performed");
        }
        if !addresses.insert(entry.address.to_ascii_lowercase()) {
            anyhow::bail!("Duplicate Ethereum wallet address");
        }
    }
    Ok(())
}
fn validate_eth_payload(raw: &[u8], index: &serde_json::Value) -> Result<()> {
    let book: EthereumWalletBook = serde_json::from_slice(raw)?;
    validate_eth(&book)?;
    if eth_index(&book)? != *index {
        anyhow::bail!("Ethereum public index does not match encrypted keys");
    }
    Ok(())
}
fn read_eth(path: &Path, public_only: bool) -> Result<EthereumWalletBook> {
    let state = vault::state(path, ETH_CONTEXT)?;
    let mut book = match state {
        State::Missing => EthereumWalletBook::default(),
        State::Legacy => serde_json::from_slice(&vault::read_bounded(path)?)?,
        _ => {
            if public_only {
                let (index, digest) = vault::public_index(path, ETH_CONTEXT)?;
                let mut book: EthereumWalletBook = serde_json::from_value(index)?;
                if book.wallets.iter().any(|w| !w.private_key_hex.is_empty()) {
                    anyhow::bail!("Private key found in Ethereum public index");
                }
                book.loaded_digest = Some(digest);
                book
            } else {
                let (raw, digest) = vault::read_secret(path, ETH_CONTEXT, Access::Full)?;
                let mut book: EthereumWalletBook = serde_json::from_slice(&raw)?;
                book.loaded_digest = Some(digest);
                book
            }
        }
    };
    if public_only {
        book = eth_public(&book);
    } else {
        validate_eth(&book)?;
    }
    Ok(book)
}
pub(super) fn load_ethereum_wallet_book() -> Result<EthereumWalletBook> {
    read_eth(&ethereum_wallet_file_path(), true)
}
fn encrypt_eth(path: &Path, password: &str) -> Result<PathBuf> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match vault::state(path, ETH_CONTEXT)? {
        State::Missing | State::Legacy => {}
        _ => anyhow::bail!("Ethereum wallet is already encrypted or needs migration recovery"),
    }
    let (raw, expected) = if path.try_exists()? {
        let raw = vault::read_bounded(path)?;
        let expected = vault::fingerprint(&raw);
        (raw, Some(expected))
    } else {
        (
            Zeroizing::new(serde_json::to_vec_pretty(&EthereumWalletBook::default())?),
            None,
        )
    };
    let book: EthereumWalletBook = serde_json::from_slice(&raw)?;
    validate_eth(&book)?;
    vault::initialize(
        path,
        ETH_CONTEXT,
        &raw,
        eth_index(&book)?,
        expected.as_deref(),
        password,
    )
}
fn persist_eth(path: &Path, desired: &EthereumWalletBook) -> Result<EthereumWalletBook> {
    if vault::state(path, ETH_CONTEXT)? != State::Unlocked {
        anyhow::bail!("Encrypt and unlock the Ethereum wallet in Wallet security first");
    }
    let current = read_eth(path, false)?;
    if current.loaded_digest != desired.loaded_digest {
        anyhow::bail!("Ethereum wallet changed; reload before saving");
    }
    let mut full = desired.clone();
    for entry in &mut full.wallets {
        if entry.private_key_hex.is_empty() {
            let old = current
                .wallets
                .iter()
                .find(|w| w.address.eq_ignore_ascii_case(&entry.address))
                .context("Missing encrypted key; no changes saved")?;
            entry.private_key_hex = old.private_key_hex.clone();
        }
    }
    validate_eth(&full)?;
    let raw = Zeroizing::new(serde_json::to_vec_pretty(&full)?);
    let expected = current
        .loaded_digest
        .as_deref()
        .context("Ethereum wallet revision missing")?;
    let digest = vault::save(path, ETH_CONTEXT, &raw, eth_index(&full)?, expected)?;
    let mut public = eth_public(&full);
    public.loaded_digest = Some(digest);
    Ok(public)
}
pub(super) fn save_ethereum_wallet_book(book: &EthereumWalletBook) -> Result<EthereumWalletBook> {
    persist_eth(&ethereum_wallet_file_path(), book)
}
pub(super) fn require_native_wallet_unlocked(settings: &Settings) -> Result<()> {
    if wallet_security_state(settings)? != State::Unlocked {
        anyhow::bail!("Encrypt and unlock the QUB wallet in Wallet security first");
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct WalletSecurityUi {
    pub open: bool,
    pub ethereum: bool,
    password: String,
    new_password: String,
    confirm: String,
    acknowledged: bool,
    message: String,
    rx: Option<mpsc::Receiver<std::result::Result<String, String>>>,
    pending_lock: bool,
    checked: Option<Instant>,
}
impl WalletSecurityUi {
    fn clear(&mut self) {
        self.password.zeroize();
        self.new_password.zeroize();
        self.confirm.zeroize();
    }
}
impl Drop for WalletSecurityUi {
    fn drop(&mut self) {
        self.clear();
        vault::lock_all();
    }
}
#[derive(Clone, Copy)]
enum Job {
    Encrypt,
    Unlock,
    Mining,
    Change,
    Backup,
    Finish,
}

// Test orchestration only. The public executable contains none of these helpers.
#[cfg(feature = "hf189-review")]
pub(super) fn integration_job(app: &mut QubCoreApp, ethereum: bool, action: &str, password: &str) {
    app.wallet_security.ethereum = ethereum;
    app.wallet_security.password = password.into();
    app.wallet_security.new_password = password.into();
    app.wallet_security.confirm = password.into();
    app.wallet_security.acknowledged = true;
    app.start_wallet_job(match action {
        "encrypt" => Job::Encrypt,
        "unlock" => Job::Unlock,
        "mining" => Job::Mining,
        _ => panic!("Invalid private review action"),
    });
}
#[cfg(feature = "hf189-review")]
pub(super) fn integration_busy(app: &QubCoreApp) -> bool {
    app.wallet_security.rx.is_some() || app.wallet_security.pending_lock
}
#[cfg(feature = "hf189-review")]
pub(super) fn integration_message(app: &QubCoreApp) -> &str { &app.wallet_security.message }
#[cfg(feature = "hf189-review")]
pub(super) fn integration_eth_state() -> Result<State> { vault::state(&ethereum_wallet_file_path(), ETH_CONTEXT) }
#[cfg(feature = "hf189-review")]
pub(super) fn integration_lock(app: &mut QubCoreApp) {
    vault::lock_all();
    app.wallet_security.clear();
    app.import_key_dialog.secret_key_hex.zeroize();
    app.eth_wallet_dialog.import_private_key.zeroize();
    app.wallet_security.pending_lock = true;
}

impl QubCoreApp {
    pub(super) fn reload_ethereum_public_book(&mut self) {
        match load_ethereum_wallet_book() {
            Ok(book) => {
                self.eth_wallets = book;
                self.eth_wallet_load_error = None;
            }
            Err(error) => {
                self.eth_wallet_load_error = Some(format!("{error:#}"));
            }
        }
    }
    pub(super) fn selected_ethereum_signing_wallet(&self) -> Result<EthereumWalletEntry> {
        if let Some(error) = &self.eth_wallet_load_error {
            anyhow::bail!("Ethereum wallet unavailable: {error}");
        }
        let address = self
            .selected_ethereum_wallet()
            .context("Create or import an Ethereum address first")?
            .address
            .clone();
        let book = read_eth(&ethereum_wallet_file_path(), false)?;
        book.wallets
            .iter()
            .find(|w| w.address.eq_ignore_ascii_case(&address))
            .cloned()
            .context("Selected address is missing from the authenticated wallet")
    }
    fn wallet_work_in_flight(&self) -> bool {
        self.wallet_create_in_flight
            || self.send_rx.is_some()
            || self.eth_send_rx.is_some()
            || self.usdj_vault_rx.is_some()
            || self.conversion_rx.is_some()
            || self.qub_jin_rx.is_some()
            || self.buy_jin_rx.is_some()
            || self.qns_rx.is_some()
            || self.pool_rx.is_some()
            || self.library_action_in_flight
            || self
                .miner
                .as_ref()
                .is_some_and(|m| m.mode.pool_id().is_some())
    }
    pub(super) fn poll_wallet_security(&mut self) {
        if let Some(result) = self.wallet_security.rx.as_ref().map(|r| r.try_recv()) {
            match result {
                Ok(result) => {
                    self.wallet_security.rx = None;
                    self.wallet_security.message = match result {
                        Ok(message) => message,
                        Err(error) => format!("Action failed: {error}"),
                    };
                    self.reload_ethereum_public_book();
                    self.start_background_snapshot_refresh();
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.wallet_security.rx = None;
                    self.wallet_security.message =
                        "Security operation stopped. Check wallet status before retrying.".into();
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.wallet_security.pending_lock && !self.wallet_work_in_flight() {
            vault::lock_all();
            self.wallet_security.pending_lock = false;
            self.wallet_security.message =
                "Encrypted wallets locked. Synchronization and public balances remain available."
                    .into();
        }
        if self
            .wallet_security
            .checked
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
        {
            self.wallet_security.checked = Some(Instant::now());
            vault::expire_sessions();
            if self
                .miner
                .as_ref()
                .is_some_and(|m| m.mode.pool_id().is_some())
            {
                let status = load_gui_settings(&self.prefs.config_path)
                    .and_then(|s| wallet_security_state(&s));
                if !matches!(
                    status,
                    Ok(State::Unlocked | State::MiningOnly | State::Legacy)
                ) {
                    self.stop_mining();
                    self.wallet_security.message="Pool mining is stopping because wallet access expired or became unavailable. Unlock for pool mining to resume.".into();
                }
            }
        }
    }
    fn start_wallet_job(&mut self, job: Job) {
        if self.wallet_security.rx.is_some() || self.wallet_security.pending_lock {
            return;
        }
        if !matches!(job, Job::Backup) && self.wallet_work_in_flight() {
            self.wallet_security.message="Stop pool mining and wait for pending wallet actions before changing wallet access.".into();
            return;
        }
        if matches!(job, Job::Encrypt | Job::Change) {
            if !self.wallet_security.acknowledged {
                self.wallet_security.message =
                    "Confirm that you understand the backup and passphrase requirements.".into();
                return;
            }
            if self.wallet_security.new_password != self.wallet_security.confirm {
                self.wallet_security.message = "The new passphrases do not match.".into();
                return;
            }
            if let Err(error) = vault::validate_new_password(&self.wallet_security.new_password) {
                self.wallet_security.message = error.to_string();
                return;
            }
        }
        let password = Zeroizing::new(std::mem::take(&mut self.wallet_security.password));
        let new_password = Zeroizing::new(std::mem::take(&mut self.wallet_security.new_password));
        self.wallet_security.confirm.zeroize();
        let config = self.prefs.config_path.clone();
        let ethereum = self.wallet_security.ethereum;
        let (tx, rx) = mpsc::channel();
        self.wallet_security.rx = Some(rx);
        self.wallet_security.message =
            "Working locally. Keep Core open until the result appears...".into();
        thread::spawn(move || {
            let result=(||->Result<String>{
                let settings=load_gui_settings(&config)?;
                let path=if ethereum {ethereum_wallet_file_path()}else{NodePaths::from_settings(&settings).wallet_file};
                let context=if ethereum {ETH_CONTEXT.to_string()}else{wallet_context(&settings)};
                match job {
                    Job::Encrypt=>{
                        let backup=if ethereum{encrypt_eth(&path,&new_password)?}else{encrypt_wallet(&settings,&new_password)?};
                        Ok(format!("Encrypted and verified. Existing addresses are unchanged. Copy this encrypted backup to your external drive: {}. Store the passphrase separately. Full access expires after 10 minutes.",backup.display()))
                    }
                    Job::Unlock|Job::Mining=>{
                        let access=if matches!(job,Job::Mining){Access::Mining}else{Access::Full};
                        if ethereum{vault::unlock(&path,&context,&password,Access::Full,validate_eth_payload)?;}else{unlock_wallet(&settings,&password,access)?;}
                        Ok(if access==Access::Mining {"Unlocked for pool mining until you lock or close Core. Transaction access remains locked."}else{"Unlocked for transactions for 10 minutes. Reopen this window to lock sooner."}.into())
                    }
                    Job::Change=>{
                        let backup=if ethereum {vault::change_password(&path,&context,&password,&new_password,validate_eth_payload)?}else{change_wallet_password(&settings,&password,&new_password)?};
                        Ok(format!("Passphrase changed; wallet locked. Copy the new encrypted backup: {}. Older backups still require their older passphrase.",backup.display()))
                    }
                    Job::Backup=>Ok(format!("Encrypted backup copied: {}. Keep the matching passphrase separately. This copies the current encrypted file; unlock first to authenticate its contents.",vault::backup(&path,&context)?.display())),
                    Job::Finish=>{vault::finish_migration(&path,&context)?;Ok("Migration completed after verifying the remaining plaintext exactly matches the encrypted wallet. Old copies and SSD remnants may still exist.".into())}
                }
            })().map_err(|error|format!("{error:#}"));
            let _ = tx.send(result);
        });
    }
    pub(super) fn ui_wallet_security(&mut self, ctx: &egui::Context) {
        if !self.wallet_security.open {
            return;
        }
        let mut open = true;
        let mut action = None;
        let mut lock = false;
        let busy = self.wallet_security.rx.is_some() || self.wallet_security.pending_lock;
        egui::Window::new("Wallet security").open(&mut open).collapsible(false).resizable(true).default_width(620.0).show(ctx,|ui|{
            ui.heading("Protect your local wallets");
            ui.label("QUB and Ethereum use separate encrypted files. Encrypt each wallet you use. Your addresses and on-chain funds stay the same.");
            ui.add_enabled_ui(!busy,|ui|{ui.horizontal(|ui|{
                if ui.selectable_value(&mut self.wallet_security.ethereum,false,"QUB / JIN wallet").changed(){self.wallet_security.clear();}
                if ui.selectable_value(&mut self.wallet_security.ethereum,true,"Ethereum wallet").changed(){self.wallet_security.clear();}
            });});
            let target=load_gui_settings(&self.prefs.config_path).map(|s|{
                if self.wallet_security.ethereum {(ethereum_wallet_file_path(),ETH_CONTEXT.to_string())}else{(NodePaths::from_settings(&s).wallet_file,wallet_context(&s))}
            });
            match target.and_then(|(p,c)|Ok((vault::state(&p,&c)?,p))) {
                Err(error)=>{ui.colored_label(egui::Color32::RED,format!("Wallet unavailable. No reset performed: {error:#}"));}
                Ok((state,path))=>{
                    ui.label(format!("Status: {}",match state {
                        State::Missing=>"Not created",State::Legacy=>"Unencrypted",State::Locked=>"Locked for new signing actions",
                        State::MiningOnly=>"Pool mining only",State::Unlocked=>"Unlocked for transactions (10-minute limit)",State::LegacyRemains=>"Migration requires attention: a plaintext copy remains",
                    }));
                    ui.small(format!("File: {}",vault::vault_path(&path).display()));
                    ui.small("Locked wallets expose public addresses for browsing. Unlock before verifying a receiving address or changing wallet contents.");
                    ui.separator();
                    ui.add_enabled_ui(!busy,|ui|{
                        if matches!(state,State::Missing|State::Legacy){
                            ui.label("New passphrase — use a long, unique phrase");
                            secret_edit(ui,&mut self.wallet_security.new_password,460.0);
                            ui.label("Repeat new passphrase");secret_edit(ui,&mut self.wallet_security.confirm,460.0);
                            ui.checkbox(&mut self.wallet_security.acknowledged,"I understand: no password reset. I must keep an encrypted backup and its passphrase separately.");
                            if ui.button("Encrypt and create verified backup").clicked(){action=Some(Job::Encrypt);}
                        }else{
                            ui.label("Current passphrase");secret_edit(ui,&mut self.wallet_security.password,460.0);
                            ui.horizontal_wrapped(|ui|{
                                if ui.button("Unlock for 10 minutes").clicked(){action=Some(Job::Unlock);}
                                if !self.wallet_security.ethereum && ui.button("Unlock for pool mining only").clicked(){action=Some(Job::Mining);}
                                if ui.button("Lock both wallets").clicked(){lock=true;}
                                if ui.button("Create encrypted backup").clicked(){action=Some(Job::Backup);}
                            });
                            if state==State::LegacyRemains {
                                ui.colored_label(egui::Color32::YELLOW,"Unlock, then complete migration. If the files differ, preserve both; automatic cleanup will refuse to discard keys.");
                                if ui.button("Complete interrupted migration").clicked(){action=Some(Job::Finish);}
                            }
                            egui::CollapsingHeader::new("Change passphrase").show(ui,|ui|{
                                ui.label("New passphrase");secret_edit(ui,&mut self.wallet_security.new_password,460.0);
                                ui.label("Repeat new passphrase");secret_edit(ui,&mut self.wallet_security.confirm,460.0);
                                ui.checkbox(&mut self.wallet_security.acknowledged,"I will keep the new backup and matching passphrase. Older backups keep their old password.");
                                if ui.button("Change passphrase and lock").clicked(){action=Some(Job::Change);}
                            });
                        }
                    });
                }
            }
            if busy{ui.spinner();}
            if !self.wallet_security.message.is_empty(){ui.separator();ui.label(&self.wallet_security.message);}
            ui.small("Encryption protects files at rest, not an infected or unlocked computer. Existing plaintext backups are not erased by encryption. Do not reopen an encrypted wallet in an older Core version.");
        });
        if !open {
            self.wallet_security.clear();
        }
        self.wallet_security.open = open;
        if lock {
            vault::lock_all();
            self.wallet_security.clear();
            self.import_key_dialog.secret_key_hex.zeroize();
            self.eth_wallet_dialog.import_private_key.zeroize();
            self.wallet_security.pending_lock = true;
            self.wallet_security.message =
                "Blocking new signing actions. Waiting for in-flight wallet work to finish..."
                    .into();
            if self
                .miner
                .as_ref()
                .is_some_and(|m| m.mode.pool_id().is_some())
            {
                self.stop_mining();
            }
        } else if let Some(job) = action {
            self.start_wallet_job(job);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn password_widgets_discard_undo_history() {
        egui::__run_test_ui(|ui| {
            let mut password = "synthetic widget secret".to_string();
            let response = secret_edit(ui, &mut password, 250.0);
            let state = egui::text_edit::TextEditState::load(ui.ctx(), response.id).unwrap();
            let undoer = state.undoer();
            assert!(!undoer.is_in_flux());
            assert!(!undoer.has_undo(&(egui::text::CCursorRange::default(), String::new())));
            password.zeroize();
        });
    }

    #[test]
    fn ethereum_migration_preserves_keys_and_public_ui_never_holds_them() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("ethereum.json");
        let mut book = EthereumWalletBook::default();
        book.wallets
            .push(generate_ethereum_wallet_entry("offline fixture").unwrap());
        let key = book.wallets[0].private_key_hex.clone();
        let address = book.wallets[0].address.clone();
        std::fs::write(&path, serde_json::to_vec_pretty(&book).unwrap()).unwrap();
        let backup = encrypt_eth(&path, "synthetic ETH password 123").unwrap();
        assert!(backup.exists());
        assert!(
            !String::from_utf8_lossy(&std::fs::read(vault::vault_path(&path)).unwrap())
                .contains(&key)
        );
        let public = read_eth(&path, true).unwrap();
        assert_eq!(public.wallets[0].private_key_hex, "");
        assert_eq!(public.wallets[0].address, address);
        let saved = persist_eth(&path, &public).unwrap();
        assert!(persist_eth(&path, &public).is_err());
        assert_eq!(
            read_eth(&path, false).unwrap().wallets[0].private_key_hex,
            key
        );
        assert!(saved.wallets[0].private_key_hex.is_empty());
        vault::lock(&path).unwrap();
        assert!(read_eth(&path, false).is_err());
        assert!(persist_eth(&path, &saved).is_err());
        assert_eq!(read_eth(&path, true).unwrap().wallets[0].address, address);
        std::fs::write(vault::vault_path(&path), b"broken").unwrap();
        assert!(read_eth(&path, true).is_err());
        assert!(persist_eth(&path, &EthereumWalletBook::default()).is_err());
    }
}
