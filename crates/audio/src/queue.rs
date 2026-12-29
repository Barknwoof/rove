//! The play queue: its order, repeat and shuffle. It holds no audio and does no input or output.
//!
//! Each entry keeps its place in two orders: the one the user built, and the one being played. Turning shuffle off
//! goes back to the first without losing the current track.

use std::collections::HashMap;

/// Names one entry. The same track can be in the queue twice, so tracks cannot name entries.
pub type EntryId = u64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry<T> {
    pub id: EntryId,
    pub item: T,
}

#[derive(Debug)]
pub struct Queue<T> {
    /// In the order the user built.
    entries: Vec<Entry<T>>,
    /// The same entries in the order they play.
    order: Vec<EntryId>,
    /// Index into `order`.
    current: Option<usize>,
    repeat: Repeat,
    /// The seed of the shuffle in force, so that it can be stored and repeated.
    shuffle: Option<u64>,
    last_id: EntryId,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            order: Vec::new(),
            current: None,
            repeat: Repeat::Off,
            shuffle: None,
            last_id: 0,
        }
    }
}

impl<T> Queue<T> {
    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
    }

    pub fn shuffle_seed(&self) -> Option<u64> {
        self.shuffle
    }

    pub fn current(&self) -> Option<&Entry<T>> {
        self.current.and_then(|at| self.entry(self.order[at]))
    }

    /// The entries in the order they play.
    pub fn playing_order(&self) -> impl Iterator<Item = &Entry<T>> {
        // Looked up once, so that listing a long queue does not search it once for every row.
        let by_id: HashMap<EntryId, &Entry<T>> =
            self.entries.iter().map(|entry| (entry.id, entry)).collect();
        self.order
            .iter()
            .filter_map(move |id| by_id.get(id).copied())
    }

    fn entry(&self, id: EntryId) -> Option<&Entry<T>> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    fn make(&mut self, items: impl IntoIterator<Item = T>) -> Vec<Entry<T>> {
        items
            .into_iter()
            .map(|item| {
                self.last_id += 1;
                let id = self.last_id;
                Entry { id, item }
            })
            .collect()
    }

    /// Replaces the queue, with the track at `start` current. A shuffle in force applies to the new queue.
    pub fn replace(&mut self, items: impl IntoIterator<Item = T>, start: usize) {
        self.entries = self.make(items);
        self.order = self.entries.iter().map(|entry| entry.id).collect();
        self.current = (!self.order.is_empty()).then(|| start.min(self.order.len() - 1));
        if let Some(seed) = self.shuffle {
            self.shuffle_with(seed);
        }
    }

    /// Adds right after the current track, in both orders.
    pub fn add_next(&mut self, items: impl IntoIterator<Item = T>) {
        let entries = self.make(items);
        let (after_original, after_playing) = match self.current {
            Some(at) => {
                let id = self.order[at];
                let original = self.entries.iter().position(|entry| entry.id == id);
                (
                    original.map_or(self.entries.len(), |found| found + 1),
                    at + 1,
                )
            }
            None => (0, 0),
        };
        let ids: Vec<EntryId> = entries.iter().map(|entry| entry.id).collect();
        self.entries.splice(after_original..after_original, entries);
        self.order.splice(after_playing..after_playing, ids);
        if self.current.is_none() && !self.order.is_empty() {
            self.current = Some(0);
        }
    }

    /// Adds at the end of both orders.
    pub fn add_last(&mut self, items: impl IntoIterator<Item = T>) {
        let entries = self.make(items);
        self.order.extend(entries.iter().map(|entry| entry.id));
        self.entries.extend(entries);
        if self.current.is_none() && !self.order.is_empty() {
            self.current = Some(0);
        }
    }

    /// Removes an entry. If it was current, the one that would have followed it is current now.
    pub fn remove(&mut self, id: EntryId) -> bool {
        let Some(at) = self.order.iter().position(|other| *other == id) else {
            return false;
        };
        self.order.remove(at);
        self.entries.retain(|entry| entry.id != id);
        self.current = match self.current {
            Some(current) if current > at => Some(current - 1),
            Some(current) if current >= self.order.len() => self.order.len().checked_sub(1),
            current => current,
        };
        true
    }

    /// Makes an entry current, for a tap in the queue.
    pub fn jump(&mut self, id: EntryId) -> bool {
        let found = self.order.iter().position(|other| *other == id);
        if found.is_some() {
            self.current = found;
        }
        found.is_some()
    }

    /// The position that follows when a track ends by itself. Repeat one stays put.
    fn following(&self) -> Option<usize> {
        let at = self.current?;
        match self.repeat {
            Repeat::One => Some(at),
            Repeat::All => Some((at + 1) % self.order.len()),
            Repeat::Off => (at + 1 < self.order.len()).then_some(at + 1),
        }
    }

    /// What will play when the current track ends, to prepare the gapless join.
    pub fn upcoming(&self) -> Option<&Entry<T>> {
        self.following().and_then(|at| self.entry(self.order[at]))
    }

    /// What plays after the given entry, with repeat applied. For preparing further ahead than the current track.
    pub fn after(&self, id: EntryId) -> Option<&Entry<T>> {
        let at = self.order.iter().position(|other| *other == id)?;
        let next = match self.repeat {
            Repeat::One => at,
            Repeat::All => (at + 1) % self.order.len(),
            Repeat::Off if at + 1 < self.order.len() => at + 1,
            Repeat::Off => return None,
        };
        self.entry(self.order[next])
    }

    pub fn get(&self, id: EntryId) -> Option<&Entry<T>> {
        self.entry(id)
    }

    /// The current track ended by itself. `None` at the end of the queue, which stays on its last track.
    pub fn advance(&mut self) -> Option<&Entry<T>> {
        let next = self.following()?;
        self.current = Some(next);
        self.current()
    }

    /// The user asked for the next track, so repeat one does not hold them.
    pub fn skip_forward(&mut self) -> Option<&Entry<T>> {
        let at = self.current?;
        let next = if at + 1 < self.order.len() {
            at + 1
        } else if self.repeat == Repeat::Off {
            return None;
        } else {
            0
        };
        self.current = Some(next);
        self.current()
    }

    /// The user asked for the previous track. At the start of the queue without repeat this is the first one.
    pub fn skip_back(&mut self) -> Option<&Entry<T>> {
        let at = self.current?;
        let previous = match at.checked_sub(1) {
            Some(previous) => previous,
            None if self.repeat == Repeat::Off => 0,
            None => self.order.len() - 1,
        };
        self.current = Some(previous);
        self.current()
    }

    /// Shuffles with a seed, or with `None` goes back to the user's order. The current track goes on playing.
    pub fn set_shuffle(&mut self, seed: Option<u64>) {
        self.shuffle = seed;
        match seed {
            Some(seed) => self.shuffle_with(seed),
            None => {
                let current = self.current.map(|at| self.order[at]);
                self.order = self.entries.iter().map(|entry| entry.id).collect();
                self.current =
                    current.and_then(|id| self.order.iter().position(|other| *other == id));
            }
        }
    }

    /// Puts the current track first and the rest in an order that only the seed decides.
    fn shuffle_with(&mut self, seed: u64) {
        let current = self.current.map(|at| self.order[at]);
        self.order = self.entries.iter().map(|entry| entry.id).collect();
        let mut fixed = 0;
        if let Some(found) = current.and_then(|id| self.order.iter().position(|other| *other == id))
        {
            self.order.swap(0, found);
            self.current = Some(0);
            fixed = 1;
        }
        let mut state = seed;
        for last in (fixed + 1..self.order.len()).rev() {
            let pick = fixed + (random(&mut state) % (last - fixed + 1) as u64) as usize;
            self.order.swap(last, pick);
        }
    }
}

/// SplitMix64: small, and the same on every system, so a stored seed gives the same order again.
fn random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut value = *state;
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}
