//! HF135: one audio owner for the GUI lifetime, with a fixed-size event mailbox.
//! MCI devices must never be opened/recovered by disposable playback threads.
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Mined,
    NetworkMined,
    MiningLoop,
}

impl Sound {
    const ALL: [Self; 3] = [Self::Mined, Self::NetworkMined, Self::MiningLoop];
    fn index(self) -> usize {
        self as usize
    }
    fn bit(self) -> u8 {
        1 << self.index()
    }
    fn alias(self) -> &'static str {
        match self {
            Self::Mined => "qub_mined",
            Self::NetworkMined => "qub_network_mined",
            Self::MiningLoop => "qub_mining_loop",
        }
    }
}

pub trait AudioBackend {
    fn play(&mut self, sound: Sound);
    fn pump(&mut self) {}
}

struct Mailbox {
    pending: AtomicU8,
    stopped: AtomicBool,
    finished: AtomicBool,
}
struct Finished(Arc<Mailbox>);
impl Drop for Finished {
    fn drop(&mut self) {
        self.0.stopped.store(true, Ordering::Release);
        self.0.pending.store(0, Ordering::Release);
        self.0.finished.store(true, Ordering::Release);
    }
}

pub struct AudioService {
    mailbox: Arc<Mailbox>,
    wake: mpsc::SyncSender<()>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl AudioService {
    pub fn start<B, F>(factory: F) -> std::io::Result<Self>
    where
        B: AudioBackend + 'static,
        F: FnOnce() -> B + Send + 'static,
    {
        let mailbox = Arc::new(Mailbox {
            pending: AtomicU8::new(0),
            stopped: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        });
        let state = mailbox.clone();
        let (wake, receive) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("qub-audio-owner".into())
            .spawn(move || {
                let _finished = Finished(state.clone());
                // Construction, every command, and destruction all occur here.
                // The native backend need not be Send: it never leaves this thread.
                let mut backend = factory();
                while !state.stopped.load(Ordering::Acquire) {
                    let pending = state.pending.swap(0, Ordering::AcqRel);
                    for sound in Sound::ALL {
                        if state.stopped.load(Ordering::Acquire) {
                            break;
                        }
                        if pending & sound.bit() != 0 {
                            backend.play(sound);
                        }
                    }
                    backend.pump();
                    if state.stopped.load(Ordering::Acquire) {
                        break;
                    }
                    match receive.recv_timeout(Duration::from_millis(20)) {
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
                state.stopped.store(true, Ordering::Release);
                state.pending.store(0, Ordering::Release);
                drop(backend); // Close owned devices on their owner before exit.
            })?;
        Ok(Self {
            mailbox,
            wake,
            worker: Mutex::new(Some(worker)),
        })
    }

    pub fn play(&self, sound: Sound) {
        if self.mailbox.stopped.load(Ordering::Acquire) {
            return;
        }
        // Coalesce repeated notifications: at most one pending bit per sound,
        // regardless of event volume or a stalled third-party audio driver.
        self.mailbox.pending.fetch_or(sound.bit(), Ordering::AcqRel);
        let _ = self.wake.try_send(());
    }

    pub fn shutdown(&self, budget: Duration) -> bool {
        self.mailbox.stopped.store(true, Ordering::Release);
        self.mailbox.pending.store(0, Ordering::Release);
        let _ = self.wake.try_send(());
        let worker = self.worker.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(worker) = worker else {
            return self.mailbox.finished.load(Ordering::Acquire);
        };
        let started = Instant::now();
        while !worker.is_finished() && started.elapsed() < budget {
            thread::sleep(Duration::from_millis(2).min(budget.saturating_sub(started.elapsed())));
        }
        if worker.is_finished() {
            let _ = worker.join();
            true
        } else {
            // Do not hang Core shutdown on a broken system audio driver. This
            // single owner is never replaced; process exit reclaims resources.
            false
        }
    }
}

impl Drop for AudioService {
    fn drop(&mut self) {
        self.shutdown(Duration::from_millis(250));
    }
}

pub trait MciCommands {
    fn command(&mut self, command: &str) -> Result<(), u32>;
    fn pump(&mut self) {}
}

struct Device {
    path: Option<String>,
    open: bool,
    disabled: bool,
    recovery_used: bool,
}

pub struct MciAudio<B: MciCommands> {
    backend: B,
    devices: [Device; 3],
}

impl<B: MciCommands> MciAudio<B> {
    pub fn new(backend: B, paths: [Option<String>; 3]) -> Self {
        let mut this = Self {
            backend,
            devices: paths.map(|path| Device {
                path: path
                    .filter(|p| !p.is_empty() && !p.chars().any(|c| c == '"' || c.is_control())),
                open: false,
                disabled: false,
                recovery_used: false,
            }),
        };
        for sound in Sound::ALL {
            this.open(sound);
        }
        this
    }

    fn open(&mut self, sound: Sound) -> bool {
        let device = &mut self.devices[sound.index()];
        if device.open || device.disabled {
            return false;
        }
        let Some(path) = &device.path else {
            device.disabled = true;
            return false;
        };
        match self.backend.command(&format!(
            "open \"{path}\" type mpegvideo alias {}",
            sound.alias()
        )) {
            Ok(()) => {
                device.open = true;
                true
            }
            Err(_) => {
                // No repeated open loop if a driver partially initializes and
                // then fails. Attempt cleanup and silence this sound for now.
                device.disabled = true;
                // Mark the result as uncertain until close confirms cleanup;
                // Drop retries a failed cleanup, without ever reopening it.
                device.open = true;
                self.close(sound);
                false
            }
        }
    }

    fn close(&mut self, sound: Sound) -> bool {
        let device = &mut self.devices[sound.index()];
        if !device.open {
            return true;
        }
        if self
            .backend
            .command(&format!("close {} wait", sound.alias()))
            .is_ok()
        {
            device.open = false;
            true
        } else {
            // An uncertain close must never be followed by another open.
            device.disabled = true;
            false
        }
    }

    fn restart(&mut self, sound: Sound) -> bool {
        let alias = sound.alias();
        let _ = self.backend.command(&format!("stop {alias}"));
        let _ = self.backend.command(&format!("seek {alias} to start"));
        self.backend
            .command(&format!("play {alias} from 0"))
            .is_ok()
    }
}

impl<B: MciCommands> AudioBackend for MciAudio<B> {
    fn play(&mut self, sound: Sound) {
        let index = sound.index();
        if !self.devices[index].open || self.devices[index].disabled {
            return;
        }
        if self.restart(sound) {
            return;
        }
        if !self.close(sound) {
            return;
        }
        if self.devices[index].recovery_used {
            self.devices[index].disabled = true;
            return;
        }
        self.devices[index].recovery_used = true;
        // One lifetime recovery per sound, only after a successful close.
        if self.open(sound) && !self.restart(sound) {
            self.devices[index].disabled = true;
            self.close(sound);
        }
    }
    fn pump(&mut self) {
        self.backend.pump();
    }
}

impl<B: MciCommands> Drop for MciAudio<B> {
    fn drop(&mut self) {
        for sound in Sound::ALL {
            self.close(sound);
        }
        self.backend.pump();
    }
}

#[cfg(test)]
#[path = "hf135_audio_tests.rs"]
mod hf135_audio_tests;
