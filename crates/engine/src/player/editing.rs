//! Changing the queue while it plays.

use rove_audio::EntryId;

use super::Player;
use crate::command::Event;
use crate::listen::Ended;

impl<T: Clone + Send> Player<T> {
    pub(super) fn remove(&mut self, entry: EntryId) {
        let current = self.queue.current().is_some_and(|now| now.id == entry);
        let last = self.queue.current_place().map(|at| at + 1) == Some(self.queue.len());
        if !self.queue.remove(entry) {
            return;
        }
        // Nothing is played or held when the queue has ended.
        let idle = self.marks.is_empty() && self.loading.is_none();
        if !current {
            self.follow_queue();
        } else if !idle {
            self.listening.end(Ended::MovedOn);
            if last {
                self.stop();
                self.events.push(Event::Stopped);
            } else {
                self.play_current(0);
            }
        }
    }

    /// Prepares what comes next after the queue was changed. Decoding can have gone on to an entry that no longer
    /// follows, and then the current one is taken up again where it is.
    pub(super) fn follow_queue(&mut self) {
        let current = self.queue.current().map(|entry| entry.id);
        let after = current
            .and_then(|id| self.queue.after(id))
            .map(|entry| entry.id);
        if self.decoding.is_some() && self.decoding != current && self.decoding != after {
            let position = self.position_ms().unwrap_or(0);
            self.play_current(position);
        } else {
            self.prepare_next();
        }
    }
}
