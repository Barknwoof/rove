//! Runs a [`Player`] on its own thread.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use rove_audio::{Granted, OutputBackend, PcmFormat};

use crate::{Command, Event, Listen, Open, Player};

/// The shape a device was opened in, and what it says about itself.
type Opened = (PcmFormat, Option<Granted>);

/// How long the thread sleeps between steps. The ring holds half a second.
const STEP: Duration = Duration::from_millis(10);

/// A handle to the playback thread. Dropping it stops playback.
pub struct Engine<T> {
    /// `None` after closing. Dropping the sender is the stop signal.
    commands: Mutex<Option<Sender<Command<T>>>>,
    position_ms: Arc<AtomicU64>,
    current: Arc<Mutex<Option<T>>>,
    output: Arc<Mutex<Option<Opened>>>,
    waiting: Arc<AtomicBool>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

/// What the playback thread tells. Both end when the engine is closed.
pub struct Told<T> {
    pub events: Receiver<Event>,
    /// Each track that was heard, once it no longer is.
    pub listens: Receiver<Listen<T>>,
}

impl<T: Clone + Send + 'static> Engine<T> {
    /// Starts the thread. `now` says when a listen starts.
    pub fn start(
        backend: Box<dyn OutputBackend>,
        opener: Box<dyn Open<T>>,
        now: Box<dyn Fn() -> SystemTime + Send>,
    ) -> std::io::Result<(Self, Told<T>)> {
        let (commands, inbox) = channel::<Command<T>>();
        let (outbox, events) = channel();
        let (history, listens) = channel();
        let position_ms = Arc::new(AtomicU64::new(0));
        let position = Arc::clone(&position_ms);
        let current = Arc::new(Mutex::new(None));
        let audible = Arc::clone(&current);
        let output = Arc::new(Mutex::new(None));
        let opened = Arc::clone(&output);
        let waiting = Arc::new(AtomicBool::new(false));
        let waits = Arc::clone(&waiting);
        let thread = std::thread::Builder::new()
            .name("rove-playback".to_owned())
            .spawn(move || {
                // Made here, because the device's stream must stay on one thread.
                let mut player = Player::new(backend, opener).with_clock(now);
                loop {
                    match inbox.recv_timeout(STEP) {
                        Ok(command) => player.handle(command),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    player.tick();
                    position.store(player.position_ms().unwrap_or(0), Ordering::Relaxed);
                    waits.store(player.waiting(), Ordering::Relaxed);
                    *opened.lock().unwrap_or_else(PoisonError::into_inner) = player.output();
                    for event in player.take_events() {
                        // Before the event goes out, so that whoever hears of it can ask what it was about.
                        match event {
                            Event::Started(entry)
                            | Event::Loaded(entry)
                            | Event::Loading(entry)
                            | Event::SourceLost(entry, _) => {
                                let item =
                                    player.queue().get(entry).map(|entry| entry.item.clone());
                                *audible.lock().unwrap_or_else(PoisonError::into_inner) = item;
                            }
                            Event::Ended | Event::Stopped => {
                                *audible.lock().unwrap_or_else(PoisonError::into_inner) = None;
                            }
                            _ => {}
                        }
                        // Nobody listening is not a reason to stop the music.
                        let _ = outbox.send(event);
                    }
                    for listen in player.take_listens() {
                        let _ = history.send(listen);
                    }
                }
                player.finish();
                for listen in player.take_listens() {
                    let _ = history.send(listen);
                }
            })?;
        let engine = Self {
            commands: Mutex::new(Some(commands)),
            position_ms,
            current,
            output,
            waiting,
            thread: Mutex::new(Some(thread)),
        };
        Ok((engine, Told { events, listens }))
    }

    /// Returns `false` if the playback thread has stopped.
    pub fn send(&self, command: Command<T>) -> bool {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|commands| commands.send(command).is_ok())
    }

    /// The item the device has reached, if any.
    pub fn current(&self) -> Option<T> {
        self.current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The device that is open, and at what rate and shape.
    pub fn output(&self) -> Option<Opened> {
        self.output
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether the listener waits for the source of the current track.
    pub fn waiting(&self) -> bool {
        self.waiting.load(Ordering::Relaxed)
    }

    pub fn position_ms(&self) -> u64 {
        self.position_ms.load(Ordering::Relaxed)
    }
}

impl<T> Engine<T> {
    /// Carries out the commands already sent, stops playback and waits for the thread. Closing twice is fine.
    pub fn close(&self) {
        drop(
            self.commands
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

impl<T> Drop for Engine<T> {
    fn drop(&mut self) {
        self.close();
    }
}
