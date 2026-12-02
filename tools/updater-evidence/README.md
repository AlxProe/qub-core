# Offline Windows updater regression evidence

This crate extracts the production bodies from `src/bin/qub_core.rs`, the prelaunch verifier and `Request` from `src/bin/qub_core/updater.rs`, and the policy implementation from `src/windows_signing.rs` at build time. It does not maintain a second handwritten copy of the updater algorithm. The production files are only read.

Two configurations are tested:

```text
cargo test --locked --offline --manifest-path tools/updater-evidence/Cargo.toml -- --test-threads=1
cargo test --locked --offline --manifest-path tools/updater-evidence/Cargo.toml --features fixture-pinned -- --test-threads=1
```

Run the normal `01-Checks-Only.cmd` on Windows: it downloads locked dependencies first, chooses the x64 MSVC target and runs both configurations automatically. No Python or extra build tools are needed. All dependency versions/checksums are already present in the unchanged Core Cargo.lock.

The default test build copies the actual bundled policy. `fixture-pinned` instead writes a synthetic enforced policy inside Cargo's OUT_DIR: a fictitious `CN=Offline Fixture` certificate with a public dummy SHA-256. It never writes to the production release policy and provides no certificate or signing key.

Network downloads and PowerShell metadata queries are fixture boundaries. Tests use small temporary files, run real hashes and the actual staging/verification/policy code, and never execute an installer or contact a mainnet/update endpoint. They test propagation and rejection of the returned metadata, not Authenticode cryptography or Windows trust-store validation. Production PowerShell command execution and real certificates remain native acceptance work.

On Linux, only the Windows `OpenOptions::share_mode(1)` call is shimmed; file locking semantics are not validated there. On a Windows target this crate uses the real Windows extension trait. Cross-target `cargo check --all-targets` verifies compilation but does not execute Windows code. The complete Core Windows build is a separate step in the launcher.
