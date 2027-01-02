//! How much of each track was heard, for the listening history.

use std::time::{Duration, SystemTime};

use rove_audio::EntryId;

/// Why a track is no longer the one being heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The device took its last sample.
    AtEnd,
    /// Next was asked for, or other music.
    MovedOn,
    /// Stop, a step back, a fault or the end of the program.
    Stopped,
}

/// One track as it was heard, from its first sample until another followed. Pausing, seeking, going back to its start
/// and changing the device do not end it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listen<T> {
    pub item: T,
    /// When the device took its first sample.
    pub started: SystemTime,
    /// The sound that the device took, without pauses and without what a seek passed over.
    pub heard: Duration,
    pub ended: Ended,
}

struct Current<T> {
    entry: EntryId,
    item: T,
    started: SystemTime,
    heard: Duration,
}

/// Follows the track being heard. At most one at a time.
pub(crate) struct Listening<T> {
    now: Box<dyn Fn() -> SystemTime + Send>,
    current: Option<Current<T>>,
    finished: Vec<Listen<T>>,
}

impl<T> Listening<T> {
    pub fn new(now: Box<dyn Fn() -> SystemTime + Send>) -> Self {
        Self {
            now,
            current: None,
            finished: Vec::new(),
        }
    }

    /// The device has taken sound of this entry. It goes on with the current listen if that is of the same entry.
    pub fn reached(&mut self, entry: EntryId, item: impl FnOnce() -> Option<T>) {
        if self.entry() == Some(entry) {
            return;
        }
        self.end(Ended::Stopped);
        self.current = item().map(|item| Current {
            entry,
            item,
            started: (self.now)(),
            heard: Duration::ZERO,
        });
    }

    pub fn heard(&mut self, frames: u64, rate_hz: u32) {
        if let Some(current) = &mut self.current {
            let nanos = u128::from(frames) * 1_000_000_000 / u128::from(rate_hz.max(1));
            current.heard += Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX));
        }
    }

    pub fn end(&mut self, ended: Ended) {
        if let Some(current) = self.current.take() {
            self.finished.push(Listen {
                item: current.item,
                started: current.started,
                heard: current.heard,
                ended,
            });
        }
    }

    pub fn entry(&self) -> Option<EntryId> {
        self.current.as_ref().map(|current| current.entry)
    }

    pub fn take(&mut self) -> Vec<Listen<T>> {
        std::mem::take(&mut self.finished)
    }
}
