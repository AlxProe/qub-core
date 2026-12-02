# QUB Core — Windows guide

Open `QUB-Core.exe` to use the desktop app. These instructions describe the Windows mainnet v1.8.9 distribution.

## Existing installations

Install an accepted release over the existing installation. Keep your wallet backup and matching passphrase. Do not uninstall, delete data, move wallet files, or change installation directories merely to change the displayed product name. An existing physical folder may retain its former name for compatibility. The QUB ticker/logo and on-chain addresses do not change.

## Mainnet and mining

The installed build fixes its network channel. Peer discovery uses the configured official seed domains and peer exchange; users do not need to type seed IPs.

Choose Solo or Pool in the mining controls. Pool mining requires a local wallet key to sign share proofs. For encrypted native wallets, the Wallet security panel offers a mining-only unlock; transaction access remains locked. Solo mining can pay an external address. Unlock the appropriate wallet for transactions or wallet changes, and use Lock both wallets when finished.

Start mining when app opens and post-update restart mining are distinct preferences. Review your own choices before enabling either. CPU/GPU usage and sound controls are available in the app.

## Wallet protection

QUB and Ethereum wallets use separate encrypted files. Encrypt each wallet you use through Wallet security, and retain the generated encrypted backup with its matching passphrase stored separately. Older backups still require the password used when they were created. There is no password-reset recovery service. Existing plaintext backups are not erased by encrypting the active wallet. Do not reopen an encrypted wallet using an older Core version.

Full unlock has a ten-minute access limit. Mining-only access lasts until locking or closing Core. Encryption protects files at rest; an already infected computer is outside that protection.

## Assets and links

The installer supplies the official QUB logo, UI icons, animations and sounds. The existing logo filename and domain links remain compatible. The loading title is drawn as QUB Core instead of loading the former name from an image.

Official downloads: https://download.qubit-coin.io/
Explorer: https://explorer.qubit-coin.io/

## Operators

Advanced tools remain under `tools/`. Do not run multiple writer processes against the same chain data. Old regtest, cleanup, deployment and publishing commands in historical documents are not current release instructions.
