# QUB Core

QUB Core is the desktop app and command-line implementation of the QUB proof-of-work network, with native QUB Coin (QUB) and JIN Coin support. The QUB ticker, logo, chain identity and existing addresses are unchanged.

## v1.8.9

This Windows release adds optional local wallet encryption and updates the app name to **QUB Core**. The QUB ticker, logo, addresses, chain identity and HF135 consensus rules remain unchanged. There is no new hard fork or activation height.

- Separate protection and lock/unlock controls for the native QUB/JIN wallet and Ethereum wallet.
- Native mining-only unlock keeps transaction access locked. Full unlock expires after ten minutes; mining-only access lasts until locking or closing Core.
- Password changes and encrypted backup handling.
- Existing installations reuse their installation directory and identity. New installations default to `%LOCALAPPDATA%\Programs\QUB Core`.

Official downloads: <https://download.qubit-coin.io/>

Release notes: [RELEASE_NOTES-v1.8.9.md](RELEASE_NOTES-v1.8.9.md)

Mining guide: [README-MINER-WINDOWS.md](README-MINER-WINDOWS.md)

## Upgrade and wallet backups

Back up your wallet, stop mining and close Core before running the installer. An upgrade does not require uninstalling Core or deleting your data. The installer preserves existing configuration and wallet data.

Encryption is optional and must be enabled in the wallet controls. Existing supported plaintext wallets remain readable by v1.8.9. Once encrypted, a wallet requires a supporting Core version and its password; v1.8.8 cannot read that encrypted wallet. There is no password-reset service. Keep the matching password and encrypted backup securely, separately from each other. Old plaintext backups remain sensitive.

## Source and build provenance

The compiled Rust source, Cargo files, build script, Windows installer script and configuration in this release match the accepted Windows build. Public documentation and release provenance are maintained separately. See [release/v1.8.9](release/v1.8.9) for the frozen input inventory and publication metadata.

The `hf189-review` feature is a development-only synthetic-wallet test harness. It is not enabled in the release build. Private operator launchers and machine-specific acceptance reports are excluded from the public source.

Windows release binaries are supplied for v1.8.9. The separately linked Linux seed binary remains the tested v1.8.8/HF135 version; no seed deployment is part of this Windows release.

## Signing and third-party components

This release is unsigned. SHA-256 checksums identify exact files; they are not a publisher signature. Trusted Windows signing is deferred. SignPath is not a dependency of Core or its updater.

The project is licensed under Apache-2.0; see [LICENSE](LICENSE) and [NOTICE](NOTICE). Dependencies and fonts retain their own licenses. The distribution includes dependency notices and a supplemental third-party license archive accompanies the release.

The official download and explorer domains remain on `qubit-coin.io`. Domain migration and the planned Enjin bridge are outside this release.

Historical runbooks are retained for provenance. They describe their named releases and should not be used to redeploy current production services.
