//! Native wallet adapter. Chain validation never needs a wallet passphrase.
use crate::{
    wallet_vault::{self as vault, Access, State},
    *,
};
use zeroize::{Zeroize, Zeroizing};

pub fn wallet_context(settings: &Settings) -> String {
    format!(
        "qub-wallet:{}:{}",
        settings.network.name, settings.network.address_prefix
    )
}
pub fn wallet_security_state(settings: &Settings) -> Result<State> {
    vault::state(
        &NodePaths::from_settings(settings).wallet_file,
        &wallet_context(settings),
    )
}
pub fn wallet_public_copy(wallet: &WalletFile) -> WalletFile {
    let mut public = wallet.clone();
    for key in &mut public.keys {
        key.secret_key_hex.zeroize();
    }
    public
}
fn public_value(wallet: &WalletFile) -> Result<serde_json::Value> {
    Ok(serde_json::to_value(wallet_public_copy(wallet))?)
}
pub fn validate_wallet_secrets(wallet: &WalletFile, settings: &Settings) -> Result<()> {
    wallet.ensure_network(settings)?;
    if wallet.version != 1 {
        bail!("Unsupported wallet version; no file changed");
    }
    if wallet.default_index.is_some_and(|i| i >= wallet.keys.len()) {
        bail!("Invalid default wallet address");
    }
    let mut addresses = HashSet::new();
    for key in &wallet.keys {
        let secret = secret_key_from_hex(&key.secret_key_hex)?;
        let public = public_key_from_secret(&secret);
        let address =
            address_from_public_key(&settings.network.address_prefix, &public).to_string();
        if address != key.address
            || hex::encode(public.serialize()) != key.public_key_hex.to_lowercase()
        {
            bail!("Wallet key/address mismatch; no migration performed");
        }
        if !addresses.insert(address) {
            bail!("Duplicate wallet address; no migration performed");
        }
    }
    Ok(())
}
pub fn validate_wallet_payload(
    raw: &[u8],
    public: &serde_json::Value,
    settings: &Settings,
) -> Result<()> {
    let wallet: WalletFile = serde_json::from_slice(raw)?;
    validate_wallet_secrets(&wallet, settings)?;
    if public_value(&wallet)? != *public {
        bail!("Wallet public index does not match the encrypted keys");
    }
    Ok(())
}
pub fn load_wallet(settings: &Settings, public_only: bool) -> Result<WalletFile> {
    let paths = NodePaths::from_settings(settings);
    paths.ensure_dirs()?;
    let context = wallet_context(settings);
    let state = vault::state(&paths.wallet_file, &context)?;
    let mut wallet = match state {
        State::Missing => WalletFile::new(&settings.network.name),
        State::Legacy => serde_json::from_slice(&vault::read_bounded(&paths.wallet_file)?)?,
        State::Unlocked if !public_only => {
            let (raw, digest) = vault::read_secret(&paths.wallet_file, &context, Access::Full)?;
            let mut wallet: WalletFile = serde_json::from_slice(&raw)?;
            wallet.loaded_digest = Some(digest);
            wallet
        }
        _ => {
            let (index, digest) = vault::public_index(&paths.wallet_file, &context)?;
            let mut wallet: WalletFile = serde_json::from_value(index)?;
            if wallet.keys.iter().any(|k| !k.secret_key_hex.is_empty()) {
                bail!("Private key found in the public index; no wallet was loaded");
            }
            wallet.loaded_digest = Some(digest);
            wallet
        }
    };
    wallet.ensure_network(settings)?;
    if public_only {
        for key in &mut wallet.keys {
            key.secret_key_hex.zeroize();
        }
    }
    Ok(wallet)
}
pub fn load_wallet_for_mining(settings: &Settings) -> Result<WalletFile> {
    let paths = NodePaths::from_settings(settings);
    let context = wallet_context(settings);
    if !vault::vault_path(&paths.wallet_file).try_exists()? {
        return load_wallet(settings, false);
    }
    let (raw, digest) = vault::read_secret(&paths.wallet_file, &context, Access::Mining)?;
    let mut wallet: WalletFile = serde_json::from_slice(&raw)?;
    wallet.ensure_network(settings)?;
    wallet.loaded_digest = Some(digest);
    Ok(wallet)
}
pub fn encrypt_wallet(settings: &Settings, password: &str) -> Result<PathBuf> {
    let paths = NodePaths::from_settings(settings);
    paths.ensure_dirs()?;
    match vault::state(&paths.wallet_file, &wallet_context(settings))? {
        State::Missing | State::Legacy => {}
        _ => bail!("Wallet is already encrypted or needs migration recovery"),
    }
    let (raw, expected) = if paths.wallet_file.try_exists()? {
        let raw = vault::read_bounded(&paths.wallet_file)?;
        let digest = vault::fingerprint(&raw);
        (raw, Some(digest))
    } else {
        (
            Zeroizing::new(serde_json::to_vec_pretty(&WalletFile::new(
                &settings.network.name,
            ))?),
            None,
        )
    };
    let wallet: WalletFile = serde_json::from_slice(&raw)?;
    validate_wallet_secrets(&wallet, settings)?;
    vault::initialize(
        &paths.wallet_file,
        &wallet_context(settings),
        &raw,
        public_value(&wallet)?,
        expected.as_deref(),
        password,
    )
}
pub fn unlock_wallet(settings: &Settings, password: &str, access: Access) -> Result<()> {
    vault::unlock(
        &NodePaths::from_settings(settings).wallet_file,
        &wallet_context(settings),
        password,
        access,
        |raw, index| validate_wallet_payload(raw, index, settings),
    )
}
pub fn change_wallet_password(settings: &Settings, old: &str, new: &str) -> Result<PathBuf> {
    vault::change_password(
        &NodePaths::from_settings(settings).wallet_file,
        &wallet_context(settings),
        old,
        new,
        |raw, index| validate_wallet_payload(raw, index, settings),
    )
}
pub fn persist_wallet(settings: &Settings, wallet: &WalletFile) -> Result<()> {
    let paths = NodePaths::from_settings(settings);
    paths.ensure_dirs()?;
    validate_wallet_secrets(wallet, settings)?;
    let raw = Zeroizing::new(serde_json::to_vec_pretty(wallet)?);
    match vault::state(&paths.wallet_file, &wallet_context(settings))? {
        State::Missing | State::Legacy => {
            // Existing plaintext compatibility only. The GUI requires encryption
            // before creating/importing keys in this release.
            let text = Zeroizing::new(String::from_utf8(raw.to_vec())?);
            write_text_replace(&paths.wallet_file, &text)
        }
        _ => {
            let expected = wallet
                .loaded_digest
                .as_deref()
                .context("Wallet revision missing; reload before saving")?;
            vault::save(
                &paths.wallet_file,
                &wallet_context(settings),
                &raw,
                public_value(wallet)?,
                expected,
            )?;
            Ok(())
        }
    }
}

pub fn vault_present_for_settings(settings: &Settings) -> Result<bool> {
    wallet_vault::vault_path(&NodePaths::from_settings(settings).wallet_file)
        .try_exists()
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, Settings, WalletFile) {
        let directory = tempfile::tempdir().unwrap();
        let mut settings = Settings::load_from_path("config/mainnet.toml").unwrap();
        settings.node.data_dir = directory.path().to_string_lossy().into_owned();
        let secret = secret_key_from_hex(&hex::encode([42u8; 32])).unwrap();
        let public = public_key_from_secret(&secret);
        let mut wallet = WalletFile::new(&settings.network.name);
        wallet.keys.push(WalletKey {
            address: address_from_public_key(&settings.network.address_prefix, &public).to_string(),
            public_key_hex: hex::encode(public.serialize()),
            secret_key_hex: hex::encode([42u8; 32]),
            label: "PUBLIC SYNTHETIC TEST KEY - NEVER FUND".into(),
            created_height: 0,
        });
        wallet.default_index = Some(0);
        let path = NodePaths::from_settings(&settings).wallet_file;
        paths_for_test(&settings);
        fs::write(path, serde_json::to_vec_pretty(&wallet).unwrap()).unwrap();
        (directory, settings, wallet)
    }
    fn paths_for_test(settings: &Settings) {
        NodePaths::from_settings(settings).ensure_dirs().unwrap();
    }
    #[test]
    fn native_round_trip_addresses_signatures_scopes_and_backup() {
        let (_directory, settings, before) = fixture();
        let path = NodePaths::from_settings(&settings).wallet_file;
        let backup = encrypt_wallet(&settings, "synthetic native password 123").unwrap();
        let after = load_or_init_wallet(&settings).unwrap();
        assert_eq!(before.default_address(), after.default_address());
        assert_eq!(before.keys[0].secret_key_hex, after.keys[0].secret_key_hex);
        let message = Message::from_digest([9u8; 32]);
        let secp = Secp256k1::new();
        let signature = secp.sign_ecdsa(
            &message,
            &secret_key_from_hex(&after.keys[0].secret_key_hex).unwrap(),
        );
        secp.verify_ecdsa(
            &message,
            &signature,
            &public_key_from_secret(&secret_key_from_hex(&before.keys[0].secret_key_hex).unwrap()),
        )
        .unwrap();
        vault::lock(&path).unwrap();
        let public = load_or_init_wallet(&settings).unwrap();
        assert_eq!(public.default_address(), before.default_address());
        assert!(public.keys[0].secret_key_hex.is_empty());
        assert!(save_wallet(&settings, &public).is_err());
        assert!(unlock_wallet(&settings, "wrong password", Access::Full).is_err());
        unlock_wallet(&settings, "synthetic native password 123", Access::Mining).unwrap();
        assert!(load_or_init_wallet(&settings).unwrap().keys[0]
            .secret_key_hex
            .is_empty());
        assert_eq!(
            load_wallet_for_mining(&settings).unwrap().keys[0].secret_key_hex,
            before.keys[0].secret_key_hex
        );
        assert!(save_wallet(&settings, &load_wallet_for_mining(&settings).unwrap()).is_err());
        let restore = tempfile::tempdir().unwrap();
        let mut restored = settings.clone();
        restored.node.data_dir = restore.path().to_string_lossy().into_owned();
        paths_for_test(&restored);
        fs::copy(
            backup,
            vault::vault_path(&NodePaths::from_settings(&restored).wallet_file),
        )
        .unwrap();
        unlock_wallet(&restored, "synthetic native password 123", Access::Full).unwrap();
        assert_eq!(
            load_or_init_wallet(&restored).unwrap().keys[0].secret_key_hex,
            before.keys[0].secret_key_hex
        );
    }
    #[test]
    fn native_changes_are_encrypted_and_stale_or_invalid_wallet_cannot_overwrite() {
        let (_directory, settings, _) = fixture();
        encrypt_wallet(&settings, "synthetic native password 123").unwrap();
        let mut wallet = load_or_init_wallet(&settings).unwrap();
        let stale = wallet.clone();
        wallet.create_key(&settings, "second fixture", 0).unwrap();
        save_wallet(&settings, &wallet).unwrap();
        assert!(save_wallet(&settings, &stale).is_err());
        assert_eq!(load_or_init_wallet(&settings).unwrap().keys.len(), 2);
        let path = NodePaths::from_settings(&settings).wallet_file;
        let ciphertext = fs::read(vault::vault_path(&path)).unwrap();
        assert!(!String::from_utf8_lossy(&ciphertext).contains(&wallet.keys[1].secret_key_hex));
        let mut bad = load_or_init_wallet(&settings).unwrap();
        bad.keys[0].address = "invalid address".into();
        assert!(save_wallet(&settings, &bad).is_err());
        assert_eq!(ciphertext, fs::read(vault::vault_path(&path)).unwrap());
        fs::write(vault::vault_path(&path), b"broken encrypted file").unwrap();
        assert!(load_or_init_wallet(&settings).is_err());
        assert!(save_wallet(&settings, &WalletFile::new("mainnet")).is_err());
    }
}
