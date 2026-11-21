//! Offline MAINNET regression tests for the pool-share UTXO no-op paths.
//! Primitive stage tests do not claim their synthetic UTXO sets are a chain.
//! Full historical replay remains a separate opt-in gate; no listener/miner.
use super::*;
use crate::hf134_memory_reference as reference;

fn public_pool_block() -> Block {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../tests/fixtures/hf135-mainnet-block-100000.json"
    )).unwrap();
    let block: Block = serde_json::from_value(fixture["block"].clone()).unwrap();
    assert_eq!(block.block_hash().to_string(), fixture["expected_hash"].as_str().unwrap());
    assert_eq!(block.compute_merkle_root(), block.header.merkle_root);
    assert!(verify_header_pow(&block.header).unwrap());
    assert_eq!(block.transactions.len(), 3);
    assert!(block.transactions.iter().skip(1).all(is_pool_share_transaction));
    block
}

fn legacy_utxo_commit(
    block: &Block, base: &HashMap<OutPoint, CoinRecord>, height: u32,
) -> Result<HashMap<OutPoint, CoinRecord>> {
    let mut next = base.clone();
    connect_block_utxos(block, &mut next, height)?;
    Ok(next)
}

#[test]
fn hf135_startup_empty_replay_mempool_stays_shared_and_unchanged() {
    let (settings, mut history) = crate::hf134_tests::fixture();
    let reader = history.mempool.clone();
    assert!(reader.is_empty());
    assert_eq!(history.revalidate_mempool(&settings), 0);
    assert!(Arc::ptr_eq(&reader, &history.mempool));
    assert!(history.mempool.is_empty());
}

#[test]
fn hf135_startup_mainnet_share_body_matches_frozen_reference() {
    let (settings, history) = crate::hf134_tests::fixture();
    let block = public_pool_block();
    let before = history.utxos.as_ref().clone();
    let expected = reference::validate_transactions(&block, &before, 100_000, &settings).unwrap();
    let actual = validate_block_transactions(&block, &before, 100_000, &settings).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(actual.len(), 3);
    assert_eq!(history.utxos.as_ref(), &before);
}

#[test]
fn hf135_startup_private_share_commit_reuses_utxo_allocation() {
    let (_, history) = crate::hf134_tests::fixture();
    let block = public_pool_block();
    let mut actual = Arc::new(history.utxos.as_ref().clone());
    let expected = legacy_utxo_commit(&block, &actual, 100_000).unwrap();
    let allocation = Arc::as_ptr(&actual);
    connect_validated_block_utxos(&block, &mut actual, 100_000).unwrap();
    assert_eq!(actual.as_ref(), &expected);
    assert_eq!(Arc::as_ptr(&actual), allocation, "no full-map copy for a private share-only append");
}

#[test]
fn hf135_startup_retained_share_reader_copies_once_and_stays_immutable() {
    let (_, history) = crate::hf134_tests::fixture();
    let block = public_pool_block();
    let reader = Arc::new(history.utxos.as_ref().clone());
    let before = reader.as_ref().clone();
    let mut candidate = reader.clone();
    connect_validated_block_utxos(&block, &mut candidate, 100_000).unwrap();
    assert!(!Arc::ptr_eq(&reader, &candidate));
    assert_eq!(reader.as_ref(), &before);
    let allocation = Arc::as_ptr(&candidate);
    // Distinct coinbase for a second primitive UTXO update; no claim of PoW.
    let mut second = block;
    second.transactions[0].inputs[0].signature_script.0.extend_from_slice(b"unit-test-second-update");
    let expected = legacy_utxo_commit(&second, &candidate, 100_001).unwrap();
    connect_validated_block_utxos(&second, &mut candidate, 100_001).unwrap();
    assert_eq!(Arc::as_ptr(&candidate), allocation);
    assert_eq!(candidate.as_ref(), &expected);
    assert_eq!(reader.as_ref(), &before);
}

#[test]
fn hf135_startup_share_commit_late_coinbase_collision_is_atomic() {
    let block = public_pool_block();
    let mut candidate_block = block.clone();
    candidate_block.transactions[0].outputs.push(block.transactions[0].outputs[0].clone());
    let coinbase = &candidate_block.transactions[0];
    let index = coinbase.outputs.len() - 1;
    let collision = OutPoint { txid: coinbase.txid(), vout: index as u32 };
    let base = HashMap::from([(collision, CoinRecord {
        tx_out: coinbase.outputs[index].clone(), height: 1, is_coinbase: false,
    })]);
    let expected_error = legacy_utxo_commit(&candidate_block, &base, 100_000).unwrap_err().to_string();
    for retained in [false, true] {
        let mut actual = Arc::new(base.clone());
        let reader = retained.then(|| actual.clone());
        let allocation = Arc::as_ptr(&actual);
        assert_eq!(connect_validated_block_utxos(&candidate_block, &mut actual, 100_000).unwrap_err().to_string(), expected_error);
        assert_eq!(actual.as_ref(), &base);
        assert_eq!(Arc::as_ptr(&actual), allocation);
        if let Some(reader) = reader { assert!(Arc::ptr_eq(&reader, &actual)); }
    }
}

#[test]
fn hf135_startup_malformed_share_shape_never_uses_noop_commit() {
    let (settings, history) = crate::hf134_tests::fixture();
    let block = public_pool_block();
    let mut variants = Vec::new();
    let mut b = block.clone(); b.transactions[1].outputs.push(block.transactions[0].outputs[0].clone()); variants.push(b);
    let mut b = block.clone(); b.transactions[1].inputs.push(block.transactions[1].inputs[0].clone()); variants.push(b);
    let mut b = block; b.transactions[1].inputs[0].previous_output = OutPoint { txid: Hash256([0x45; 32]), vout: 0 }; variants.push(b);
    for block in variants {
        assert!(!is_pool_share_transaction(&block.transactions[1]));
        let base = history.utxos.as_ref().clone();
        let expected_error = reference::validate_transactions(&block, &base, 100_000, &settings).unwrap_err().to_string();
        assert_eq!(validate_block_transactions(&block, &base, 100_000, &settings).unwrap_err().to_string(), expected_error);
        let expected_commit_error = legacy_utxo_commit(&block, &base, 100_000).unwrap_err().to_string();
        let mut actual = Arc::new(base.clone());
        let allocation = Arc::as_ptr(&actual);
        assert_eq!(connect_validated_block_utxos(&block, &mut actual, 100_000).unwrap_err().to_string(), expected_commit_error);
        assert_eq!(actual.as_ref(), &base);
        assert_eq!(Arc::as_ptr(&actual), allocation);
    }
}

#[test]
fn hf135_startup_duplicate_shares_and_bad_pool_payload_still_reject() {
    let (settings, history) = crate::hf134_tests::fixture();
    let mut duplicate = public_pool_block();
    duplicate.transactions[2] = duplicate.transactions[1].clone();
    let expected_error = reference::validate_transactions(&duplicate, &history.utxos, 100_000, &settings).unwrap_err().to_string();
    assert_eq!(validate_block_transactions(&duplicate, &history.utxos, 100_000, &settings).unwrap_err().to_string(), expected_error);
    assert_eq!(expected_error, "duplicate txid");
    let mut malformed = public_pool_block();
    malformed.transactions[1].inputs[0].signature_script = ScriptBuf::empty();
    assert!(is_pool_share_transaction(&malformed.transactions[1]));
    let error = validate_pools_block(&malformed, &history.blocks, &history.utxos, 100_000, &settings).unwrap_err().to_string();
    assert_eq!(error, "invalid pool share transaction");
}

fn sign_spend(secret: &SecretKey, previous: OutPoint, coin: &CoinRecord, atoms: u64) -> Transaction {
    let mut tx = Transaction {
        version: 1,
        inputs: vec![TxIn { previous_output: previous, signature_script: ScriptBuf::empty(), sequence: u32::MAX }],
        outputs: vec![TxOut { value: Amount::from_atoms(atoms).unwrap(), script_pubkey: coin.tx_out.script_pubkey.clone() }],
        locktime: 0,
    };
    let signature = sign_hash(secret, tx.sighash_all(0, &coin.tx_out.script_pubkey).unwrap()).unwrap();
    tx.inputs[0].signature_script = encode_sig_script(&public_key_from_secret(secret).serialize(), &signature).unwrap();
    tx
}

#[test]
fn hf135_startup_mixed_shares_and_signed_intrablock_spends_match_reference() {
    let (settings, _) = crate::hf134_tests::fixture();
    // Public deterministic fixture key only; never a wallet/funded key.
    let secret = SecretKey::from_slice(&[1; 32]).unwrap();
    let address = address_from_public_key(&settings.network.address_prefix, &public_key_from_secret(&secret));
    let point = OutPoint { txid: Hash256([0x73; 32]), vout: 0 };
    let coin = CoinRecord { tx_out: TxOut { value: Amount::from_atoms(1_000).unwrap(), script_pubkey: address.script_pubkey() }, height: 0, is_coinbase: false };
    let base = HashMap::from([(point.clone(), coin.clone())]);
    let first = sign_spend(&secret, point, &coin, 900);
    let second = sign_spend(&secret, OutPoint { txid: first.txid(), vout: 0 }, &CoinRecord { tx_out: first.outputs[0].clone(), height: 100_000, is_coinbase: false }, 800);
    let mut block = public_pool_block();
    block.transactions[0].outputs = vec![TxOut { value: Amount::from_atoms(block_subsidy(100_000, &settings) + 200).unwrap(), script_pubkey: address.script_pubkey() }];
    block.transactions.insert(2, first);
    block.transactions.push(second);
    let expected = reference::validate_transactions(&block, &base, 100_000, &settings).unwrap();
    assert_eq!(validate_block_transactions(&block, &base, 100_000, &settings).unwrap(), expected);
    let reader = Arc::new(base.clone());
    let mut actual = reader.clone();
    let expected_utxos = legacy_utxo_commit(&block, &base, 100_000).unwrap();
    connect_validated_block_utxos(&block, &mut actual, 100_000).unwrap();
    assert_eq!(actual.as_ref(), &expected_utxos);
    assert_eq!(reader.as_ref(), &base);
    block.transactions.swap(2, 4);
    let expected_error = reference::validate_transactions(&block, &base, 100_000, &settings).unwrap_err().to_string();
    assert_eq!(validate_block_transactions(&block, &base, 100_000, &settings).unwrap_err().to_string(), expected_error);
}

#[test]
#[ignore = "requires an explicitly supplied isolated public mainnet export"]
fn hf135_startup_real_mainnet_share_signature_and_parent_checks_when_requested() {
    let path = std::env::var("QUB_HF135_MAINNET_CHAIN_JSON").expect("QUB_HF135_MAINNET_CHAIN_JSON required");
    let (settings, _) = crate::hf134_tests::fixture();
    let input = std::io::BufReader::with_capacity(
        1024 * 1024,
        std::fs::File::open(path).unwrap(),
    );
    let persisted: PersistedChainState = serde_json::from_reader(input).unwrap();
    assert_eq!(persisted.network, "mainnet");
    assert!(persisted.blocks.len() > 100_000);
    let block = &persisted.blocks[100_000];
    assert_eq!(block, &public_pool_block());
    let prior = &persisted.blocks[..100_000];
    // This gate exercises the pool validation stage against public historical
    // context, not full replay. Shares need no UTXOs; that is the optimized case.
    let utxos = HashMap::new();
    validate_pools_block(block, prior, &utxos, 100_000, &settings).unwrap();
    let mut bad_signature = block.clone();
    let payload = &mut bad_signature.transactions[1].inputs[0].signature_script.0;
    let last = payload.last_mut().unwrap();
    *last = if *last == b'0' { b'1' } else { b'0' };
    let error = validate_pools_block(&bad_signature, prior, &utxos, 100_000, &settings).unwrap_err().to_string();
    assert!(error.contains("signature"), "{error}");
    let mut bad_parent = block.clone();
    let text = std::str::from_utf8(&bad_parent.transactions[1].inputs[0].signature_script.0).unwrap();
    let mut parts: Vec<String> = text.split('|').map(str::to_owned).collect();
    parts[4] = "00".repeat(32);
    bad_parent.transactions[1].inputs[0].signature_script.0 = parts.join("|").into_bytes();
    let error = validate_pools_block(&bad_parent, prior, &utxos, 100_000, &settings).unwrap_err().to_string();
    assert_eq!(error, "pool share parent hash mismatch");
}
