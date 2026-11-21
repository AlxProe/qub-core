//! Recovery and cancellation against the real first three MAINNET blocks.
//! Every write is isolated under a fresh temporary directory. No miner, peer,
//! wallet, testnet/regtest fixture, or production data directory is opened.
use super::*;
use std::collections::BTreeMap;

struct Fixture {
    settings: Settings,
    paths: NodePaths,
    history: ChainState,
    current: FastStoragePointer,
    previous: FastStoragePointer,
}

impl Fixture {
    fn new() -> Self {
        let (mut settings, history) = crate::hf134_tests::fixture();
        settings.node.data_dir = std::env::temp_dir()
            .join(format!(
                "qub-hf135-recovery-{}-{}",
                std::process::id(),
                now_nanos_u64()
            ))
            .display()
            .to_string();
        let paths = NodePaths::from_settings(&settings);
        paths.ensure_dirs().unwrap();
        let mut chain = ChainState::new_with_genesis(&settings).unwrap();
        initialize_new_chain(&settings, &paths, &chain).unwrap();
        for block in history.blocks.iter().skip(1).take(2) {
            chain.connect_block(block.clone(), &settings).unwrap();
            // Commit directly: tests deliberately do not launch background
            // maintenance/export workers that could obscure read-only checks.
            commit_chain(&settings, &paths, &chain).unwrap();
        }
        let current = read_pointer_path(&paths, &settings, &paths.fast_pointer_file).unwrap();
        let previous =
            read_pointer_path(&paths, &settings, &paths.fast_previous_pointer_file).unwrap();
        assert_eq!(current.committed_height, 2);
        assert_eq!(previous.committed_height, 1);
        Self {
            settings,
            paths,
            history,
            current,
            previous,
        }
    }

    fn state_path(&self, pointer: &FastStoragePointer) -> PathBuf {
        safe_child(&self.paths, &pointer.state_file).unwrap()
    }

    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn visit(root: &Path, dir: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                if entry.file_type().unwrap().is_dir() {
                    visit(root, &path, files);
                } else {
                    assert!(entry.file_type().unwrap().is_file());
                    files.insert(
                        path.strip_prefix(root).unwrap().to_path_buf(),
                        fs::read(path).unwrap(),
                    );
                }
            }
        }
        let mut files = BTreeMap::new();
        visit(&self.paths.data_dir, &self.paths.data_dir, &mut files);
        files
    }

    fn assert_previous_chain(&self, chain: &ChainState, identity: &FastStorageIdentity) {
        let expected =
            ChainState::from_blocks(self.history.blocks[..2].to_vec(), &self.settings).unwrap();
        assert_eq!(identity, &self.previous.identity());
        assert_eq!(chain.blocks, expected.blocks);
        assert_eq!(chain.utxos, expected.utxos);
        assert_eq!(chain.mempool, expected.mempool);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.paths.data_dir);
    }
}

#[test]
fn hf135_recovery_missing_or_corrupt_current_uses_previous_without_writing() {
    for damage in 0..4 {
        let fixture = Fixture::new();
        match damage {
            0 => fs::write(&fixture.paths.fast_pointer_file, b"{incomplete-current").unwrap(),
            1 => fs::remove_file(&fixture.paths.fast_pointer_file).unwrap(),
            2 => fs::write(fixture.state_path(&fixture.current), b"{incomplete-state").unwrap(),
            _ => fs::remove_file(fixture.state_path(&fixture.current)).unwrap(),
        }
        let before = fixture.files();
        for full_validate in [false, true] {
            let (chain, identity, used_previous) =
                load_fast_chain_once(&fixture.settings, &fixture.paths, full_validate).unwrap();
            assert!(used_previous, "CURRENT damage case {damage}");
            fixture.assert_previous_chain(&chain, &identity);
        }
        // The gateway's lightweight mempool and storage-statistics readers use
        // the same committed state, including the streaming metadata path.
        let (mempool, identity) = load_committed_mempool_with_identity(&fixture.settings).unwrap();
        assert!(mempool.is_empty());
        assert_eq!(identity.unwrap(), fixture.previous.identity());
        let stats = fast_storage_stats(&fixture.settings).unwrap();
        assert_eq!(stats.height, fixture.previous.committed_height);
        assert_eq!(stats.tip_hash, fixture.previous.tip_hash.to_string());
        assert_eq!(
            fixture.files(),
            before,
            "recovery read wrote files, case {damage}"
        );
    }
}

#[test]
fn hf135_recovery_unusable_current_and_previous_never_reimport_legacy() {
    for damage in 0..5 {
        let fixture = Fixture::new();
        // A valid compatibility export must never become an alternative
        // consensus source once either authoritative FCE pointer exists.
        fs::write(
            &fixture.paths.chain_file,
            serde_json::to_vec(&fixture.history.to_persisted()).unwrap(),
        )
        .unwrap();
        match damage {
            0 => {
                fs::write(&fixture.paths.fast_pointer_file, b"{bad-current").unwrap();
                fs::write(&fixture.paths.fast_previous_pointer_file, b"{bad-previous").unwrap();
            }
            1 => {
                fs::write(&fixture.paths.fast_pointer_file, b"{bad-current").unwrap();
                fs::remove_file(&fixture.paths.fast_previous_pointer_file).unwrap();
            }
            2 => {
                fs::remove_file(&fixture.paths.fast_pointer_file).unwrap();
                fs::write(&fixture.paths.fast_previous_pointer_file, b"{bad-previous").unwrap();
            }
            3 => {
                fs::write(fixture.state_path(&fixture.current), b"{bad-current-state").unwrap();
                fs::write(
                    fixture.state_path(&fixture.previous),
                    b"{bad-previous-state",
                )
                .unwrap();
            }
            _ => {
                fs::remove_file(fixture.state_path(&fixture.current)).unwrap();
                fs::remove_file(fixture.state_path(&fixture.previous)).unwrap();
            }
        }
        assert!(fixture.paths.fast_storage_exists());
        let before = fixture.files();
        assert!(load_or_init_chain(&fixture.settings).is_err());
        assert!(load_committed_chain_with_identity(&fixture.settings, false).is_err());
        assert!(load_committed_mempool_with_identity(&fixture.settings).is_err());
        assert!(fast_storage_stats(&fixture.settings).is_err());
        assert_eq!(
            fixture.files(),
            before,
            "failed load rewrote storage, case {damage}"
        );
        assert!(!fixture.paths.fast_storage_lock_file.exists());
    }
}

#[test]
fn hf135_recovery_uncommitted_journal_suffix_is_read_only_until_next_commit() {
    let fixture = Fixture::new();
    let journal_path = safe_child(&fixture.paths, &fixture.current.blocks_file).unwrap();
    let committed_prefix = fs::read(&journal_path).unwrap();
    assert_eq!(committed_prefix.len() as u64, fixture.current.journal_bytes);
    let mut journal = OpenOptions::new().append(true).open(&journal_path).unwrap();
    journal.write_all(b"{uncommitted-crash-suffix}\n").unwrap();
    journal.sync_all().unwrap();
    drop(journal);
    let before = fixture.files();
    let (retained, identity, recovered) =
        load_fast_chain_once(&fixture.settings, &fixture.paths, true).unwrap();
    assert!(!recovered);
    assert_eq!(identity, fixture.current.identity());
    assert_eq!(retained.blocks.as_slice(), &fixture.history.blocks[..3]);
    assert_eq!(
        fixture.files(),
        before,
        "readers must not truncate an uncommitted suffix"
    );
    // PersistedChainState sorts UTXOs and represents outpoints as values;
    // ChainState's HashMap<OutPoint, _> cannot be a JSON object directly.
    let retained_bytes = serde_json::to_vec(&retained.to_persisted()).unwrap();

    let mut candidate = retained.clone();
    candidate
        .connect_block(fixture.history.blocks[3].clone(), &fixture.settings)
        .unwrap();
    commit_chain(&fixture.settings, &fixture.paths, &candidate).unwrap();
    let (loaded, identity, recovered) =
        load_fast_chain_once(&fixture.settings, &fixture.paths, true).unwrap();
    assert!(!recovered);
    assert_eq!(identity.committed_height, 3);
    assert_eq!(loaded.blocks, fixture.history.blocks);
    assert_eq!(loaded.utxos, fixture.history.utxos);
    let mut expected_journal = Vec::new();
    for block in fixture.history.blocks.iter() {
        serde_json::to_writer(&mut expected_journal, block).unwrap();
        expected_journal.push(b'\n');
    }
    assert_eq!(fs::read(&journal_path).unwrap(), expected_journal);
    assert_eq!(
        serde_json::to_vec(&retained.to_persisted()).unwrap(),
        retained_bytes
    );
    let (previous, previous_identity) = load_fast_chain_from_pointer_path(
        &fixture.settings,
        &fixture.paths,
        &fixture.paths.fast_previous_pointer_file,
        true,
    )
    .unwrap();
    assert_eq!(previous_identity, fixture.current.identity());
    assert_eq!(previous.blocks, retained.blocks);
    assert_eq!(previous.utxos, retained.utxos);
}

#[test]
fn hf135_recovery_checksummed_wrong_utxos_are_never_consensus_accepted() {
    for keep_previous in [false, true] {
        let fixture = Fixture::new();
        let mut pointer = fixture.current.clone();
        let (mut state, _) = read_state(&fixture.paths, &fixture.settings, &pointer).unwrap();
        assert!(!state.utxos.is_empty());
        state.utxos.clear();
        let body = serde_json::to_vec(&state).unwrap();
        pointer.state_sha256 = sha256_hex(&body);
        fs::write(fixture.state_path(&pointer), body).unwrap();
        atomic_replace_json(&fixture.paths.fast_pointer_file, &pointer, true).unwrap();
        if !keep_previous {
            fs::remove_file(&fixture.paths.fast_previous_pointer_file).unwrap();
        }
        let before = fixture.files();
        let (ui, ui_identity, recovered) =
            load_fast_chain_once(&fixture.settings, &fixture.paths, false).unwrap();
        assert!(!recovered);
        assert_eq!(ui_identity, pointer.identity());
        assert_eq!(ui.height(), 2);
        assert!(
            ui.utxos.is_empty(),
            "UI structural loading is not consensus validation"
        );
        let result = load_fast_chain_once(&fixture.settings, &fixture.paths, true);
        if keep_previous {
            let (chain, identity, recovered) = result.unwrap();
            assert!(recovered);
            fixture.assert_previous_chain(&chain, &identity);
        } else {
            assert!(format!("{:#}", result.unwrap_err()).contains("UTXO mismatch after replay"));
        }
        assert_eq!(fixture.files(), before, "consensus rejection rewrote files");
        assert!(crate::validation_progress::snapshot(&fixture.settings.node.data_dir).is_none());
    }
}

#[test]
fn hf135_recovery_cancelled_validation_does_not_enter_previous_recovery() {
    let fixture = Fixture::new();
    let before = fixture.files();
    // Call the capture/replay stage directly so cancellation occurs in
    // validate_all after reading CURRENT, rather than its outer preflight.
    let result =
        crate::p2p::hf130_with_mining_cancellation(Arc::new(AtomicBool::new(true)), || {
            load_fast_chain_once(&fixture.settings, &fixture.paths, true)
        });
    let error = result.unwrap_err();
    assert_eq!(
        error.to_string(),
        "mining operation cancelled",
        "cancellation must not become CURRENT-corruption/PREVIOUS-recovery context"
    );
    assert_eq!(fixture.files(), before);
    assert!(crate::validation_progress::snapshot(&fixture.settings.node.data_dir).is_none());
    let (chain, identity, recovered) =
        load_fast_chain_once(&fixture.settings, &fixture.paths, true).unwrap();
    assert!(!recovered);
    assert_eq!(identity, fixture.current.identity());
    assert_eq!(chain.height(), 2);
    assert_eq!(fixture.files(), before);
}
