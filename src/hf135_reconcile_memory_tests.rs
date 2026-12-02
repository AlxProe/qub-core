//! Offline MAINNET history and adversarial reconciliation races. Synthetic
//! spends are funded only inside an isolated in-memory UTXO fixture; no wallet
//! files, listeners, mining, testnet or regtest are used.
use super::*;

struct Fixture {
    settings: Settings,
    paths: NodePaths,
    chain: ChainState,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let (mut settings, chain) = crate::hf134_tests::fixture();
        settings.node.data_dir = std::env::temp_dir()
            .join(format!(
                "qub-hf135-reconcile-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ))
            .display()
            .to_string();
        let paths = NodePaths::from_settings(&settings);
        paths.ensure_dirs().unwrap();
        Self {
            settings,
            paths,
            chain,
        }
    }
    fn write(&self, chain: &ChainState) -> FastStorageIdentity {
        crate::fast_storage::initialize_new_chain(&self.settings, &self.paths, chain).unwrap()
    }
    fn remove_journal(&self) {
        for entry in fs::read_dir(&self.paths.fast_storage_dir).unwrap() {
            let path = entry.unwrap().path();
            if path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("blocks-")
            {
                fs::remove_file(path).unwrap();
            }
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.paths.data_dir);
    }
}

fn assert_unchanged(actual: &ChainState, before: &ChainState) {
    assert_eq!(actual.network, before.network);
    assert!(Arc::ptr_eq(&actual.blocks, &before.blocks));
    assert!(Arc::ptr_eq(&actual.utxos, &before.utxos));
    assert!(Arc::ptr_eq(&actual.mempool, &before.mempool));
}

#[test]
fn hf135_reconcile_same_tip_revision_skips_entire_block_journal() {
    let fixture = Fixture::new();
    let identity = fixture.write(&fixture.chain);
    fixture.remove_journal();
    let mut live_identity = identity.clone();
    live_identity.state_revision = 0;
    live_identity.generation = 0;
    live_identity.mempool_digest = Hash256::double_sha256(b"older mempool");
    let capture =
        hf135_load_committed_reconcile(&fixture.settings, Some(&identity), Some(&live_identity))
            .unwrap();
    assert!(matches!(&capture, Hf135CommittedCapture::Mempool(_, _)));
    assert!(
        load_committed_chain_with_identity(&fixture.settings, false).is_err(),
        "the fixture must actually lack a usable journal"
    );
    let mut local = fixture.chain.clone();
    let (relay, dirty) =
        hf135_reconcile_committed_capture(&mut local, capture, Some(&identity), &fixture.settings)
            .unwrap()
            .unwrap();
    assert!(relay.is_empty());
    assert!(!dirty);
    assert_unchanged(&local, &fixture.chain);
}

#[test]
fn hf135_reconcile_same_height_different_hash_needs_full_capture() {
    let fixture = Fixture::new();
    let identity = fixture.write(&fixture.chain);
    let mut live_identity = identity.clone();
    live_identity.tip_hash = Hash256::double_sha256(b"another equal-height branch");
    assert!(!hf135_same_committed_tip(
        Some(&identity),
        Some(&live_identity)
    ));
    let capture =
        hf135_load_committed_reconcile(&fixture.settings, Some(&identity), Some(&live_identity))
            .unwrap();
    assert!(matches!(capture, Hf135CommittedCapture::Chain(_, _)));
    fixture.remove_journal();
    assert!(hf135_load_committed_reconcile(
        &fixture.settings,
        Some(&identity),
        Some(&live_identity)
    )
    .is_err());
}

#[test]
fn hf135_reconcile_current_revision_race_cannot_publish_mempool() {
    let fixture = Fixture::new();
    let captured = fixture.write(&fixture.chain);
    for current in [
        None,
        Some({
            let mut next = captured.clone();
            next.state_revision += 1;
            next
        }),
    ] {
        let mut local = fixture.chain.clone();
        let capture = Hf135CommittedCapture::Mempool(
            vec![fixture.chain.blocks[1].transactions[0].clone()],
            captured.clone(),
        );
        assert!(hf135_reconcile_committed_capture(
            &mut local,
            capture,
            current.as_ref(),
            &fixture.settings
        )
        .unwrap()
        .is_none());
        assert_unchanged(&local, &fixture.chain);
    }
}

#[test]
fn hf135_reconcile_live_tip_change_cannot_publish_old_mempool() {
    let fixture = Fixture::new();
    let identity = fixture.write(&fixture.chain);
    let older =
        ChainState::from_blocks(fixture.chain.blocks[..3].to_vec(), &fixture.settings).unwrap();
    let mut sibling = fixture.chain.clone();
    // Deliberately invalid branch identity, only to exercise the race guard.
    // No block in this adversarial view is ever validated or published.
    Arc::make_mut(&mut sibling.blocks)
        .last_mut()
        .unwrap()
        .header
        .nonce ^= 1;
    for before in [older, sibling] {
        let mut local = before.clone();
        assert!(hf135_reconcile_committed_capture(
            &mut local,
            Hf135CommittedCapture::Mempool(Vec::new(), identity.clone()),
            Some(&identity),
            &fixture.settings
        )
        .unwrap()
        .is_none());
        assert_unchanged(&local, &before);
    }
}

#[test]
fn hf135_reconcile_identity_network_version_and_work_are_checked() {
    let fixture = Fixture::new();
    let identity = fixture.write(&fixture.chain);
    let mut wrong_network = identity.clone();
    wrong_network.network = "wrong-network".into();
    let mut wrong_version = identity.clone();
    wrong_version.tip_block_version += 1;
    let mut wrong_work = identity.clone();
    wrong_work.total_work_hex.push('0');
    for forged in [wrong_network, wrong_version, wrong_work] {
        assert!(!hf135_same_committed_tip(Some(&forged), Some(&identity)));
        let mut local = fixture.chain.clone();
        assert!(hf135_reconcile_committed_capture(
            &mut local,
            Hf135CommittedCapture::Mempool(Vec::new(), forged.clone()),
            Some(&forged),
            &fixture.settings
        )
        .unwrap()
        .is_none());
        assert_unchanged(&local, &fixture.chain);
    }
}

fn synthetic_spend(chain: &mut ChainState, settings: &Settings, marker: u8) -> Transaction {
    // Fixed public test key; never stored or used for real funds.
    let secret = crate::secret_key_from_hex(&hex::encode([marker; 32])).unwrap();
    let public = public_key_from_secret(&secret);
    let address = address_from_public_key(&settings.network.address_prefix, &public);
    let key = WalletKey {
        address: address.to_string(),
        public_key_hex: hex::encode(public.serialize()),
        secret_key_hex: hex::encode([marker; 32]),
        label: "offline fixture".into(),
        created_height: 0,
    };
    let wallet = WalletFile {
        loaded_digest: None,
        version: 1,
        network: settings.network.name.clone(),
        keys: vec![key],
        default_index: Some(0),
    };
    Arc::make_mut(&mut chain.utxos).insert(
        OutPoint {
            txid: Hash256::double_sha256(&[marker]),
            vout: 0,
        },
        CoinRecord {
            tx_out: TxOut {
                value: Amount::from_atoms(100_000_000).unwrap(),
                script_pubkey: address.script_pubkey(),
            },
            height: 0,
            is_coinbase: false,
        },
    );
    wallet
        .create_signed_transaction(
            chain,
            settings,
            &address,
            Amount::from_atoms(50_000_000).unwrap(),
            Amount::from_atoms(settings.mempool.min_relay_fee_atoms.max(10_000)).unwrap(),
        )
        .unwrap()
}

#[test]
fn hf135_reconcile_mempool_only_preserves_union_and_normal_admission() {
    let fixture = Fixture::new();
    let mut base = fixture.chain.clone();
    let first = synthetic_spend(&mut base, &fixture.settings, 1);
    let second = synthetic_spend(&mut base, &fixture.settings, 2);
    let mut local = base.clone();
    local
        .accept_transaction_to_mempool(first.clone(), &fixture.settings)
        .unwrap();
    let retained = local.clone();
    let mut disk = base;
    disk.accept_transaction_to_mempool(second.clone(), &fixture.settings)
        .unwrap();
    let identity = fixture.write(&disk);
    let capture =
        hf135_load_committed_reconcile(&fixture.settings, Some(&identity), Some(&identity))
            .unwrap();
    let mut reference = local.clone();
    let expected_relay =
        hf132_reconcile_committed_view(&mut reference, disk, &fixture.settings).unwrap();
    let (relay, dirty) =
        hf135_reconcile_committed_capture(&mut local, capture, Some(&identity), &fixture.settings)
            .unwrap()
            .unwrap();
    assert_eq!(relay, expected_relay);
    assert_eq!(relay, vec![second]);
    assert!(
        dirty,
        "the local transaction must be persisted alongside the disk transaction"
    );
    assert_eq!(local.mempool, reference.mempool);
    assert_eq!(local.mempool.len(), 2);
    assert_eq!(retained.mempool.as_ref(), &vec![first]);
    assert!(Arc::ptr_eq(&local.blocks, &retained.blocks));
    assert!(Arc::ptr_eq(&local.utxos, &retained.utxos));
}

#[test]
fn hf135_reconcile_mempool_only_rejects_invalid_stored_transaction() {
    let fixture = Fixture::new();
    let mut disk = fixture.chain.clone();
    Arc::make_mut(&mut disk.mempool).push(fixture.chain.blocks[1].transactions[0].clone());
    let identity = fixture.write(&disk);
    let capture =
        hf135_load_committed_reconcile(&fixture.settings, Some(&identity), Some(&identity))
            .unwrap();
    let mut local = fixture.chain.clone();
    let (relay, dirty) =
        hf135_reconcile_committed_capture(&mut local, capture, Some(&identity), &fixture.settings)
            .unwrap()
            .unwrap();
    assert!(relay.is_empty());
    assert!(dirty);
    assert_unchanged(&local, &fixture.chain);
}

#[test]
fn hf135_reconcile_full_capture_cannot_downgrade_stronger_live_chain() {
    let fixture = Fixture::new();
    let weaker =
        ChainState::from_blocks(fixture.chain.blocks[..3].to_vec(), &fixture.settings).unwrap();
    let identity = fixture.write(&weaker);
    let capture = hf135_load_committed_reconcile(&fixture.settings, Some(&identity), None).unwrap();
    let mut local = fixture.chain.clone();
    let original_work = local.total_work_hex().unwrap();
    let (relay, dirty) =
        hf135_reconcile_committed_capture(&mut local, capture, Some(&identity), &fixture.settings)
            .unwrap()
            .unwrap();
    assert!(relay.is_empty());
    assert!(!dirty);
    assert_eq!(local.total_work_hex().unwrap(), original_work);
    assert_unchanged(&local, &fixture.chain);
}
