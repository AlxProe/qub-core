use std::{env, fs, path::PathBuf};

fn item(source: &str, declaration: &str) -> String {
    let start = source.find(&format!("\n{declaration}")).expect(declaration) + 1;
    let body = &source[start..];
    let end = body.find("\n}\n").expect("top-level item closing brace") + 3;
    body[..end].to_owned()
}

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let gui = root.join("src/bin/qub_core.rs");
    let helper = root.join("src/bin/qub_core/updater.rs");
    let policy = root.join("src/windows_signing.rs");
    let pins = root.join("release/windows-signing-policy.json");
    for path in [&gui, &helper, &policy, &pins] {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let source = fs::read_to_string(gui).unwrap().replace("\r\n", "\n");
    let helper_source = fs::read_to_string(helper).unwrap().replace("\r\n", "\n");
    // Extract the production bodies verbatim. Their outer Windows cfg gates
    // are intentionally not copied: Linux must compile these same Rust paths.
    let mut generated = String::new();
    for name in [
        "build_channel", "compare_versions", "hf128_https_origin",
        "hf128_official_update_origin", "hf128_sha256_file",
        "hf128_safe_update_component", "hf128_validate_update_file_size",
        "hf128_staged_file_matches", "hf128_commit_verified_staged_file",
        "hf128_installer_metadata", "hf128_validate_installer_signature",
        "windows_check_and_stage_manifest_update", "windows_check_and_stage_legacy_exe_update",
    ] {
        generated.push_str(&item(&source, &format!("fn {name}(")));
        generated.push('\n');
    }
    generated.push_str("#[derive(Debug)]\n");
    generated.push_str(&item(&source, "enum UpdateEvent {"));
    generated.push_str("\n#[derive(Clone, serde::Serialize, serde::Deserialize)]\n");
    generated.push_str(&item(&helper_source, "pub struct Request {"));
    generated.push_str(&item(&helper_source, "fn verify_installer("));
    fs::write(out.join("production.rs"), generated).unwrap();
    fs::create_dir_all(out.join("src")).unwrap();
    fs::create_dir_all(out.join("release")).unwrap();
    // Only change inner documentation comments to ordinary comments so the
    // unchanged module body is legal inside include!().
    let policy_source = fs::read_to_string(policy).unwrap().lines()
        .map(|line| if let Some(text) = line.strip_prefix("//!") {
            format!("//{text}")
        } else { line.to_owned() }).collect::<Vec<_>>().join("\n");
    fs::write(out.join("src/windows_signing.rs"), policy_source).unwrap();
    let policy_bytes = if env::var_os("CARGO_FEATURE_FIXTURE_PINNED").is_some() {
        // Test-only certificate identity, not a real certificate or release pin.
        // The production policy file is never edited by this evidence crate.
        format!(r#"{{"schema":1,"enforce_signed_updates":true,"allowed_certificates":[{{"sha256":"{}","subject":"CN=Offline Fixture"}}]}}"#, "ab".repeat(32)).into_bytes()
    } else { fs::read(pins).unwrap() };
    fs::write(out.join("release/windows-signing-policy.json"), policy_bytes).unwrap();
}
