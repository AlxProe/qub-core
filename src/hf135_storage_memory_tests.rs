//! Offline MAINNET fixtures and isolated storage fault tests; no peers, mining,
//! wallet files, testnet or regtest. State serialization is compared with the
//! original v1.8.7 owned representation, not a second copy of the new writer.
use super::*;
use serde::ser::SerializeSeq;

struct Fixture {
    settings: Settings,
    paths: NodePaths,
    history: ChainState,
}

impl Fixture {
    fn new() -> Self {
        let (mut settings, history) = crate::hf134_tests::fixture();
        settings.node.data_dir = std::env::temp_dir()
            .join(format!(
                "qub-hf135-storage-{}-{}",
                std::process::id(),
                now_nanos_u64(),
            ))
            .display()
            .to_string();
        let paths = NodePaths::from_settings(&settings);
        paths.ensure_dirs().unwrap();
        Self {
            settings,
            paths,
            history,
        }
    }
    fn state(&self) -> (FastStoragePointer, FastStorageState) {
        let state = legacy_owned_state(&self.history, 123, 1, 999);
        let pointer = write_state_and_pointer(
            &self.paths,
            None,
            "blocks-fixture.jsonl".into(),
            state.clone(),
        )
        .unwrap();
        (pointer, state)
    }
    fn replace_state_json(&self, pointer: &mut FastStoragePointer, value: &serde_json::Value) {
        let bytes = serde_json::to_vec(value).unwrap();
        fs::write(
            safe_child(&self.paths, &pointer.state_file).unwrap(),
            &bytes,
        )
        .unwrap();
        pointer.state_sha256 = sha256_hex(&bytes);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.paths.data_dir);
    }
}

// Frozen v1.8.7 state representation and sort rule. This intentionally owns
// UTXOs/scripts and mempool, so exact-byte comparison detects wire changes.
fn legacy_owned_state(
    chain: &ChainState,
    generation: u64,
    revision: u64,
    journal_bytes: u64,
) -> FastStorageState {
    let tip = chain.blocks.last().unwrap();
    let mut utxos = chain
        .utxos
        .iter()
        .map(|(outpoint, coin)| PersistedUtxo {
            outpoint: outpoint.clone(),
            coin: coin.clone(),
        })
        .collect::<Vec<_>>();
    utxos.sort_by(|a, b| a.outpoint.key().cmp(&b.outpoint.key()));
    FastStorageState {
        schema_version: HF123_FAST_STORAGE_SCHEMA_VERSION,
        magic: HF123_FAST_STORAGE_MAGIC.into(),
        network: chain.network.clone(),
        generation,
        state_revision: revision,
        committed_height: chain.height(),
        tip_hash: tip.block_hash(),
        tip_header: tip.header.clone(),
        tip_tx_count: tip.transactions.len(),
        journal_bytes,
        mempool_digest: mempool_digest(&chain.mempool),
        total_work_hex: chain.total_work_hex().unwrap(),
        utxos,
        mempool: chain.mempool.as_ref().clone(),
        recent_blocks: recent_blocks(chain),
    }
}

#[test]
fn hf135_storage_stream_matches_legacy_owned_bytes_and_hash() {
    let fixture = Fixture::new();
    let mut chain = fixture.history.clone();
    // Isolated serialization inputs, not fabricated consensus-valid blocks.
    // Exercise decimal-text vout ordering and nonempty mempool encoding.
    for vout in [0, 1, 2, 9, 10, 99, 100, u32::MAX] {
        Arc::make_mut(&mut chain.utxos).insert(
            OutPoint {
                txid: Hash256([55; 32]),
                vout,
            },
            CoinRecord {
                tx_out: TxOut {
                    value: Amount(123),
                    script_pubkey: ScriptBuf(vec![4; 81]),
                },
                height: 1,
                is_coinbase: false,
            },
        );
    }
    chain.mempool = Arc::new(vec![chain.blocks[1].transactions[0].clone()]);
    for empty in [false, true] {
        if empty {
            chain.utxos = Arc::new(HashMap::new());
            chain.mempool = Arc::new(Vec::new());
        }
        let owned = legacy_owned_state(&chain, 123, 7, 999);
        let expected = serde_json::to_vec(&owned).unwrap();
        let borrowed = state_from_chain(&chain, 123, 7, 999).unwrap();
        let destination = fixture.paths.data_dir.join("state-exact.json");
        let (bytes, digest) = atomic_replace_json_hashed(&destination, &borrowed, true).unwrap();
        assert_eq!(fs::read(destination).unwrap(), expected);
        assert_eq!(bytes, expected.len() as u64);
        assert_eq!(digest, sha256_hex(&expected));
    }
}

#[test]
fn hf135_storage_writer_borrows_utxo_scripts_and_mempool() {
    let fixture = Fixture::new();
    let mut chain = fixture.history.clone();
    for index in 0..4096u32 {
        Arc::make_mut(&mut chain.utxos).insert(
            OutPoint {
                txid: Hash256([43; 32]),
                vout: index,
            },
            CoinRecord {
                tx_out: TxOut {
                    value: Amount(1),
                    script_pubkey: ScriptBuf(vec![7; 1024]),
                },
                height: 1,
                is_coinbase: false,
            },
        );
    }
    let state = state_from_chain(&chain, 3, 2, 1).unwrap();
    for row in &state.utxos {
        let (outpoint, coin) = chain.utxos.get_key_value(row.outpoint).unwrap();
        assert!(std::ptr::eq(row.outpoint, outpoint));
        assert!(std::ptr::eq(row.coin, coin));
        assert_eq!(
            row.coin.tx_out.script_pubkey.0.as_ptr(),
            coin.tx_out.script_pubkey.0.as_ptr()
        );
    }
    assert_eq!(state.mempool.as_ptr(), chain.mempool.as_ptr());
    assert_eq!(
        std::mem::size_of::<BorrowedPersistedUtxo<'_>>(),
        2 * std::mem::size_of::<usize>()
    );
    assert_eq!(state.utxos.len(), chain.utxos.len());
}

#[test]
fn hf135_storage_metadata_reads_validate_without_retaining_utxos() {
    let fixture = Fixture::new();
    let (pointer, original) = fixture.state();
    let (metadata, size) =
        read_state_payload::<ValidatedUtxoCount>(&fixture.paths, &fixture.settings, &pointer)
            .unwrap();
    let (full, full_size) = read_state(&fixture.paths, &fixture.settings, &pointer).unwrap();
    assert_eq!(size, full_size);
    assert_eq!(metadata.utxos.0, original.utxos.len());
    assert_eq!(
        std::mem::size_of_val(&metadata.utxos),
        std::mem::size_of::<usize>()
    );
    assert_eq!(metadata.mempool, full.mempool);
    let full_status = fast_status_from_pointer(&fixture.paths, &pointer, &full, size);
    let metadata_status = fast_status_from_pointer(&fixture.paths, &pointer, &metadata, size);
    // Status generation timestamps may cross a second boundary independently.
    let mut a = serde_json::to_value(full_status).unwrap();
    let mut b = serde_json::to_value(metadata_status).unwrap();
    a.as_object_mut().unwrap().remove("generated_at_unix");
    b.as_object_mut().unwrap().remove("generated_at_unix");
    assert_eq!(a, b);
}

#[test]
fn hf135_storage_metadata_keeps_utxo_schema_and_mempool_digest_checks() {
    let fixture = Fixture::new();
    let (mut pointer, state) = fixture.state();
    let mut malformed = serde_json::to_value(&state).unwrap();
    malformed["utxos"][0]
        .as_object_mut()
        .unwrap()
        .remove("coin");
    fixture.replace_state_json(&mut pointer, &malformed);
    assert!(read_state(&fixture.paths, &fixture.settings, &pointer).is_err());
    assert!(
        read_state_payload::<ValidatedUtxoCount>(&fixture.paths, &fixture.settings, &pointer)
            .is_err()
    );
    let mut malformed = serde_json::to_value(&state).unwrap();
    malformed["mempool"] =
        serde_json::to_value(vec![fixture.history.blocks[1].transactions[0].clone()]).unwrap();
    fixture.replace_state_json(&mut pointer, &malformed);
    let error =
        read_state_payload::<ValidatedUtxoCount>(&fixture.paths, &fixture.settings, &pointer)
            .unwrap_err();
    assert!(error.to_string().contains("mempool digest mismatch"));
}

#[test]
fn hf135_storage_metadata_rejects_pointer_tip_transaction_count_mismatch() {
    let fixture = Fixture::new();
    let (mut pointer, _) = fixture.state();
    pointer.tip_tx_count += 1;
    for full in [true, false] {
        let error = if full {
            read_state(&fixture.paths, &fixture.settings, &pointer)
                .map(|_| ())
                .unwrap_err()
        } else {
            read_state_payload::<ValidatedUtxoCount>(&fixture.paths, &fixture.settings, &pointer)
                .map(|_| ())
                .unwrap_err()
        };
        assert!(error.to_string().contains("state/pointer mismatch"));
    }
}

#[test]
fn hf135_storage_hash_covers_trailing_bytes_and_json_must_end() {
    let fixture = Fixture::new();
    let (mut pointer, state) = fixture.state();
    let state_path = safe_child(&fixture.paths, &pointer.state_file).unwrap();
    let mut bytes = serde_json::to_vec(&state).unwrap();
    bytes.extend_from_slice(b" \n\t\r\n");
    fs::write(&state_path, &bytes).unwrap();
    pointer.state_sha256 = sha256_hex(&bytes);
    assert_eq!(
        read_state_payload::<ValidatedUtxoCount>(&fixture.paths, &fixture.settings, &pointer)
            .unwrap()
            .1,
        bytes.len() as u64
    );
    bytes.extend_from_slice(b"{}");
    fs::write(&state_path, &bytes).unwrap();
    assert!(read_state(&fixture.paths, &fixture.settings, &pointer)
        .unwrap_err()
        .to_string()
        .contains("checksum mismatch"));
    pointer.state_sha256 = sha256_hex(&bytes);
    assert!(read_state(&fixture.paths, &fixture.settings, &pointer).is_err());
    assert!(
        read_state_payload::<ValidatedUtxoCount>(&fixture.paths, &fixture.settings, &pointer)
            .is_err()
    );
}

#[test]
fn hf135_storage_stream_failure_keeps_previous_file_and_cleans_temp() {
    struct FailsAfterWriting;
    impl Serialize for FailsAfterWriting {
        fn serialize<S: serde::Serializer>(
            &self,
            serializer: S,
        ) -> std::result::Result<S::Ok, S::Error> {
            let mut sequence = serializer.serialize_seq(None)?;
            for _ in 0..(HF135_STATE_IO_BUFFER_BYTES + 1) {
                sequence.serialize_element(&123u32)?;
            }
            Err(serde::ser::Error::custom(
                "injected serialization failure after buffer flush",
            ))
        }
    }
    let fixture = Fixture::new();
    let target = fixture.paths.data_dir.join("CURRENT-fixture.json");
    fs::write(&target, b"previous committed bytes").unwrap();
    assert!(atomic_replace_json_hashed(&target, &FailsAfterWriting, true).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"previous committed bytes");
    assert!(
        !fs::read_dir(&fixture.paths.data_dir).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".tmp")
        })
    );
}

#[test]
fn hf135_storage_partial_io_hashes_only_completed_bytes() {
    struct PartialWriter {
        bytes: Vec<u8>,
        remaining: usize,
    }
    impl Write for PartialWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.remaining == 0 {
                return Err(std::io::Error::other("injected write failure"));
            }
            let n = bytes.len().min(self.remaining).min(3);
            self.bytes.extend_from_slice(&bytes[..n]);
            self.remaining -= n;
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut writer = HashedIo::new(PartialWriter {
        bytes: Vec::new(),
        remaining: 8,
    });
    assert!(writer.write_all(b"0123456789abcdef").is_err());
    assert_eq!(writer.bytes, 8);
    assert_eq!(writer.inner.bytes, b"01234567");
    assert_eq!(
        hex::encode(writer.digest.finalize()),
        sha256_hex(b"01234567")
    );
    let mut reader = HashedIo::new(std::io::Cursor::new(b"same opened file bytes"));
    let mut result = Vec::new();
    let mut chunk = [0u8; 3];
    loop {
        let n = reader.read(&mut chunk).unwrap();
        if n == 0 {
            break;
        }
        result.extend_from_slice(&chunk[..n]);
    }
    assert_eq!(reader.bytes, result.len() as u64);
    assert_eq!(hex::encode(reader.digest.finalize()), sha256_hex(&result));
}

#[test]
fn hf135_storage_mainnet_commits_reopen_and_preserve_retained_readers() {
    let fixture = Fixture::new();
    let mut candidate = ChainState::new_with_genesis(&fixture.settings).unwrap();
    initialize_new_chain(&fixture.settings, &fixture.paths, &candidate).unwrap();
    let retained = candidate.clone();
    let retained_bytes = serde_json::to_vec(&retained).unwrap();
    for block in fixture.history.blocks.iter().skip(1) {
        candidate
            .connect_block(block.clone(), &fixture.settings)
            .unwrap();
        commit_chain(&fixture.settings, &fixture.paths, &candidate).unwrap();
        let (pointer, metadata, bytes, recovered) =
            read_pointer_metadata_with_recovery(&fixture.paths, &fixture.settings).unwrap();
        assert!(!recovered);
        assert_eq!(metadata.utxos.0, candidate.utxos.len());
        let expected = serde_json::to_vec(&legacy_owned_state(
            &candidate,
            pointer.generation,
            pointer.state_revision,
            pointer.journal_bytes,
        ))
        .unwrap();
        assert_eq!(bytes, expected.len() as u64);
        assert_eq!(pointer.state_sha256, sha256_hex(&expected));
        assert_eq!(
            fs::read(safe_child(&fixture.paths, &pointer.state_file).unwrap()).unwrap(),
            expected
        );
        let (reopened, _) = load_fast_chain(&fixture.settings, &fixture.paths, true).unwrap();
        assert_eq!(reopened.blocks, candidate.blocks);
        assert_eq!(reopened.utxos, candidate.utxos);
        assert_eq!(serde_json::to_vec(&retained).unwrap(), retained_bytes);
    }
}
