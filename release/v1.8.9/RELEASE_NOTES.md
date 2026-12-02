# QUB Core v1.8.9

- Local wallet encryption for native QUB/JIN and Ethereum wallets, with separate lock/unlock controls, password changes and encrypted backup handling.
- Native mining-only unlock keeps transaction access locked. Full unlock expires after ten minutes; mining-only access lasts until locking or closing Core.
- Product title and Windows identity updated to QUB Core, with v1.8.9 displayed beside the title. No hard-fork readiness suffix.
- The existing QUB logo, ticker, addresses, chain rules and official domains remain compatible. This release adds no hard fork or consensus activation.
- Existing installations keep their current directory and installation identity during upgrades. Fresh installations default to `%LOCALAPPDATA%\Programs\QUB Core`.
- Installer preserves existing configuration and wallet data. Legacy shortcuts are retired only when verified replacements point at the same installation.

## Wallet compatibility

QUB Core v1.8.9 can read existing supported plaintext wallets and protect them with encryption. After encryption, opening the wallet requires a supporting Core version and its password; this is not backward readability by v1.8.8. There is no password-reset service. Keep the matching password and encrypted backup securely, separately from each other. Older plaintext backups remain sensitive even after the active wallet is encrypted.

## Windows signing

This version is unsigned. SignPath is deferred and is not required by the app or build process. File hashes provide integrity checks, not a publisher signature. Existing official download domains remain unchanged.

## Third-party components

Dependency and font notices accompany this release in [QUB-Core-v1.8.9-Third-Party-Notices.zip](https://download.qubit-coin.io/releases/v1.8.9/QUB-Core-v1.8.9-Third-Party-Notices.zip). The original Windows executable files are unchanged.
