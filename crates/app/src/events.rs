//! One ordered event stream to one listener.
//!
//! Library changes are merged, so that a scan which commits hundreds of times a second does not
//! flood the client. Events say what changed; the client then reads what it shows.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, ThreadId};
use std::time::Duration;

use rove_platform::Clock;
use rove_types::RoveError;

use crate::operations::OpId;
use crate::{internal, lock};

/// The shortest time between two [`Event::Library`], which allows 10 per second.
pub const LIBRARY_EVENT_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Lists moved. Pages of the affected views answer `Stale` until read with the new version.
    Library(LibraryChange),
    /// A source was added, removed or edited.
    SourcesChanged,
    ConfigChanged,
    OperationFinished {
        op: OpId,
        outcome: OperationOutcome,
    },
}

/// Which kinds of item changed since the last such event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LibraryChange {
    pub tracks: bool,
    pub albums: bool,
    pub artists: bool,
    pub playlists: bool,
}

impl LibraryChange {
    fn merge(&mut self, other: Self) {
        self.tracks |= other.tracks;
        self.albums |= other.albums;
        self.artists |= other.artists;
        self.playlists |= other.playlists;
    }

    pub fn is_empty(self) -> bool {
        self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationOutcome {
    Completed,
    Cancelled,
    Failed,
}

/// Receives events on a thread of its own, one at a time and in order.
///
/// It must not wait for a thread that is closing the session.
pub trait EventListener: Send + Sync {
    fn on_event(&self, event: Event);
}

#[derive(Debug, PartialEq, Eq)]
enum Next {
    Deliver(Event),
    /// Only a library change is left, and it is too early for it.
    Wait(Duration),
    Idle,
}

/// The order and timing of events, without threads.
///
/// Events keep their order. The one exception is a library change held back by the rate limit,
/// which can come later than events that followed it, never earlier.
#[derive(Default)]
struct EventQueue {
    ready: VecDeque<(u64, Event)>,
    /// Merged changes and the place of the first of them.
    library: Option<(u64, LibraryChange)>,
    last_library: Option<Duration>,
    next_place: u64,
}

impl EventQueue {
    fn push(&mut self, event: Event) {
        let place = self.next_place;
        self.next_place += 1;
        match event {
            Event::Library(change) if change.is_empty() => {}
            Event::Library(change) => {
                let (_, merged) = self
                    .library
                    .get_or_insert((place, LibraryChange::default()));
                merged.merge(change);
            }
            other => self.ready.push_back((place, other)),
        }
    }

    /// `flush` ignores the rate limit.
    fn next(&mut self, now: Duration, flush: bool) -> Next {
        let wait = match self.last_library {
            Some(last) if !flush => LIBRARY_EVENT_INTERVAL.saturating_sub(now.saturating_sub(last)),
            _ => Duration::ZERO,
        };
        if let Some((place, change)) = self.library {
            let is_first = self.ready.front().is_none_or(|(other, _)| place < *other);
            if wait.is_zero() && is_first {
                self.library = None;
                self.last_library = Some(now);
                return Next::Deliver(Event::Library(change));
            }
        }
        match self.ready.pop_front() {
            Some((_, event)) => Next::Deliver(event),
            None if self.library.is_some() => Next::Wait(wait),
            None => Next::Idle,
        }
    }

    fn clear(&mut self) {
        self.ready.clear();
        self.library = None;
    }
}

#[derive(Default)]
struct State {
    queue: EventQueue,
    listener: Option<Arc<dyn EventListener>>,
    stopping: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    clock: Arc<dyn Clock>,
}

pub(crate) struct Events {
    shared: Arc<Shared>,
    thread: ThreadId,
    /// Disconnects when the thread has ended.
    ended: Mutex<Receiver<()>>,
}

impl Events {
    pub(crate) fn start(clock: Arc<dyn Clock>) -> Result<Self, RoveError> {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            changed: Condvar::new(),
            clock,
        });
        let (alive, ended) = channel::<()>();
        let worker = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("rove-events".to_owned())
            .spawn(move || {
                let _alive = alive;
                deliver(&worker);
            })
            .map_err(|_| internal("the event thread could not be started"))?;
        Ok(Self {
            shared,
            thread: thread.thread().id(),
            ended: Mutex::new(ended),
        })
    }

    pub(crate) fn set_listener(&self, listener: Option<Arc<dyn EventListener>>) {
        let old = {
            let mut state = lock(&self.shared.state);
            state.queue.clear();
            std::mem::replace(&mut state.listener, listener)
        };
        // Outside the lock, because dropping a client's object runs its code.
        drop(old);
    }

    /// Without a listener the event is dropped.
    pub(crate) fn send(&self, event: Event) {
        let mut state = lock(&self.shared.state);
        if state.listener.is_some() && !state.stopping {
            state.queue.push(event);
            self.shared.changed.notify_one();
        }
    }

    /// Delivers what is queued and ends the thread. Returns false if the listener does not return
    /// in time. When called by the listener itself, the thread ends after that call.
    pub(crate) fn stop(&self, limit: Duration) -> bool {
        lock(&self.shared.state).stopping = true;
        self.shared.changed.notify_one();
        if thread::current().id() == self.thread {
            return true;
        }
        lock(&self.ended).recv_timeout(limit) != Err(RecvTimeoutError::Timeout)
    }
}

fn deliver(shared: &Shared) {
    let mut state = lock(&shared.state);
    loop {
        let stopping = state.stopping;
        let next = state.queue.next(shared.clock.monotonic(), stopping);
        state = match next {
            Next::Deliver(event) => {
                let listener = state.listener.clone();
                drop(state);
                if let Some(listener) = listener {
                    // A client's fault must not end the stream.
                    let call = catch_unwind(AssertUnwindSafe(move || listener.on_event(event)));
                    if call.is_err() {
                        tracing::error!("the event listener failed");
                    }
                }
                lock(&shared.state)
            }
            Next::Idle if stopping => {
                let listener = state.listener.take();
                drop(state);
                drop(listener);
                return;
            }
            Next::Idle => shared
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner),
            // Ask the clock again afterwards: it need not run at the speed of the condition variable.
            Next::Wait(time) => {
                shared
                    .changed
                    .wait_timeout(state, time.max(Duration::from_millis(1)))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACKS: LibraryChange = LibraryChange {
        tracks: true,
        albums: false,
        artists: false,
        playlists: false,
    };
    const ALBUMS: LibraryChange = LibraryChange {
        tracks: false,
        albums: true,
        artists: false,
        playlists: false,
    };

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn library_changes_are_merged_to_ten_a_second() {
        let mut queue = EventQueue::default();
        let mut delivered = 0;
        // One second with a change every millisecond.
        for now in 0..1000 {
            queue.push(Event::Library(TRACKS));
            while let Next::Deliver(_) = queue.next(ms(now), false) {
                delivered += 1;
            }
        }
        assert_eq!(delivered, 10);

        queue.push(Event::Library(ALBUMS));
        assert_eq!(queue.next(ms(999), false), Next::Wait(ms(1)));
        let both = LibraryChange {
            tracks: true,
            ..ALBUMS
        };
        let event = Next::Deliver(Event::Library(both));
        assert_eq!(queue.next(ms(1000), false), event);
        assert_eq!(queue.next(ms(1000), false), Next::Idle);
    }

    #[test]
    fn order_holds_except_for_a_change_that_must_wait() {
        let mut queue = EventQueue::default();
        queue.push(Event::ConfigChanged);
        queue.push(Event::Library(TRACKS));
        queue.push(Event::SourcesChanged);
        let mut next = |now| queue.next(ms(now), false);
        assert_eq!(next(0), Next::Deliver(Event::ConfigChanged));
        assert_eq!(next(0), Next::Deliver(Event::Library(TRACKS)));
        assert_eq!(next(0), Next::Deliver(Event::SourcesChanged));

        queue.push(Event::Library(ALBUMS));
        queue.push(Event::ConfigChanged);
        let mut next = |now| queue.next(ms(now), false);
        assert_eq!(next(40), Next::Deliver(Event::ConfigChanged));
        assert_eq!(next(40), Next::Wait(ms(60)));
        assert_eq!(next(100), Next::Deliver(Event::Library(ALBUMS)));
    }

    #[test]
    fn flushing_ignores_the_limit_and_empty_changes_are_nothing() {
        let mut queue = EventQueue::default();
        queue.push(Event::Library(LibraryChange::default()));
        assert_eq!(queue.next(ms(0), false), Next::Idle);
        queue.push(Event::Library(TRACKS));
        assert_eq!(
            queue.next(ms(0), false),
            Next::Deliver(Event::Library(TRACKS))
        );
        queue.push(Event::Library(TRACKS));
        assert_eq!(
            queue.next(ms(0), true),
            Next::Deliver(Event::Library(TRACKS))
        );
    }
}
