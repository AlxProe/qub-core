use super::*;
use std::collections::HashSet;
use std::sync::atomic::AtomicUsize;

#[derive(Default)]
struct Trace {
    owner: Option<thread::ThreadId>,
    calls: Vec<String>,
    open: HashSet<String>,
    peak_open: usize,
    fail_play: usize,
    fail_close: bool,
    fail_open: bool,
    fail_open_after_create: bool,
}
struct FakeMci(Arc<Mutex<Trace>>);
impl MciCommands for FakeMci {
    fn command(&mut self, command: &str) -> Result<(), u32> {
        let mut trace = self.0.lock().unwrap();
        let owner = *trace.owner.get_or_insert_with(|| thread::current().id());
        assert_eq!(owner, thread::current().id(), "MCI owner changed");
        trace.calls.push(command.into());
        if command.starts_with("open ") {
            if trace.fail_open && !trace.fail_open_after_create {
                return Err(1);
            }
            assert!(trace
                .open
                .insert(command.split("alias ").nth(1).unwrap().into()));
            trace.peak_open = trace.peak_open.max(trace.open.len());
            if trace.fail_open {
                return Err(1);
            }
        } else if command.starts_with("close ") {
            if trace.fail_close {
                return Err(2);
            }
            trace
                .open
                .remove(command.split_whitespace().nth(1).unwrap());
        } else if command.starts_with("play ") && trace.fail_play > 0 {
            trace.fail_play -= 1;
            return Err(3);
        }
        Ok(())
    }
}
fn paths() -> [Option<String>; 3] {
    [
        Some("C:\\Core assets\\mined.mp3".into()),
        Some("network.mp3".into()),
        Some("loop.mp3".into()),
    ]
}
fn wait_until(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "worker did not make progress"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn hf135_audio_reuses_exactly_three_devices_for_30000_plays_then_closes() {
    let trace = Arc::new(Mutex::new(Trace::default()));
    let mut audio = MciAudio::new(FakeMci(trace.clone()), paths());
    for _ in 0..10000 {
        for sound in Sound::ALL {
            audio.play(sound);
        }
    }
    drop(audio);
    let trace = trace.lock().unwrap();
    assert_eq!(
        trace
            .calls
            .iter()
            .filter(|c| c.starts_with("open "))
            .count(),
        3
    );
    assert_eq!(
        trace
            .calls
            .iter()
            .filter(|c| c.starts_with("play "))
            .count(),
        30000
    );
    assert_eq!(
        trace
            .calls
            .iter()
            .filter(|c| c.starts_with("close "))
            .count(),
        3
    );
    assert_eq!(trace.peak_open, 3);
    assert!(trace.open.is_empty());
}

#[test]
fn hf135_audio_open_play_and_drop_share_one_worker_across_concurrent_requests() {
    let trace = Arc::new(Mutex::new(Trace::default()));
    let worker_trace = trace.clone();
    let service = Arc::new(
        AudioService::start(move || MciAudio::new(FakeMci(worker_trace), paths())).unwrap(),
    );
    let mut requests = vec![];
    for _ in 0..8 {
        let service = service.clone();
        requests.push(thread::spawn(move || {
            for _ in 0..1000 {
                for sound in Sound::ALL {
                    service.play(sound);
                }
            }
        }));
    }
    for request in requests {
        request.join().unwrap();
    }
    wait_until(|| {
        trace
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|c| c.starts_with("play qub_mining_loop"))
    });
    assert!(service.shutdown(Duration::from_secs(2)));
    let trace = trace.lock().unwrap();
    assert_ne!(trace.owner.unwrap(), thread::current().id());
    assert_eq!(
        trace
            .calls
            .iter()
            .filter(|c| c.starts_with("open "))
            .count(),
        3
    );
    assert_eq!(trace.peak_open, 3);
    assert!(trace.open.is_empty());
}

#[test]
fn hf135_audio_one_recovery_requires_confirmed_close_then_reuses_new_device() {
    let trace = Arc::new(Mutex::new(Trace::default()));
    let mut audio = MciAudio::new(FakeMci(trace.clone()), paths());
    trace.lock().unwrap().fail_play = 1;
    audio.play(Sound::NetworkMined);
    for _ in 0..100 {
        audio.play(Sound::NetworkMined);
    }
    let trace = trace.lock().unwrap();
    assert_eq!(
        trace
            .calls
            .iter()
            .filter(|c| c.starts_with("open "))
            .count(),
        4
    );
    assert_eq!(
        trace
            .calls
            .iter()
            .filter(|c| c.as_str() == "close qub_network_mined wait")
            .count(),
        1
    );
    assert_eq!(trace.peak_open, 3);
}

#[test]
fn hf135_audio_repeated_driver_failure_disables_sound_without_open_loop() {
    let trace = Arc::new(Mutex::new(Trace::default()));
    let mut audio = MciAudio::new(FakeMci(trace.clone()), paths());
    trace.lock().unwrap().fail_play = 100;
    for _ in 0..10000 {
        audio.play(Sound::NetworkMined);
    }
    drop(audio);
    let trace = trace.lock().unwrap();
    assert_eq!(
        trace
            .calls
            .iter()
            .filter(|c| c.starts_with("open "))
            .count(),
        4
    );
    assert_eq!(
        trace
            .calls
            .iter()
            .filter(|c| c.starts_with("play "))
            .count(),
        2
    );
    assert!(trace.open.is_empty());
}

#[test]
fn hf135_audio_failed_close_never_allows_another_open() {
    let trace = Arc::new(Mutex::new(Trace::default()));
    let mut audio = MciAudio::new(FakeMci(trace.clone()), paths());
    {
        let mut t = trace.lock().unwrap();
        t.fail_play = 1;
        t.fail_close = true;
    }
    for _ in 0..10000 {
        audio.play(Sound::Mined);
    }
    assert_eq!(
        trace
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|c| c.starts_with("open "))
            .count(),
        3
    );
    trace.lock().unwrap().fail_close = false;
    drop(audio);
    assert!(trace.lock().unwrap().open.is_empty());
}

#[test]
fn hf135_audio_missing_or_unsafe_asset_paths_never_reach_mci() {
    for bad in [
        None,
        Some(String::new()),
        Some("bad\"name.mp3".into()),
        Some("bad\nname.mp3".into()),
        Some("bad\0name.mp3".into()),
    ] {
        let trace = Arc::new(Mutex::new(Trace::default()));
        let mut audio = MciAudio::new(FakeMci(trace.clone()), [bad, None, None]);
        for sound in Sound::ALL {
            audio.play(sound);
        }
        drop(audio);
        assert!(trace.lock().unwrap().calls.is_empty());
    }
}

#[test]
fn hf135_audio_open_errors_are_cleaned_once_without_per_event_retries() {
    let trace = Arc::new(Mutex::new(Trace {
        fail_open: true,
        ..Trace::default()
    }));
    let mut audio = MciAudio::new(FakeMci(trace.clone()), paths());
    for _ in 0..1000 {
        for sound in Sound::ALL {
            audio.play(sound);
        }
    }
    drop(audio);
    let trace = trace.lock().unwrap();
    assert_eq!(
        trace
            .calls
            .iter()
            .filter(|c| c.starts_with("open "))
            .count(),
        3
    );
    assert_eq!(
        trace
            .calls
            .iter()
            .filter(|c| c.starts_with("close "))
            .count(),
        3
    );
    assert_eq!(
        trace
            .calls
            .iter()
            .filter(|c| c.starts_with("play "))
            .count(),
        0
    );
}

#[test]
fn hf135_audio_partial_open_with_failed_cleanup_is_retained_for_owner_drop() {
    let trace = Arc::new(Mutex::new(Trace {
        fail_open: true,
        fail_open_after_create: true,
        fail_close: true,
        ..Trace::default()
    }));
    let mut audio = MciAudio::new(FakeMci(trace.clone()), paths());
    for _ in 0..100 {
        for sound in Sound::ALL {
            audio.play(sound);
        }
    }
    assert_eq!(trace.lock().unwrap().open.len(), 3);
    trace.lock().unwrap().fail_close = false;
    drop(audio);
    let trace = trace.lock().unwrap();
    assert!(trace.open.is_empty());
    assert_eq!(
        trace
            .calls
            .iter()
            .filter(|c| c.starts_with("open "))
            .count(),
        3
    );
    assert_eq!(
        trace
            .calls
            .iter()
            .filter(|c| c.starts_with("close "))
            .count(),
        6
    );
}

#[test]
fn hf135_audio_mailbox_coalesces_flood_and_shutdown_discards_pending_work() {
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let trace = Arc::new(Mutex::new(Trace::default()));
    let worker_trace = trace.clone();
    let service = AudioService::start(move || {
        let audio = MciAudio::new(FakeMci(worker_trace), paths());
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        audio
    })
    .unwrap();
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    for _ in 0..50000 {
        for sound in Sound::ALL {
            service.play(sound);
        }
    }
    assert_eq!(service.mailbox.pending.load(Ordering::Acquire), 7);
    service.mailbox.stopped.store(true, Ordering::Release);
    release_tx.send(()).unwrap();
    assert!(service.shutdown(Duration::from_secs(2)));
    for sound in Sound::ALL {
        service.play(sound);
    }
    assert_eq!(service.mailbox.pending.load(Ordering::Acquire), 0);
    assert_eq!(
        trace
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|c| c.starts_with("play "))
            .count(),
        0
    );
    assert!(trace.lock().unwrap().open.is_empty());
}

#[test]
fn hf135_audio_stalled_driver_does_not_block_shutdown_or_spawn_replacements() {
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (finished_tx, finished_rx) = mpsc::channel();
    struct Stalled {
        release: mpsc::Receiver<()>,
        finished: mpsc::Sender<()>,
        started: Option<mpsc::Sender<()>>,
    }
    impl AudioBackend for Stalled {
        fn play(&mut self, _: Sound) {
            if let Some(started) = self.started.take() {
                started.send(()).unwrap();
                self.release.recv().unwrap();
            }
        }
    }
    impl Drop for Stalled {
        fn drop(&mut self) {
            let _ = self.finished.send(());
        }
    }
    let service = AudioService::start(move || Stalled {
        release: release_rx,
        finished: finished_tx,
        started: Some(started_tx),
    })
    .unwrap();
    service.play(Sound::Mined);
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    for _ in 0..10000 {
        service.play(Sound::NetworkMined);
    }
    let start = Instant::now();
    assert!(!service.shutdown(Duration::from_millis(20)));
    assert!(!service.shutdown(Duration::ZERO));
    assert!(start.elapsed() < Duration::from_secs(1));
    service.play(Sound::MiningLoop);
    assert_eq!(service.mailbox.pending.load(Ordering::Acquire), 0);
    release_tx.send(()).unwrap();
    finished_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    wait_until(|| service.shutdown(Duration::ZERO));
}

#[test]
fn hf135_audio_idle_owner_pumps_messages_and_stops_without_events() {
    struct Pump(Arc<AtomicUsize>);
    impl AudioBackend for Pump {
        fn play(&mut self, _: Sound) {}
        fn pump(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let count = Arc::new(AtomicUsize::new(0));
    let worker_count = count.clone();
    let service = AudioService::start(move || Pump(worker_count)).unwrap();
    wait_until(|| count.load(Ordering::Relaxed) >= 3);
    assert!(service.shutdown(Duration::from_secs(2)));
}
