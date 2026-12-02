//! Offline regression tests of the actual Windows updater Rust bodies.
//! Network and PowerShell are fixture boundaries; no installer is executed.
#![cfg(test)]
#![allow(dead_code)]
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::{cell::RefCell, fs::{File, OpenOptions}, path::{Path, PathBuf}, time::Duration};

#[cfg(target_os = "windows")]
use std::os::windows::fs::OpenOptionsExt;
#[cfg(not(target_os = "windows"))]
trait FixtureOpenOptionsExt {
    fn share_mode(&mut self, mode: u32) -> &mut Self;
}
#[cfg(not(target_os = "windows"))]
impl FixtureOpenOptionsExt for OpenOptions {
    fn share_mode(&mut self, mode: u32) -> &mut Self {
        assert_eq!(mode, 1);
        self // Linux cannot validate Windows share-mode locking semantics.
    }
}

mod qubd {
    pub mod windows_signing {
        include!(concat!(env!("OUT_DIR"), "/src/windows_signing.rs"));
    }
}
const BUILD_CONFIG: &str = "mainnet";
const UPDATE_MANIFEST_MAX_BYTES: u64 = 1_048_576;
const UPDATE_INSTALLER_MAX_BYTES: u64 = 1_073_741_824;
const OFFICIAL: &str = "https://download.qubit-coin.io";
const CUSTOM: &str = "https://offline-fixture.invalid";
const PAYLOAD: &[u8] = b"Offline fixture bytes. This is not a PE executable.";

struct Fixture {
    dir: tempfile::TempDir,
    metadata: serde_json::Value,
    manifest: serde_json::Value,
    nonce: usize,
    download_failure: bool,
}
thread_local! { static FIXTURE: RefCell<Option<Fixture>> = const { RefCell::new(None) }; }
fn with_fixture<T>(f: impl FnOnce(&mut Fixture) -> T) -> T {
    FIXTURE.with(|state| f(state.borrow_mut().as_mut().expect("fixture initialized")))
}
fn reset(signed: bool) {
    let hash = hex::encode(Sha256::digest(PAYLOAD));
    FIXTURE.with(|state| *state.borrow_mut() = Some(Fixture {
        dir: tempfile::tempdir().unwrap(), nonce: 0, download_failure: false,
        metadata: serde_json::json!({"version":"1.8.9","product_name":"QUB Core",
            "signature_status":if signed {"Valid"} else {"NotSigned"},
            "signer":if signed {"CN=Offline Fixture"} else {""},
            "certificate_sha256":if signed {"ab".repeat(32)} else {String::new()},
            "timestamped":signed}),
        manifest: serde_json::json!({"version":"1.8.9","url":format!("{OFFICIAL}/QUB-Core.exe"),
            "sha256":hash,"size":PAYLOAD.len(),"channel":"mainnet-windows-x64","network":"mainnet"}),
    }));
}
fn reset_accepted() { reset(cfg!(feature="fixture-pinned")); }
fn app_write_path(value: &str) -> PathBuf {
    let path = with_fixture(|f| f.dir.path().join(value));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    path
}
fn hf128_unique_update_temp(prefix: &str, suffix: &str) -> PathBuf {
    let nonce = with_fixture(|f| { f.nonce += 1; f.nonce });
    app_write_path(&format!("data/updater/{prefix}-{nonce}.{suffix}"))
}
fn powershell_json_bounded(command: &str, _timeout: Duration) -> Result<serde_json::Value> {
    if command.contains("Get-AuthenticodeSignature") {
        Ok(with_fixture(|f| f.metadata.clone()))
    } else if command.contains("-Method Head") {
        Ok(serde_json::json!({"signature":"fixture-head","bytes":PAYLOAD.len()}))
    } else { anyhow::bail!("Unexpected PowerShell fixture request") }
}
fn hf128_curl_download(url: &str, destination: &Path, _seconds: u64, max: u64, required_origin: Option<&str>) -> Result<()> {
    if let Some(origin) = required_origin { assert_eq!(hf128_https_origin(url,"fixture")?,origin); }
    let data = if url.ends_with(".json") {
        with_fixture(|f| serde_json::to_vec(&f.manifest).unwrap())
    } else { PAYLOAD.to_vec() };
    assert!(data.len() as u64 <= max);
    std::fs::write(destination, data)?;
    if with_fixture(|f| f.download_failure) { anyhow::bail!("fixture interrupted download") }
    Ok(())
}
include!(concat!(env!("OUT_DIR"), "/production.rs"));

fn stage(manifest: bool, origin: &str, allow_unsigned: bool) -> Result<UpdateEvent> {
    if manifest { windows_check_and_stage_manifest_update(&format!("{origin}/latest.json"),"1.8.8","",allow_unsigned) }
    else { windows_check_and_stage_legacy_exe_update(&format!("{origin}/QUB-Core.exe"),"1.8.8","",allow_unsigned) }
}
fn ready_request(event: UpdateEvent) -> Request {
    match event {
        UpdateEvent::Ready {version,installer_path,installer_sha256,installer_bytes,installer_allow_unsigned,..} => {
            assert_eq!(version,"1.8.9");
            assert_eq!(installer_bytes,PAYLOAD.len() as u64);
            assert_eq!(installer_sha256,hex::encode(Sha256::digest(PAYLOAD)));
            Request {installer:PathBuf::from(installer_path),sha256:installer_sha256,bytes:installer_bytes,version,
                allow_unsigned:installer_allow_unsigned,config:PathBuf::from("unused-fixture-config")}
        }, other => panic!("expected Ready, got {other:?}"),
    }
}
fn assert_no_legacy_payload() {
    let dir = app_write_path("data/updater/dummy").parent().unwrap().to_owned();
    assert_eq!(std::fs::read_dir(dir).unwrap().count(),0,"rejected legacy payload must be removed");
}

#[test]
fn both_staging_paths_and_prelaunch_verifier_accept_only_the_selected_policy() {
    for manifest in [false,true] {
        reset_accepted();
        let request=ready_request(stage(manifest,OFFICIAL,true).unwrap());
        assert!(verify_installer(&request).is_ok());
    }
}
#[test]
fn certificate_and_timestamp_evidence_survive_legacy_staging() {
    for manifest in [false,true] {
        for field in ["certificate_sha256","timestamped","signer","signature_status"] {
            reset_accepted();
            with_fixture(|f| f.metadata[field] = match field {
                "certificate_sha256" => "cd".repeat(32).into(),
                "timestamped" => (!cfg!(feature="fixture-pinned")).into(),
                "signer" => "CN=Unapproved".into(),
                _ => "HashMismatch".into(),
            });
            assert!(stage(manifest,OFFICIAL,true).is_err(),"{field}, manifest={manifest}");
            if !manifest { assert_no_legacy_payload(); }
        }
    }
}
#[test]
fn unsigned_is_rejected_when_not_explicitly_allowed() {
    for manifest in [false,true] {
        reset(false);
        assert!(stage(manifest,OFFICIAL,false).is_err());
    }
}
#[test]
fn unsigned_exception_cannot_escape_official_origin() {
    for manifest in [false,true] {
        reset(false);
        assert!(stage(manifest,CUSTOM,true).is_err());
    }
    reset(false);
    with_fixture(|f| f.manifest["url"] = format!("{CUSTOM}/QUB-Core.exe").into());
    assert!(stage(true,OFFICIAL,true).is_err());
}
#[test]
fn enforced_fixture_policy_rejects_unsigned_even_at_official_origin() {
    reset(false);
    let result=stage(false,OFFICIAL,true);
    assert_eq!(result.is_err(),cfg!(feature="fixture-pinned"));
}
#[test]
fn custom_origin_requires_an_approved_signature() {
    for manifest in [false,true] {
        reset(true);
        with_fixture(|f| f.manifest["url"] = format!("{CUSTOM}/QUB-Core.exe").into());
        assert_eq!(stage(manifest,CUSTOM,false).is_ok(),cfg!(feature="fixture-pinned"));
    }
}
#[test]
fn malformed_metadata_and_wrong_product_never_become_ready() {
    for manifest in [false,true] {
        for field in ["version","product_name","signature_status","certificate_sha256","timestamped"] {
            reset(true);
            with_fixture(|f| f.metadata[field] = serde_json::Value::Null);
            assert!(stage(manifest,OFFICIAL,true).is_err(),"{field}");
        }
    }
}
#[test]
fn hash_size_channel_network_and_version_mismatches_are_rejected() {
    for field in ["sha256","size","channel","network","version"] {
        reset_accepted();
        with_fixture(|f| f.manifest[field] = match field {
            "sha256" => "00".repeat(32).into(), "size" => 1.into(),
            "channel" => "testnet-windows-x64".into(), "network" => "testnet".into(),
            _ => "1.9.9".into(),
        });
        assert!(stage(true,OFFICIAL,true).is_err(),"{field}");
    }
}
#[test]
fn legacy_downgrade_and_equal_versions_are_not_staged() {
    for version in ["1.8.8","1.8.7"] {
        reset_accepted();
        with_fixture(|f| f.metadata["version"] = version.into());
        assert!(matches!(stage(false,OFFICIAL,true).unwrap(),UpdateEvent::UpToDate{..}));
        assert_no_legacy_payload();
    }
}
#[test]
fn legacy_download_error_cleans_partial_file() {
    reset_accepted();
    with_fixture(|f| f.download_failure=true);
    assert!(stage(false,OFFICIAL,true).is_err());
    assert_no_legacy_payload();
}
#[test]
fn prelaunch_verifier_rechecks_signature_not_only_staged_bytes() {
    for field in ["certificate_sha256","timestamped","signature_status","version","product_name"] {
        reset_accepted();
        let request=ready_request(stage(false,OFFICIAL,true).unwrap());
        assert!(verify_installer(&request).is_ok());
        with_fixture(|f| f.metadata[field] = match field {
            "timestamped" => (!cfg!(feature="fixture-pinned")).into(),
            "certificate_sha256" => "ef".repeat(32).into(),
            _ => "changed".into(),
        });
        assert!(verify_installer(&request).is_err(),"{field}");
    }
}
#[test]
fn prelaunch_verifier_rejects_modified_installer_bytes() {
    reset_accepted();
    let request=ready_request(stage(false,OFFICIAL,true).unwrap());
    let mut bytes=PAYLOAD.to_vec(); bytes[0]^=1;
    std::fs::write(&request.installer,bytes).unwrap();
    assert!(verify_installer(&request).is_err());
}
#[test]
fn cached_manifest_installer_is_revalidated_and_bad_bytes_replaced() {
    reset_accepted();
    let request=ready_request(stage(true,OFFICIAL,true).unwrap());
    std::fs::write(&request.installer,b"bad cached bytes").unwrap();
    let request=ready_request(stage(true,OFFICIAL,true).unwrap());
    assert_eq!(std::fs::read(&request.installer).unwrap(),PAYLOAD);
    with_fixture(|f| f.metadata["signature_status"] = "HashMismatch".into());
    assert!(stage(true,OFFICIAL,true).is_err());
}
#[test]
fn malformed_and_unencrypted_update_urls_are_rejected() {
    for manifest in [false,true] {
        for url in ["http://download.qubit-coin.io","https://user@download.qubit-coin.io"] {
            reset_accepted();
            assert!(stage(manifest,url,true).is_err());
        }
    }
}


#[test]
fn renamed_product_identity_is_strict_in_staging_and_before_install() {
    for wrong in ["Qubit Coin Core", "QUB Core Testnet", "QUB Coin", "QUB Core ", "qub core", "Other App"] {
        for manifest in [false, true] {
            reset_accepted();
            with_fixture(|f| f.metadata["product_name"] = wrong.into());
            assert!(stage(manifest, OFFICIAL, true).is_err(), "{wrong}, manifest={manifest}");
        }
        reset_accepted();
        let request = ready_request(stage(true, OFFICIAL, true).unwrap());
        with_fixture(|f| f.metadata["product_name"] = wrong.into());
        assert!(verify_installer(&request).is_err(), "{wrong}");
    }
}
