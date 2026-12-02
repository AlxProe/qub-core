//! Password-protected local storage. This module never signs or broadcasts.
//! The encrypted sidecar is authoritative: a damaged sidecar MUST NOT cause a
//! fallback to the legacy file, an empty wallet, or a new address.
use anyhow::{bail, Context, Result};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    aead::{Aead, Payload},
    KeyInit, XChaCha20Poly1305, XNonce,
};
use fs2::FileExt;
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const MAX_PLAIN: usize = 4 * 1024 * 1024;
const MAX_FILE: usize = 10 * 1024 * 1024;
const FORMAT: &str = "QUB-LOCAL-VAULT";
const MEMORY_KIB: u32 = 65_536;
const ITERATIONS: u32 = 3;
const LANES: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Full,
    Mining,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Missing,
    Legacy,
    Locked,
    MiningOnly,
    Unlocked,
    LegacyRemains,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Header {
    format: String,
    version: u32,
    context: String,
    kdf: String,
    memory_kib: u32,
    iterations: u32,
    lanes: u32,
    salt: String,
    cipher: String,
    nonce: String,
    public: Value,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    header: Header,
    ciphertext: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Marker {
    qub_wallet_migrated: String,
    version: u32,
}

struct Session {
    key: Zeroizing<[u8; 32]>,
    digest: String,
    access: Access,
    expires: Option<Instant>,
}
static SESSIONS: OnceLock<Mutex<HashMap<PathBuf, Session>>> = OnceLock::new();
fn sessions() -> &'static Mutex<HashMap<PathBuf, Session>> {
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn vault_path(legacy: &Path) -> PathBuf {
    let mut name = legacy.as_os_str().to_os_string();
    name.push(".vault");
    PathBuf::from(name)
}
fn session_id(legacy: &Path) -> Result<PathBuf> {
    let parent = legacy.parent().unwrap_or(Path::new("."));
    Ok(fs::canonicalize(parent)?.join(legacy.file_name().context("wallet filename missing")?))
}
pub fn fingerprint(raw: &[u8]) -> String {
    hex::encode(Sha256::digest(raw))
}
pub fn read_bounded(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let meta = fs::symlink_metadata(path).context("read wallet metadata")?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        bail!("Wallet must be a regular file, not a link");
    }
    if meta.len() > MAX_FILE as u64 {
        bail!("Wallet file exceeds the supported size limit");
    }
    let mut data = Zeroizing::new(Vec::new());
    File::open(path)?
        .take((MAX_FILE + 1) as u64)
        .read_to_end(&mut data)?;
    if data.len() > MAX_FILE {
        bail!("Wallet file exceeds the supported size limit");
    }
    Ok(data)
}
fn parse(raw: &[u8], context: &str) -> Result<Envelope> {
    if raw.len() > MAX_FILE {
        bail!("Vault exceeds the supported size limit");
    }
    let e: Envelope = serde_json::from_slice(raw)
        .context("Invalid encrypted wallet; no fallback or reset was performed")?;
    let h = &e.header;
    if h.format != FORMAT
        || h.version != 1
        || h.context != context
        || h.kdf != "argon2id-v19"
        || h.memory_kib != MEMORY_KIB
        || h.iterations != ITERATIONS
        || h.lanes != LANES
        || h.cipher != "xchacha20poly1305"
    {
        bail!("Unsupported vault format, network, cipher or KDF parameters");
    }
    if h.salt.len() != 32
        || h.nonce.len() != 48
        || e.ciphertext.len() < 32
        || e.ciphertext.len() > 2 * (MAX_PLAIN + 16)
    {
        bail!("Invalid encrypted wallet lengths");
    }
    if hex::decode(&h.salt)?.len() != 16
        || hex::decode(&h.nonce)?.len() != 24
        || e.ciphertext.len() % 2 != 0
    {
        bail!("Invalid encrypted wallet encoding");
    }
    Ok(e)
}
fn derive(password: &str, salt: &[u8]) -> Result<Zeroizing<[u8; 32]>> {
    if password.is_empty() || password.len() > 1024 {
        bail!("Passphrase must contain 1–1024 UTF-8 bytes");
    }
    let params = Params::new(MEMORY_KIB, ITERATIONS, LANES, Some(32))
        .map_err(|_| anyhow::anyhow!("Invalid KDF policy"))?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut *key)
        .map_err(|_| anyhow::anyhow!("Could not derive the wallet key"))?;
    Ok(key)
}
pub fn validate_new_password(password: &str) -> Result<()> {
    if password.chars().count() < 12 || password.len() > 1024 || password.trim().is_empty() {
        bail!("Use a unique passphrase of at least 12 characters (at most 1024 UTF-8 bytes)");
    }
    Ok(())
}
fn random<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0u8; N];
    OsRng
        .try_fill_bytes(&mut out)
        .map_err(|_| anyhow::anyhow!("Secure randomness unavailable"))?;
    Ok(out)
}
fn decrypt(e: &Envelope, key: &[u8; 32]) -> Result<Zeroizing<Vec<u8>>> {
    let aad = serde_json::to_vec(&e.header)?;
    let nonce = hex::decode(&e.header.nonce)?;
    let ciphertext = hex::decode(&e.ciphertext)?;
    let plain = XChaCha20Poly1305::new(key.into())
        .decrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: &ciphertext,
                aad: &aad,
            },
        )
        .map_err(|_| anyhow::anyhow!("Wrong passphrase or damaged wallet. No file was changed."))?;
    Ok(Zeroizing::new(plain))
}
fn encrypt(mut header: Header, plain: &[u8], key: &[u8; 32]) -> Result<Vec<u8>> {
    if plain.len() > MAX_PLAIN {
        bail!("Wallet payload exceeds the supported size limit");
    }
    header.nonce = hex::encode(random::<24>()?);
    let nonce = hex::decode(&header.nonce)?;
    let aad = serde_json::to_vec(&header)?;
    let ciphertext = XChaCha20Poly1305::new(key.into())
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plain,
                aad: &aad,
            },
        )
        .map_err(|_| anyhow::anyhow!("Could not encrypt wallet"))?;
    let e = Envelope {
        header,
        ciphertext: hex::encode(ciphertext),
    };
    // Verify the exact encrypted payload before writing any file.
    if decrypt(&e, key)?.as_slice() != plain {
        bail!("Encrypted wallet verification failed");
    }
    Ok(serde_json::to_vec_pretty(&e)?)
}
fn marker_bytes(legacy: &Path) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec_pretty(&Marker {
        qub_wallet_migrated: vault_path(legacy)
            .file_name()
            .context("vault filename")?
            .to_string_lossy()
            .to_string(),
        version: 1,
    })?)
}
fn legacy_is_marker(legacy: &Path) -> Result<bool> {
    if !legacy.try_exists()? {
        return Ok(true);
    }
    let raw = read_bounded(legacy)?;
    let Ok(marker) = serde_json::from_slice::<Marker>(&raw) else {
        return Ok(false);
    };
    Ok(marker.version == 1
        && marker.qub_wallet_migrated
            == vault_path(legacy)
                .file_name()
                .context("vault filename")?
                .to_string_lossy())
}
fn expired(s: &Session) -> bool {
    s.expires.is_some_and(|t| Instant::now() >= t)
}
pub fn state(legacy: &Path, context: &str) -> Result<State> {
    let path = vault_path(legacy);
    if !path.try_exists()? {
        if legacy.try_exists()? {
            if legacy_is_marker(legacy)? {
                bail!("Encrypted wallet is missing. Restore the encrypted backup; do not create a replacement wallet.");
            }
            return Ok(State::Legacy);
        }
        return Ok(State::Missing);
    }
    let raw = read_bounded(&path)?;
    parse(&raw, context)?;
    if !legacy_is_marker(legacy)? {
        return Ok(State::LegacyRemains);
    }
    let id = session_id(legacy)?;
    let mut sessions = sessions()
        .lock()
        .map_err(|_| anyhow::anyhow!("Wallet session unavailable"))?;
    if sessions
        .get(&id)
        .is_some_and(|s| expired(s) || s.digest != fingerprint(&raw))
    {
        sessions.remove(&id);
    }
    Ok(match sessions.get(&id).map(|s| s.access) {
        Some(Access::Full) => State::Unlocked,
        Some(Access::Mining) => State::MiningOnly,
        None => State::Locked,
    })
}
pub fn public_index(legacy: &Path, context: &str) -> Result<(Value, String)> {
    let raw = read_bounded(&vault_path(legacy))?;
    let e = parse(&raw, context)?;
    Ok((e.header.public, fingerprint(&raw)))
}
pub fn unlock(
    legacy: &Path,
    context: &str,
    password: &str,
    access: Access,
    validate: impl FnOnce(&[u8], &Value) -> Result<()>,
) -> Result<()> {
    let raw = read_bounded(&vault_path(legacy))?;
    let e = parse(&raw, context)?;
    let key = derive(password, &hex::decode(&e.header.salt)?)?;
    let plain = decrypt(&e, &key)?;
    validate(&plain, &e.header.public)?;
    // A changed file is never silently accepted after the expensive KDF.
    if fingerprint(&read_bounded(&vault_path(legacy))?) != fingerprint(&raw) {
        bail!("Wallet changed during unlock; retry");
    }
    let expires = if access == Access::Full {
        Some(Instant::now() + Duration::from_secs(600))
    } else {
        None
    };
    sessions()
        .lock()
        .map_err(|_| anyhow::anyhow!("Wallet session unavailable"))?
        .insert(
            session_id(legacy)?,
            Session {
                key,
                digest: fingerprint(&raw),
                access,
                expires,
            },
        );
    Ok(())
}
pub fn lock(legacy: &Path) -> Result<()> {
    sessions()
        .lock()
        .map_err(|_| anyhow::anyhow!("Wallet session unavailable"))?
        .remove(&session_id(legacy)?);
    Ok(())
}
/// Remove expired cached keys even when no signing/read request arrives.
pub fn expire_sessions() {
    if let Ok(mut sessions) = sessions().lock() {
        sessions.retain(|_, session| !expired(session));
    }
}
pub fn lock_all() {
    if let Ok(mut s) = sessions().lock() {
        s.clear();
    }
}
pub fn read_secret(
    legacy: &Path,
    context: &str,
    required: Access,
) -> Result<(Zeroizing<Vec<u8>>, String)> {
    let raw = read_bounded(&vault_path(legacy))?;
    let e = parse(&raw, context)?;
    let id = session_id(legacy)?;
    let mut sessions = sessions()
        .lock()
        .map_err(|_| anyhow::anyhow!("Wallet session unavailable"))?;
    if sessions
        .get(&id)
        .is_some_and(|s| expired(s) || s.digest != fingerprint(&raw))
    {
        sessions.remove(&id);
    }
    let s = sessions
        .get(&id)
        .context("Wallet is locked. Unlock it in Wallet security first.")?;
    if required == Access::Full && s.access != Access::Full {
        bail!("Wallet is unlocked for mining only. Unlock for transactions first.");
    }
    Ok((decrypt(&e, &s.key)?, s.digest.clone()))
}

struct WriteLock(File);
impl Drop for WriteLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.0);
    }
}
fn open_new_private(path: &Path) -> Result<File> {
    let mut o = OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    Ok(o.open(path)?)
}
fn write_lock(legacy: &Path) -> Result<WriteLock> {
    let parent = legacy.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut name = legacy.as_os_str().to_os_string();
    name.push(".vault.lock");
    let path = PathBuf::from(name);
    if path.try_exists()? && fs::symlink_metadata(&path)?.file_type().is_symlink() {
        bail!("Wallet lock file must not be a link");
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let f = options.open(path)?;
    FileExt::try_lock_exclusive(&f)
        .context("Another process is changing this wallet; close it and retry")?;
    Ok(WriteLock(f))
}
fn atomic_write(path: &Path, raw: &[u8]) -> Result<()> {
    if path.try_exists()? && !fs::symlink_metadata(path)?.is_file() {
        bail!("Wallet target is not a regular file");
    }
    let parent = path.parent().context("Wallet parent directory missing")?;
    let tmp = parent.join(format!(".qub-vault-{}.tmp", hex::encode(random::<16>()?)));
    let result = (|| -> Result<()> {
        let mut f = open_new_private(&tmp)?;
        f.write_all(raw)?;
        f.sync_all()?;
        drop(f);
        // Same-directory atomic replacement. No remove-then-rename fallback,
        // and no temporary plaintext or plaintext .bak file.
        fs::rename(&tmp, path)
            .context("Atomic wallet replacement failed; existing file was preserved")?;
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
fn backup_bytes(legacy: &Path, raw: &[u8]) -> Result<PathBuf> {
    let parent = legacy.parent().context("Wallet parent directory missing")?;
    let filename = legacy
        .file_name()
        .context("Wallet filename missing")?
        .to_string_lossy();
    let path = parent.join(format!(
        "{filename}.encrypted-backup-{}.vault",
        hex::encode(random::<12>()?)
    ));
    let mut f = open_new_private(&path)?;
    f.write_all(raw)?;
    f.sync_all()?;
    drop(f);
    if read_bounded(&path)?.as_slice() != raw {
        bail!("Encrypted backup verification failed");
    }
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(path)
}
// Failure injection exists only in unit-test binaries, never in shipped Core.
#[cfg(test)]
thread_local! { static MIGRATION_FAILURE: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") }; }
#[cfg(test)]
fn migration_checkpoint(stage: &str) -> Result<()> {
    if MIGRATION_FAILURE.with(|f| f.get() == stage) {
        bail!("Synthetic interrupted migration at {stage}");
    }
    Ok(())
}

/// Encrypts an exact existing legacy document, or a caller-provided empty new
/// wallet. A verified encrypted backup is persisted before the primary vault.
pub fn initialize(
    legacy: &Path,
    context: &str,
    plain: &[u8],
    public: Value,
    expected_legacy: Option<&str>,
    password: &str,
) -> Result<PathBuf> {
    validate_new_password(password)?;
    let salt = random::<16>()?;
    let key = derive(password, &salt)?;
    let header = Header {
        format: FORMAT.into(),
        version: 1,
        context: context.into(),
        kdf: "argon2id-v19".into(),
        memory_kib: MEMORY_KIB,
        iterations: ITERATIONS,
        lanes: LANES,
        salt: hex::encode(salt),
        cipher: "xchacha20poly1305".into(),
        nonce: String::new(),
        public,
    };
    let raw = encrypt(header, plain, &key)?;
    let _guard = write_lock(legacy)?;
    if vault_path(legacy).try_exists()? {
        bail!("An encrypted wallet already exists; it was not overwritten");
    }
    match expected_legacy {
        Some(expected) => {
            if fingerprint(&read_bounded(legacy)?) != expected {
                bail!("Legacy wallet changed; encryption cancelled");
            }
        }
        None => {
            if legacy.try_exists()? {
                bail!("A wallet appeared during setup; encryption cancelled");
            }
        }
    }
    let backup = backup_bytes(legacy, &raw)?;
    #[cfg(test)]
    migration_checkpoint("after_backup")?;
    atomic_write(&vault_path(legacy), &raw)?;
    #[cfg(test)]
    migration_checkpoint("after_primary")?;
    if read_bounded(&vault_path(legacy))?.as_slice() != raw.as_slice() {
        bail!("Encrypted wallet read-back failed; retain the encrypted backup");
    }
    // On interruption before this step, State::LegacyRemains tells the UI to
    // finish cleanup, never to claim that all local plaintext was removed.
    atomic_write(legacy, &marker_bytes(legacy)?)?;
    #[cfg(test)]
    migration_checkpoint("after_marker")?;
    sessions()
        .lock()
        .map_err(|_| anyhow::anyhow!("Wallet session unavailable"))?
        .insert(
            session_id(legacy)?,
            Session {
                key,
                digest: fingerprint(&raw),
                access: Access::Full,
                expires: Some(Instant::now() + Duration::from_secs(600)),
            },
        );
    Ok(backup)
}
/// CAS prevents stale loaded wallets and concurrent processes losing keys.
pub fn save(
    legacy: &Path,
    context: &str,
    plain: &[u8],
    public: Value,
    expected: &str,
) -> Result<String> {
    let _guard = write_lock(legacy)?;
    if !legacy_is_marker(legacy)? {
        bail!("A legacy plaintext wallet remains. Resolve it in Wallet security before saving.");
    }
    let raw = read_bounded(&vault_path(legacy))?;
    let mut e = parse(&raw, context)?;
    if fingerprint(&raw) != expected {
        bail!("Wallet changed since it was loaded; no changes were written");
    }
    let id = session_id(legacy)?;
    let mut sessions = sessions()
        .lock()
        .map_err(|_| anyhow::anyhow!("Wallet session unavailable"))?;
    if sessions.get(&id).is_some_and(expired) {
        sessions.remove(&id);
    }
    let s = sessions
        .get_mut(&id)
        .context("Wallet is locked. Unlock before saving.")?;
    if s.access != Access::Full || s.digest != expected {
        bail!("Full wallet unlock is required before saving");
    }
    e.header.public = public;
    let bytes = encrypt(e.header, plain, &s.key)?;
    atomic_write(&vault_path(legacy), &bytes)?;
    s.digest = fingerprint(&bytes);
    Ok(s.digest.clone())
}
pub fn backup(legacy: &Path, context: &str) -> Result<PathBuf> {
    let _guard = write_lock(legacy)?;
    let raw = read_bounded(&vault_path(legacy))?;
    parse(&raw, context)?;
    backup_bytes(legacy, &raw)
}
pub fn change_password(
    legacy: &Path,
    context: &str,
    old: &str,
    new: &str,
    validate: impl FnOnce(&[u8], &Value) -> Result<()>,
) -> Result<PathBuf> {
    validate_new_password(new)?;
    let raw = read_bounded(&vault_path(legacy))?;
    let mut e = parse(&raw, context)?;
    let old_key = derive(old, &hex::decode(&e.header.salt)?)?;
    let plain = decrypt(&e, &old_key)?;
    validate(&plain, &e.header.public)?;
    let salt = random::<16>()?;
    let key = derive(new, &salt)?;
    e.header.salt = hex::encode(salt);
    let replacement = encrypt(e.header, &plain, &key)?;
    let _guard = write_lock(legacy)?;
    if !legacy_is_marker(legacy)? {
        bail!("Resolve the remaining legacy wallet before changing the passphrase");
    }
    if fingerprint(&read_bounded(&vault_path(legacy))?) != fingerprint(&raw) {
        bail!("Wallet changed during passphrase update; retry");
    }
    let backup = backup_bytes(legacy, &replacement)?;
    atomic_write(&vault_path(legacy), &replacement)?;
    lock(legacy)?;
    Ok(backup)
}
/// Complete an interrupted migration only if the legacy bytes still match the
/// authenticated payload. Changed/extra keys are never discarded automatically.
pub fn finish_migration(legacy: &Path, context: &str) -> Result<()> {
    let _guard = write_lock(legacy)?;
    if legacy_is_marker(legacy)? {
        return Ok(());
    }
    let (plain, _) = read_secret(legacy, context, Access::Full)?;
    if read_bounded(legacy)?.as_slice() != plain.as_slice() {
        bail!("Legacy wallet differs from the encrypted wallet. Preserve both files for recovery.");
    }
    atomic_write(legacy, &marker_bytes(legacy)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_migration_keeps_recoverable_keys_at_every_commit_boundary() {
        struct ClearFailure;
        impl Drop for ClearFailure {
            fn drop(&mut self) {
                MIGRATION_FAILURE.with(|f| f.set(""));
            }
        }
        for stage in ["after_backup", "after_primary", "after_marker"] {
            let (_dir, path) = setup();
            fs::write(&path, b"synthetic recoverable payload").unwrap();
            let _clear = ClearFailure;
            MIGRATION_FAILURE.with(|f| f.set(stage));
            let result = initialize(
                &path,
                "fixture",
                b"synthetic recoverable payload",
                Value::Null,
                Some(&fingerprint(b"synthetic recoverable payload")),
                "synthetic recovery password",
            );
            assert!(result.is_err());
            MIGRATION_FAILURE.with(|f| f.set(""));
            let backups: Vec<_> = fs::read_dir(path.parent().unwrap())
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| {
                    p.file_name()
                        .unwrap()
                        .to_string_lossy()
                        .contains("encrypted-backup")
                })
                .collect();
            assert_eq!(backups.len(), 1);
            let restored = path.with_file_name("restore.json");
            fs::copy(&backups[0], vault_path(&restored)).unwrap();
            unlock(
                &restored,
                "fixture",
                "synthetic recovery password",
                Access::Full,
                |_, _| Ok(()),
            )
            .unwrap();
            assert_eq!(
                read_secret(&restored, "fixture", Access::Full)
                    .unwrap()
                    .0
                    .as_slice(),
                b"synthetic recoverable payload"
            );
            match stage {
                "after_backup" => {
                    assert_eq!(state(&path, "fixture").unwrap(), State::Legacy);
                    assert_eq!(fs::read(&path).unwrap(), b"synthetic recoverable payload");
                }
                "after_primary" => {
                    assert_eq!(state(&path, "fixture").unwrap(), State::LegacyRemains);
                    unlock(
                        &path,
                        "fixture",
                        "synthetic recovery password",
                        Access::Full,
                        |_, _| Ok(()),
                    )
                    .unwrap();
                    finish_migration(&path, "fixture").unwrap();
                }
                _ => {
                    assert_eq!(state(&path, "fixture").unwrap(), State::Locked);
                    unlock(
                        &path,
                        "fixture",
                        "synthetic recovery password",
                        Access::Full,
                        |_, _| Ok(()),
                    )
                    .unwrap();
                }
            }
        }
    }
    #[test]
    fn validation_failure_never_creates_unlock_session_or_accepts_oversized_input() {
        let (_dir, path) = setup();
        init(&path);
        lock(&path).unwrap();
        assert!(unlock(
            &path,
            "test-qub",
            "test passphrase only 123",
            Access::Full,
            |_, _| bail!("synthetic key mismatch")
        )
        .is_err());
        assert!(read_secret(&path, "test-qub", Access::Full).is_err());
        assert!(parse(&vec![b' '; MAX_FILE + 1], "test-qub").is_err());
        assert!(validate_new_password("too short").is_err());
        assert!(validate_new_password(&"a".repeat(1025)).is_err());
        let raw = fs::read(vault_path(&path)).unwrap();
        let mut envelope: Envelope = serde_json::from_slice(&raw).unwrap();
        envelope.ciphertext.replace_range(
            0..2,
            if &envelope.ciphertext[0..2] == "00" {
                "01"
            } else {
                "00"
            },
        );
        fs::write(vault_path(&path), serde_json::to_vec(&envelope).unwrap()).unwrap();
        assert!(unlock(
            &path,
            "test-qub",
            "test passphrase only 123",
            Access::Full,
            |_, _| Ok(())
        )
        .is_err());
    }

    fn setup() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("wallet.json");
        (d, p)
    }
    fn init(p: &Path) -> PathBuf {
        fs::write(p, b"private-test-key-not-real").unwrap();
        initialize(
            p,
            "test-qub",
            b"private-test-key-not-real",
            serde_json::json!({"address":"public"}),
            Some(&fingerprint(b"private-test-key-not-real")),
            "test passphrase only 123",
        )
        .unwrap()
    }
    #[test]
    fn migration_lock_authentication_backup_and_scopes() {
        let (_d, p) = setup();
        let b = init(&p);
        assert_eq!(state(&p, "test-qub").unwrap(), State::Unlocked);
        let (plain, revision) = read_secret(&p, "test-qub", Access::Full).unwrap();
        assert_eq!(&*plain, b"private-test-key-not-real");
        for path in [&p, &vault_path(&p), &b] {
            assert!(!String::from_utf8_lossy(&fs::read(path).unwrap())
                .contains("private-test-key-not-real"));
        }
        let before = fs::read(vault_path(&p)).unwrap();
        lock(&p).unwrap();
        assert!(read_secret(&p, "test-qub", Access::Full).is_err());
        assert!(
            unlock(&p, "test-qub", "wrong passphrase", Access::Full, |_, _| Ok(
                ()
            ))
            .is_err()
        );
        assert_eq!(before, fs::read(vault_path(&p)).unwrap());
        unlock(
            &p,
            "test-qub",
            "test passphrase only 123",
            Access::Mining,
            |_, _| Ok(()),
        )
        .unwrap();
        assert!(read_secret(&p, "test-qub", Access::Mining).is_ok());
        assert!(read_secret(&p, "test-qub", Access::Full).is_err());
        assert!(save(&p, "test-qub", b"new", Value::Null, &revision).is_err());
        let other = p.with_file_name("restored.json");
        fs::copy(&b, vault_path(&other)).unwrap();
        unlock(
            &other,
            "test-qub",
            "test passphrase only 123",
            Access::Full,
            |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(
            read_secret(&other, "test-qub", Access::Full)
                .unwrap()
                .0
                .as_slice(),
            plain.as_slice()
        );
    }
    #[test]
    fn tampering_limits_and_no_fallback() {
        let (_d, p) = setup();
        init(&p);
        let v = vault_path(&p);
        let original = fs::read(&v).unwrap();
        let mut e: Envelope = serde_json::from_slice(&original).unwrap();
        e.header.public = serde_json::json!({"address":"attacker"});
        fs::write(&v, serde_json::to_vec(&e).unwrap()).unwrap();
        assert!(unlock(
            &p,
            "test-qub",
            "test passphrase only 123",
            Access::Full,
            |_, _| Ok(())
        )
        .is_err());
        e.header.memory_kib = u32::MAX;
        assert!(parse(&serde_json::to_vec(&e).unwrap(), "test-qub").is_err());
        fs::write(&v, b"truncated").unwrap();
        fs::write(&p, b"private-test-key-not-real").unwrap();
        assert!(state(&p, "test-qub").is_err());
        fs::write(&v, &original).unwrap();
        assert!(state(&p, "wrong-network").is_err());
        assert_eq!(state(&p, "test-qub").unwrap(), State::LegacyRemains);
        unlock(
            &p,
            "test-qub",
            "test passphrase only 123",
            Access::Full,
            |_, _| Ok(()),
        )
        .unwrap();
        fs::write(&p, b"different-private-key").unwrap();
        assert!(finish_migration(&p, "test-qub").is_err());
        assert_eq!(fs::read(&p).unwrap(), b"different-private-key");
        fs::write(&p, b"private-test-key-not-real").unwrap();
        finish_migration(&p, "test-qub").unwrap();
        fs::remove_file(&v).unwrap();
        assert!(state(&p, "test-qub").is_err());
    }
    #[test]
    fn concurrent_writes_password_change_and_expiry() {
        let (_d, p) = setup();
        init(&p);
        let (_, rev) = read_secret(&p, "test-qub", Access::Full).unwrap();
        let first = fs::read(vault_path(&p)).unwrap();
        let updated = save(&p, "test-qub", b"updated-secret", Value::Null, &rev).unwrap();
        assert_ne!(first, fs::read(vault_path(&p)).unwrap());
        assert_ne!(rev, updated);
        assert!(save(&p, "test-qub", b"stale", Value::Null, &rev).is_err());
        let guard = write_lock(&p).unwrap();
        assert!(backup(&p, "test-qub").is_err());
        drop(guard);
        let current = fs::read(vault_path(&p)).unwrap();
        assert!(change_password(
            &p,
            "test-qub",
            "wrong",
            "replacement passphrase 789",
            |_, _| Ok(())
        )
        .is_err());
        assert_eq!(current, fs::read(vault_path(&p)).unwrap());
        change_password(
            &p,
            "test-qub",
            "test passphrase only 123",
            "replacement passphrase 789",
            |_, _| Ok(()),
        )
        .unwrap();
        assert!(unlock(
            &p,
            "test-qub",
            "test passphrase only 123",
            Access::Full,
            |_, _| Ok(())
        )
        .is_err());
        unlock(
            &p,
            "test-qub",
            "replacement passphrase 789",
            Access::Full,
            |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(
            read_secret(&p, "test-qub", Access::Full)
                .unwrap()
                .0
                .as_slice(),
            b"updated-secret"
        );
        sessions()
            .lock()
            .unwrap()
            .get_mut(&session_id(&p).unwrap())
            .unwrap()
            .expires = Some(Instant::now());
        assert!(read_secret(&p, "test-qub", Access::Full).is_err());
    }
}
