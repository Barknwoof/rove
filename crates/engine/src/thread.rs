//! Runs a [`Player`] on its own thread.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use rove_audio::{Granted, OutputBackend, PcmFormat};

use crate::{Command, Event, Open, Player};

/// How long the thread sleeps between steps. The ring holds half a second.
/// The shape a device was opened in, and what it says about itself.
type Opened = (PcmFormat, Option<Granted>);

const STEP: Duration = Duration::from_millis(10);

/// A handle to the playback thread. Dropping it stops playback.
pub struct Engine<T> {
    commands: Option<Sender<Command<T>>>,
    position_ms: Arc<AtomicU64>,
    current: Arc<Mutex<Option<T>>>,
    output: Arc<Mutex<Option<Opened>>>,
    thread: Option<JoinHandle<()>>,
}

impl<T: Clone + Send + 'static> Engine<T> {
    /// Starts the thread. Events arrive on the receiver.
    pub fn start(
        backend: Box<dyn OutputBackend>,
        opener: Box<dyn Open<T>>,
    ) -> std::io::Result<(Self, Receiver<Event>)> {
        let (commands, inbox) = channel::<Command<T>>();
        let (outbox, events) = channel();
        let position_ms = Arc::new(AtomicU64::new(0));
        let position = Arc::clone(&position_ms);
        let current = Arc::new(Mutex::new(None));
        let audible = Arc::clone(&current);
        let output = Arc::new(Mutex::new(None));
        let opened = Arc::clone(&output);
        let thread = std::thread::Builder::new()
            .name("rove-playback".to_owned())
            .spawn(move || {
                // Made here, because the device's stream must stay on one thread.
                let mut player = Player::new(backend, opener);
                loop {
                    match inbox.recv_timeout(STEP) {
                        Ok(command) => player.handle(command),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    player.tick();
                    position.store(player.position_ms().unwrap_or(0), Ordering::Relaxed);
                    *opened.lock().unwrap_or_else(PoisonError::into_inner) = player.output();
                    for event in player.take_events() {
                        // Before the event goes out, so that whoever hears of it can ask what it was about.
                        match event {
                            Event::Started(entry) | Event::Loaded(entry) => {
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
                }
            })?;
        let engine = Self {
            commands: Some(commands),
            position_ms,
            current,
            output,
            thread: Some(thread),
        };
        Ok((engine, events))
    }

    /// Returns `false` if the playback thread has stopped.
    pub fn send(&self, command: Command<T>) -> bool {
        self.commands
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

    pub fn position_ms(&self) -> u64 {
        self.position_ms.load(Ordering::Relaxed)
    }
}

impl<T> Drop for Engine<T> {
    fn drop(&mut self) {
        self.commands = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
