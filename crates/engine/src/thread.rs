//! Runs a [`Player`] on its own thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use rove_audio::OutputBackend;

use crate::{Command, Event, Open, Player};

/// How long the thread sleeps between steps. The ring holds half a second.
const STEP: Duration = Duration::from_millis(10);

/// A handle to the playback thread. Dropping it stops playback.
pub struct Engine<T> {
    commands: Option<Sender<Command<T>>>,
    position_ms: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> Engine<T> {
    /// Starts the thread. Events arrive on the receiver.
    pub fn start(
        backend: Box<dyn OutputBackend>,
        opener: Box<dyn Open<T>>,
    ) -> std::io::Result<(Self, Receiver<Event>)> {
        let (commands, inbox) = channel::<Command<T>>();
        let (outbox, events) = channel();
        let position_ms = Arc::new(AtomicU64::new(0));
        let position = Arc::clone(&position_ms);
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
                    for event in player.take_events() {
                        // Nobody listening is not a reason to stop the music.
                        let _ = outbox.send(event);
                    }
                }
            })?;
        let engine = Self {
            commands: Some(commands),
            position_ms,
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
