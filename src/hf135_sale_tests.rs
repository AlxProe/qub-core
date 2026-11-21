//! Isolated sale-rule tests using the unmodified MAINNET configuration.
//! No network, wallet file, mining, testnet/regtest or transaction broadcast.
//! Synthetic height/UTXO fixtures exercise the sale gates; they are not a
//! purported fully validated historical chain or a live purchase.
use super::*;

fn settings() -> Settings {
    let mut settings: Settings = toml::from_str(include_str!("../config/mainnet.toml")).unwrap();
    settings.apply_network_consensus_overrides();
    settings.p2p.enabled = false;
    settings.mining.enabled = false;
    settings
}

fn purchase_fixture(
    settings: &Settings,
    listing_id: u32,
) -> (Transaction, HashMap<OutPoint, CoinRecord>) {
    // Public deterministic test-only key; it is never loaded from a wallet.
    let secret = SecretKey::from_slice(&[1; 32]).unwrap();
    let public = public_key_from_secret(&secret);
    let buyer = address_from_public_key(&settings.network.address_prefix, &public);
    let protocol = Address::parse_with_prefix(
        &settings.jin.protocol_address,
        &settings.network.address_prefix,
    )
    .unwrap();
    let units = JIN_UNITS_PER_COIN;
    let price = jin_swap_sale_price_atoms(settings, listing_id, units).unwrap();
    let (protocol_fee, miner_fee) = jin_swap_fee_split_atoms(settings, price).unwrap();
    let funded_atoms = 2 * ATOMS_PER_QUB;
    let marker_atoms = settings.jin_swap.marker_output_atoms;
    let point = OutPoint {
        txid: Hash256([17; 32]),
        vout: listing_id,
    };
    let coin = CoinRecord {
        tx_out: TxOut {
            value: Amount::from_atoms(funded_atoms).unwrap(),
            script_pubkey: buyer.script_pubkey(),
        },
        height: 0,
        is_coinbase: false,
    };
    let mut tx = Transaction {
        version: 1,
        inputs: vec![TxIn {
            previous_output: point.clone(),
            signature_script: ScriptBuf::empty(),
            sequence: u32::MAX,
        }],
        outputs: vec![
            TxOut {
                value: Amount::from_atoms(price + protocol_fee).unwrap(),
                script_pubkey: protocol.script_pubkey(),
            },
            TxOut {
                value: Amount::from_atoms(marker_atoms).unwrap(),
                script_pubkey: jin_sale_purchase_marker_script(settings, &buyer, listing_id, units)
                    .unwrap(),
            },
            TxOut {
                value: Amount::from_atoms(
                    funded_atoms - price - protocol_fee - marker_atoms - miner_fee - 1_000,
                )
                .unwrap(),
                script_pubkey: buyer.script_pubkey(),
            },
        ],
        locktime: 0,
    };
    let signature = sign_hash(
        &secret,
        tx.sighash_all(0, &coin.tx_out.script_pubkey).unwrap(),
    )
    .unwrap();
    tx.inputs[0].signature_script = encode_sig_script(&public.serialize(), &signature).unwrap();
    (tx, HashMap::from([(point, coin)]))
}

fn synthetic_chain_at_height(
    settings: &Settings,
    height: u32,
    utxos: HashMap<OutPoint, CoinRecord>,
) -> ChainState {
    let genesis = genesis_block(settings).unwrap();
    // Height is represented by history length. These synthetic headers are
    // intentionally never passed off as consensus-valid blocks.
    let mut blocks = vec![genesis.clone(); height as usize + 1];
    for (i, block) in blocks.iter_mut().enumerate().skip(1) {
        block.header.nonce = i as u32;
    }
    ChainState {
        network: settings.network.name.clone(),
        blocks: Arc::new(blocks),
        utxos: Arc::new(utxos),
        mempool: Arc::new(Vec::new()),
    }
}

#[test]
fn hf135_sale_mainnet_reservation_boundaries_and_display_capacity_match() {
    let settings = settings();
    assert_eq!(jin_swap_sale_batch_count(&settings).unwrap(), 85);
    assert_eq!(qub_jin_sale_reserve_lock_height(&settings), 16_666);
    assert_eq!(qub_jin_infusion_activation_height(&settings), 16_777);
    let before = jin_sale_listings_at_height(&settings, &HashMap::new(), 16_665).unwrap();
    assert_eq!(before.len(), 85);
    assert_eq!(
        before.iter().map(|l| l.total_units).sum::<u128>(),
        85_000_000 * JIN_UNITS_PER_COIN
    );
    for height in [16_666, 16_777, 100_000, 119_977, u32::MAX] {
        let after = jin_sale_listings_at_height(&settings, &HashMap::new(), height).unwrap();
        assert_eq!(
            after.iter().map(|l| l.listing_id).collect::<Vec<_>>(),
            (0..43).collect::<Vec<_>>()
        );
        assert_eq!(
            after.iter().map(|l| l.total_units).sum::<u128>(),
            43_000_000 * JIN_UNITS_PER_COIN
        );
        assert!(after.iter().all(|l| l.remaining_units == l.total_units));
        for id in 43..85 {
            assert_eq!(
                jin_swap_sale_listing_total_units_at_height(&settings, id, height).unwrap(),
                0
            );
        }
    }
    assert_eq!(
        qub_jin_bootstrap_units(&settings),
        42_000_000 * JIN_UNITS_PER_COIN
    );
}

#[test]
fn hf135_sale_every_reserved_batch_is_rejected_by_existing_consensus_gate() {
    let settings = settings();
    for id in 43..85 {
        let (tx, utxos) = purchase_fixture(&settings, id);
        let purchases = jin_sale_purchases_in_tx(&tx, &settings);
        assert_eq!(purchases.len(), 1);
        validate_tx_contextual(&tx, &utxos, 16_666, &settings, true).unwrap();
        let mut before_sold = HashMap::new();
        validate_jin_sale_purchase_state(
            &purchases,
            &tx,
            &utxos,
            &mut before_sold,
            16_665,
            &settings,
        )
        .unwrap();
        assert_eq!(before_sold.get(&id), Some(&JIN_UNITS_PER_COIN));
        for height in [16_666, 16_777, 100_000] {
            let mut sold = HashMap::from([(0, 7 * JIN_UNITS_PER_COIN)]);
            let original = sold.clone();
            let error = validate_jin_sale_purchase_state(
                &purchases, &tx, &utxos, &mut sold, height, &settings,
            )
            .unwrap_err();
            assert!(error.to_string().contains("insufficient remaining JIN"));
            assert_eq!(sold, original, "rejection changed sold state");
            let mut block = genesis_block(&settings).unwrap();
            block.transactions.push(tx.clone());
            let error =
                validate_jin_sale_block(&block, &[], &utxos, height, &settings).unwrap_err();
            assert!(error.to_string().contains("insufficient remaining JIN"));
        }
    }
}

#[test]
fn hf135_sale_last_eligible_batch_preserves_price_capacity_and_partial_sales() {
    let settings = settings();
    let (tx, utxos) = purchase_fixture(&settings, 42);
    let mut sold = HashMap::new();
    validate_jin_sale_purchase_state(
        &jin_sale_purchases_in_tx(&tx, &settings),
        &tx,
        &utxos,
        &mut sold,
        16_666,
        &settings,
    )
    .unwrap();
    let rows = jin_sale_listings_at_height(&settings, &sold, 16_666).unwrap();
    let last = rows.last().unwrap();
    assert_eq!(last.listing_id, 42);
    assert_eq!(last.price_atoms_per_jin, 5_200_000);
    assert_eq!(last.total_units, 1_000_000 * JIN_UNITS_PER_COIN);
    assert_eq!(last.sold_units, JIN_UNITS_PER_COIN);
    assert_eq!(last.remaining_units, 999_999 * JIN_UNITS_PER_COIN);
    sold.insert(42, last.total_units);
    let sold_out = jin_sale_listings_at_height(&settings, &sold, 16_666).unwrap();
    assert_eq!(sold_out.last().unwrap().remaining_units, 0);
    assert_eq!(
        sold_out.len(),
        43,
        "sold-out historical sale rows remain distinct from reserved rows"
    );
}

#[test]
fn hf135_sale_direct_wallet_buy_rejects_reserved_batches_before_input_selection() {
    let settings = settings();
    let chain = synthetic_chain_at_height(&settings, 16_665, HashMap::new());
    let empty_wallet = WalletFile::new("mainnet");
    for id in 43..85 {
        let error = empty_wallet
            .create_jin_public_sale_buy_transaction(
                &chain,
                &settings,
                id,
                JIN_UNITS_PER_COIN,
                Amount::from_atoms(1_000).unwrap(),
            )
            .unwrap_err();
        assert!(error
            .to_string()
            .contains("reserved for the QUB infusion bootstrap"));
    }
    let error = empty_wallet
        .create_jin_public_sale_buy_transaction(
            &chain,
            &settings,
            85,
            JIN_UNITS_PER_COIN,
            Amount::from_atoms(1_000).unwrap(),
        )
        .unwrap_err();
    assert!(error.to_string().contains("invalid JIN sale listing id"));
    assert!(chain.mempool.is_empty());
    assert!(chain.utxos.is_empty());
}

#[test]
fn hf135_sale_next_height_invalidates_old_reserved_pending_buy_without_mutation() {
    let settings = settings();
    let (tx, utxos) = purchase_fixture(&settings, 43);
    let mut chain = synthetic_chain_at_height(&settings, 16_665, utxos);
    let before_utxos = chain.utxos.clone();
    let before_blocks = chain.blocks.clone();
    // Revalidate the very same signed transaction across the activation edge.
    validate_jin_sale_transaction_against_chain(&tx, &chain, 16_665, &settings).unwrap();
    assert!(
        validate_jin_sale_transaction_against_chain(&tx, &chain, 16_666, &settings)
            .unwrap_err()
            .to_string()
            .contains("insufficient remaining JIN")
    );
    let error = chain
        .accept_transaction_to_mempool(tx.clone(), &settings)
        .unwrap_err();
    assert!(
        error.to_string().contains("insufficient remaining JIN"),
        "{error:#}"
    );
    assert!(chain.mempool.is_empty());
    assert!(Arc::ptr_eq(&before_utxos, &chain.utxos));
    assert!(Arc::ptr_eq(&before_blocks, &chain.blocks));
    Arc::make_mut(&mut chain.mempool).push(tx);
    let rows = jin_sale_listings(&settings, &chain).unwrap();
    assert_eq!(rows.len(), 43);
    assert!(rows.iter().all(|l| l.listing_id < 43 && l.sold_units == 0));
}

#[test]
fn hf135_sale_duplicate_and_malformed_markers_cannot_buy_reserved_batches() {
    let settings = settings();
    let (tx, utxos) = purchase_fixture(&settings, 43);
    let mut duplicate = tx.clone();
    duplicate.outputs.push(tx.outputs[1].clone());
    let mut sold = HashMap::new();
    let error = validate_jin_sale_purchase_state(
        &jin_sale_purchases_in_tx(&duplicate, &settings),
        &duplicate,
        &utxos,
        &mut sold,
        16_666,
        &settings,
    )
    .unwrap_err();
    assert!(error.to_string().contains("one JIN sale listing at a time"));
    assert!(sold.is_empty());
    for suffix in ["|extra", "|"] {
        let mut malformed = tx.clone();
        malformed.outputs[1]
            .script_pubkey
            .0
            .extend_from_slice(suffix.as_bytes());
        assert!(jin_sale_purchases_in_tx(&malformed, &settings).is_empty());
        let mut ledger = HashMap::from([(
            settings.jin.protocol_address.clone(),
            85_000_000 * JIN_UNITS_PER_COIN,
        )]);
        let before = ledger.clone();
        validate_jin_transaction_with_ledger(
            &malformed,
            &mut ledger,
            &utxos,
            16_666,
            &settings,
            None,
        )
        .unwrap();
        assert_eq!(ledger, before, "an unrecognized marker credited JIN");
    }
}
