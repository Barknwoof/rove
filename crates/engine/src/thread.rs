//! Runs a [`Player`] on its own thread.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use rove_audio::{Entry, EntryId, Granted, OutputBackend, PcmFormat, Queue};

use crate::{Command, Event, Listen, Open, Player};

/// The shape a device was opened in, and what it says about itself.
type Opened = (PcmFormat, Option<Granted>);

/// How long the thread sleeps between steps. The ring holds half a second.
const STEP: Duration = Duration::from_millis(10);

/// The queue as it was at one moment.
#[derive(Clone, Debug)]
pub struct QueueState<T> {
    /// Another number whenever the entries or their order are others.
    pub revision: u64,
    /// In the order the user built.
    pub entries: Vec<Entry<T>>,
    /// Indexes into `entries`, in the order they play.
    pub order: Vec<u32>,
}

impl<T> Default for QueueState<T> {
    fn default() -> Self {
        Self {
            revision: 0,
            entries: Vec::new(),
            order: Vec::new(),
        }
    }
}

impl<T: Clone> QueueState<T> {
    fn of(queue: &Queue<T>) -> Self {
        let entries = queue.entries().to_vec();
        let places: HashMap<EntryId, u32> = (0..)
            .zip(&entries)
            .map(|(at, entry)| (entry.id, at))
            .collect();
        let order = queue
            .order()
            .iter()
            .filter_map(|id| places.get(id).copied());
        Self {
            revision: queue.revision(),
            order: order.collect(),
            entries,
        }
    }
}

/// Stands for no current entry.
const NOWHERE: usize = usize::MAX;

/// A handle to the playback thread. Dropping it stops playback.
pub struct Engine<T> {
    /// `None` after closing. Dropping the sender is the stop signal.
    commands: Mutex<Option<Sender<Command<T>>>>,
    position_ms: Arc<AtomicU64>,
    current: Arc<Mutex<Option<T>>>,
    output: Arc<Mutex<Option<Opened>>>,
    waiting: Arc<AtomicBool>,
    queue: Arc<Mutex<Arc<QueueState<T>>>>,
    /// Where in the playing order the current entry is.
    place: Arc<AtomicUsize>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

/// What the playback thread tells. Both end when the engine is closed.
pub struct Told<T> {
    pub events: Receiver<Event>,
    /// Each track that was heard, once it no longer is.
    pub listens: Receiver<Listen<T>>,
}

impl<T: Clone + Send + Sync + 'static> Engine<T> {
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
        let queue = Arc::new(Mutex::new(Arc::new(QueueState::default())));
        let listed = Arc::clone(&queue);
        let place = Arc::new(AtomicUsize::new(NOWHERE));
        let placed = Arc::clone(&place);
        let thread = std::thread::Builder::new()
            .name("rove-playback".to_owned())
            .spawn(move || {
                // Made here, because the device's stream must stay on one thread.
                let mut player = Player::new(backend, opener).with_clock(now);
                let mut revision = 0;
                loop {
                    match inbox.recv_timeout(STEP) {
                        Ok(command) => player.handle(command),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    player.tick();
                    position.store(player.position_ms().unwrap_or(0), Ordering::Relaxed);
                    let waiting = player.waiting();
                    let waiting_changed = waits.swap(waiting, Ordering::Relaxed) != waiting;
                    let queue_changed = player.queue().revision() != revision;
                    if queue_changed {
                        revision = player.queue().revision();
                        *listed.lock().unwrap_or_else(PoisonError::into_inner) =
                            Arc::new(QueueState::of(player.queue()));
                    }
                    let current = player.queue().current_place().unwrap_or(NOWHERE);
                    placed.store(current, Ordering::Relaxed);
                    *opened.lock().unwrap_or_else(PoisonError::into_inner) = player.output();
                    if queue_changed {
                        let _ = outbox.send(Event::QueueChanged);
                    }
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
                    if waiting_changed {
                        let _ = outbox.send(Event::Waiting(waiting));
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
            queue,
            place,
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

    /// The queue after the last command that was carried out. Cheap if `T` is cheap to clone.
    pub fn queue(&self) -> Arc<QueueState<T>> {
        Arc::clone(&self.queue.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Where in the playing order of [`queue`](Self::queue) the current entry is. It stays when the queue has ended.
    pub fn place(&self) -> Option<usize> {
        Some(self.place.load(Ordering::Relaxed)).filter(|place| *place != NOWHERE)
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
