# Isolated wallet-security panel review

Run `02-Wallet-GUI-Review.cmd` from the package root on the Windows QUB testing mini PC. See the root `READ-ME-FIRST.md` for the manual sequence.

This standalone crate compiles the production `src/bin/core_wallet_security/mod.rs` verbatim, alongside the production qubd wallet/vault library. `build.rs` extracts the production Ethereum model/helper definitions. The host app supplies only the panel's required fields and fixed synthetic-wallet paths. It does not construct the full Core GUI app, start its background services, resolve existing wallet locations, connect to mainnet, or mine. Its pool-mining-only button tests the wallet's access restriction without starting a miner.

The executable requires an explicit absolute marked session directory and phase 1 or 2. It refuses to run on computer `XPROE`. Phase 1 refuses to overwrite an existing native fixture directory or wallet file. Phase 2 verifies the same deterministic fixture identities and requires both wallets to start locked. Symlink/reparse ancestors are refused. There is no default live-wallet launch mode.

Fixture private keys and passphrases are deliberately public constants, strictly for offline testing. NEVER fund these addresses, import real keys, or reuse real passwords. No fixture files belong in a user report. The PowerShell launcher exports only its own build log/result and the two allowlisted GUI receipts, never the session directory.

Manual phase 1 covers both wallet panels: encryption, locking, failed unlock, authenticated key preservation, password change, encrypted backup, plus QUB mining-only access. A fresh process in phase 2 covers locked startup, unlock, and recovery from encrypted copies with rejection of the old password. The user must confirm the panel's readability/responsiveness. Early close does not pass. Successful status is `PASS_GUI_PANEL_ONLY`; full Core integration and public signing remain unaccepted.

The independent lockfile uses exactly the registry package versions/checksums already present in the root lockfile. No new dependency versions were introduced. The root Cargo files and production `src/` remain byte-identical to native-tested private r3.

Developer validation (synthetic local fixtures only):

```
cargo test --locked --offline --manifest-path tools/wallet-gui-review/Cargo.toml -- --test-threads=1
cargo build --locked --offline --manifest-path tools/wallet-gui-review/Cargo.toml
```

The environment must have fetched the locked dependencies first. The Windows launcher supplies the MSVC target and initializes the existing tools automatically. The application is an acceptance harness, not a Core installer or deployable release.
