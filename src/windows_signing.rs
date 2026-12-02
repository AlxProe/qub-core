//! Public certificate pins only. No signing key or provider credential belongs here.
//! An approved certificate is required before enforcing signed updates.
use anyhow::{bail, Context, Result};
use serde::Deserialize;

pub const BUNDLED_POLICY: &str = include_str!("../release/windows-signing-policy.json");
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    schema: u32,
    enforce_signed_updates: bool,
    allowed_certificates: Vec<Certificate>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Certificate {
    sha256: String,
    subject: String,
}

pub fn validate_windows_update_signature(
    status: &str,
    subject: &str,
    sha256: &str,
    timestamped: bool,
    allow_legacy_unsigned: bool,
) -> Result<()> {
    validate(
        BUNDLED_POLICY,
        status,
        subject,
        sha256,
        timestamped,
        allow_legacy_unsigned,
    )
}
fn validate(
    policy: &str,
    status: &str,
    subject: &str,
    sha256: &str,
    timestamped: bool,
    allow_legacy_unsigned: bool,
) -> Result<()> {
    let policy: Policy = serde_json::from_str(policy).context("Invalid bundled signing policy")?;
    if policy.schema != 1 {
        bail!("Unsupported signing policy");
    }
    for certificate in &policy.allowed_certificates {
        if certificate.sha256.len() != 64
            || !certificate.sha256.bytes().all(|c| c.is_ascii_hexdigit())
            || certificate.subject.trim().is_empty()
        {
            bail!("Invalid bundled certificate pin");
        }
    }
    if status == "Valid"
        && timestamped
        && policy
            .allowed_certificates
            .iter()
            .any(|c| c.subject == subject && c.sha256.eq_ignore_ascii_case(sha256))
    {
        return Ok(());
    }
    // Explicit legacy unsigned-release compatibility, restricted by the updater
    // to the official HTTPS origin. Signing tools still require approved pins.
    if !policy.enforce_signed_updates
        && policy.allowed_certificates.is_empty()
        && allow_legacy_unsigned
        && status == "NotSigned"
        && subject.is_empty()
        && sha256.is_empty()
        && !timestamped
    {
        return Ok(());
    }
    bail!("Installer must have a valid timestamped signature from an approved pinned publisher. No installer was launched.")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signing_policy_rejects_wrong_publisher_tampering_missing_timestamp_and_unsigned_bypass() {
        let hash = "ab".repeat(32);
        let policy=serde_json::json!({"schema":1,"enforce_signed_updates":true,"allowed_certificates":[{"sha256":hash,"subject":"CN=Fixture publisher"}]}).to_string();
        assert!(validate(&policy, "Valid", "CN=Fixture publisher", &hash, true, true).is_ok());
        for (status, subject, digest, timestamp) in [
            ("Valid", "CN=Other", hash.as_str(), true),
            ("Valid", "CN=Fixture publisher", "00", true),
            ("HashMismatch", "CN=Fixture publisher", hash.as_str(), true),
            ("Valid", "CN=Fixture publisher", hash.as_str(), false),
            ("NotSigned", "", "", false),
        ] {
            assert!(validate(&policy, status, subject, digest, timestamp, true).is_err());
        }
        let pending = r#"{"schema":1,"enforce_signed_updates":false,"allowed_certificates":[]}"#;
        assert!(validate(pending, "NotSigned", "", "", false, true).is_ok());
        assert!(validate(pending, "NotSigned", "", "", false, false).is_err());
        assert!(validate(pending, "Valid", "CN=Fixture publisher", &hash, true, true).is_err());
        assert!(validate(
            r#"{"schema":1,"enforce_signed_updates":true,"allowed_certificates":[]}"#,
            "NotSigned",
            "",
            "",
            false,
            true
        )
        .is_err());
    }
}
