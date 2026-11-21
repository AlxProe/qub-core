# QUB Core v1.8.8 / HF135

HF135 improves storage and replay efficiency, mining independence, Public JIN
Sale availability and Windows audio resource management.

- State files are read and written through bounded buffers. Historical share
  validation and same-tip mempool refreshes avoid redundant UTXO copies while
  retaining complete validation, canonical bytes and checksum checks.
- Mining uses the locally validated chain and exact current parent. Official
  seed availability and relay acknowledgements do not grant or veto mining
  permission. Accepted blocks relay asynchronously through bounded work.
  Incomplete synchronization and invalid or stale parents still prevent unsafe
  mining; network partitions can still cause stale blocks.
- Buy JIN excludes the 42 bootstrap-reserved batches (human numbers 44-85),
  consistently with the existing consensus and transaction-builder checks.
  These batches were already unavailable on-chain. This update does not create
  a new reservation or change JIN infusion accounting.
- Windows notification sounds share one persistent owner and reuse three audio
  devices. Repeated events are coalesced and error recovery is bounded.

No new consensus activation is introduced. Existing HF133 epoch-3 ASERT-MTP
rules at block 100000, block versions, PoW, signatures, supply and wallet
formats remain unchanged. Keep your existing wallets, keys, addresses,
configuration and chain data. Let synchronization finish before mining.

Install the official Windows installer over the existing installation. Close
QUB Core before a manual installation. Keep your existing wallet backup.
The portable archive is intended for an existing portable installation; do
not copy it over a running process. Linux operators should retain their
existing configuration and data paths when replacing the node binary.

Windows and Linux use the same frozen HF135 r3 source inputs. SOURCE-MANIFEST.json
and RELEASE-PROVENANCE.json link the published source to the tested input hashes.
The public source commit adds release documentation and excludes private review
reports and operator automation; no compiled source or runtime asset is changed.

Measured checks are documented with their limits in RELEASE-PROVENANCE.json.
This release does not claim zero memory leaks, a universal memory limit or a
guaranteed startup time. Windows binaries use the existing unsigned release
policy; SHA-256 checksums identify bytes and are not an Authenticode signature.
