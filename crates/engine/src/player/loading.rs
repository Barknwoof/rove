//! Tracks that take a while to open, because they come from a server.
//!
//! Each is opened on a thread of its own, one at a time, while the player goes on. What the player shares with it is the
//! [`Buffer`], which also ends the thread's waiting when the track is no longer wanted.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use rove_audio::{DecodeError, Decoder, EntryId, Sequence};

use super::{Mark, Player};
use crate::command::Event;
use crate::listen::Ended;
use crate::remote::{Buffer, RemoteSource, is_source_trouble};

/// How long to leave a source alone that could not give the next track, unless that track is due earlier.
const RETRY: Duration = Duration::from_secs(10);

/// A track ready to play, the place it starts from, and what has arrived of it if it comes from a server.
pub(super) struct Opened {
    pub decoder: Decoder,
    pub start_ms: u64,
    pub buffer: Option<Buffer>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    /// The track to be heard now.
    Current,
    /// The one after it. If it cannot be played, this many others may still be tried.
    Next { left: usize },
}

pub(super) struct Loading {
    id: EntryId,
    job: Job,
    position_ms: u64,
    buffer: Buffer,
    done: Receiver<Result<(Decoder, u64), DecodeError>>,
    used: bool,
}

impl Drop for Loading {
    fn drop(&mut self) {
        if !self.used {
            self.buffer.close();
        }
    }
}

enum Work {
    Open(RemoteSource),
    Seek(Decoder),
}

/// Goes to a place in milliseconds and returns the one it reached.
pub(super) fn place(decoder: &mut Decoder, position_ms: u64) -> Result<u64, DecodeError> {
    let rate = u64::from(decoder.info().sample_rate_hz);
    let mut frame = position_ms.saturating_mul(rate) / 1000;
    if let Some(frames) = decoder.info().frames {
        frame = frame.min(frames.saturating_sub(1));
    }
    if frame > 0 || decoder.position() > 0 {
        decoder.seek(frame)?;
    }
    Ok(frame * 1000 / rate)
}

fn load(work: Work, position_ms: u64) -> Result<(Decoder, u64), DecodeError> {
    let mut decoder = match work {
        Work::Open(source) => {
            source
                .connect()
                .map_err(|error| DecodeError::Read(error.kind()))?;
            Decoder::open(Box::new(source))?
        }
        Work::Seek(decoder) => decoder,
    };
    let start_ms = place(&mut decoder, position_ms)?;
    Ok((decoder, start_ms))
}

impl Loading {
    fn start(id: EntryId, job: Job, work: Work, buffer: Buffer, position_ms: u64) -> Self {
        let (sender, done) = channel();
        let asked = buffer.clone();
        // If there is no thread, or it panics, the sender is dropped, which `check` reports.
        let _ = std::thread::Builder::new()
            .name("rove-loader".to_owned())
            .spawn(move || {
                // A fault of the source can look like a fault of the file to the decoder.
                let loaded = load(work, position_ms)
                    .map_err(|error| asked.trouble().map_or(error, DecodeError::Read));
                let _ = sender.send(loaded);
            });
        Self {
            id,
            job,
            position_ms,
            buffer,
            done,
            used: false,
        }
    }
}

impl<T: Clone + Send> Player<T> {
    /// Whether the listener waits for a source.
    pub fn waiting(&self) -> bool {
        self.starved
            || self
                .loading
                .as_ref()
                .is_some_and(|loading| loading.job == Job::Current || self.sequence.is_none())
    }

    pub(super) fn loading_current(&self) -> bool {
        (self.loading.as_ref()).is_some_and(|loading| loading.job == Job::Current)
    }

    /// The prepared track is now the one being decoded.
    pub(super) fn go_on_with(&mut self, id: EntryId) {
        self.silent += 1;
        if self.silent > self.queue.len() {
            // With repeat it would go round for ever without a sound.
            self.sequence = None;
            return;
        }
        self.buffer = self.next_buffer.take();
        self.decoding = Some(id);
        self.mark(id, 0);
        self.wanted = None;
        self.prepare_next();
    }

    /// Opens the track after the one being decoded, so that the join has no gap. An entry that cannot be opened is
    /// reported and the one after it is tried, at most once round the queue.
    pub(super) fn prepare_next(&mut self) {
        let Some(decoding) = self.decoding else {
            return;
        };
        let wanted = self.queue.after(decoding).map(|entry| entry.id);
        if self.switching.is_some() || (wanted == self.wanted && !self.postponed) {
            return;
        }
        self.postponed = (self.buffer.as_ref()).is_some_and(|buffer| !buffer.settled());
        self.prepared = None;
        self.next_buffer = None;
        self.loading = None;
        self.retry_at = None;
        if let Some(sequence) = &mut self.sequence {
            sequence.queue(None);
        }
        self.wanted = wanted;
        if !self.postponed {
            self.open_next(wanted, self.queue.len());
        }
    }

    fn remote(&mut self, id: EntryId) -> Option<RemoteSource> {
        let entry = self.queue.get(id)?;
        self.opener.remote(&entry.item)
    }

    /// Starts to load the current entry if it comes from a server. `same` is its decoder if it is already playing.
    pub(super) fn load_current(
        &mut self,
        id: EntryId,
        position_ms: u64,
        same: Option<(Decoder, Buffer)>,
    ) -> bool {
        let (work, buffer) = match same {
            Some((decoder, buffer)) => (Work::Seek(decoder), buffer),
            None => match self.remote(id) {
                Some(source) => {
                    let buffer = source.buffer();
                    (Work::Open(source), buffer)
                }
                None => return false,
            },
        };
        self.decoding = None;
        // So that the place is known meanwhile.
        self.marks.push_back(Mark {
            at: self.output.as_ref().map_or(0, |output| output.feed.pushed),
            entry: id,
            start_ms: position_ms,
            announced: false,
        });
        self.events.push(Event::Loading(id));
        self.loading = Some(Loading::start(id, Job::Current, work, buffer, position_ms));
        true
    }

    /// Opens this entry to follow the one being decoded, or the first after it that can be opened. What cannot is
    /// reported.
    pub(super) fn open_next(&mut self, mut next: Option<EntryId>, mut left: usize) {
        self.retry_at = None;
        while let Some(id) = next
            && left > 0
        {
            left -= 1;
            if let Some(source) = self.remote(id) {
                let buffer = source.buffer();
                let job = Job::Next { left };
                self.loading = Some(Loading::start(id, job, Work::Open(source), buffer, 0));
                return;
            }
            match self.open(id) {
                Ok(decoder) => {
                    self.found_next(id, decoder, None);
                    return;
                }
                Err(error) => {
                    self.events.push(Event::Failed(id, error));
                    next = self.other_after(id);
                }
            }
        }
    }

    /// With repeat one there is no other entry to go on to.
    fn other_after(&self, id: EntryId) -> Option<EntryId> {
        let after = self.queue.after(id).map(|entry| entry.id);
        after.filter(|after| *after != id)
    }

    fn found_next(&mut self, id: EntryId, decoder: Decoder, buffer: Option<Buffer>) {
        self.prepared = Some(id);
        self.next_buffer = buffer;
        if let Some(sequence) = &mut self.sequence {
            sequence.queue(Some(decoder));
        } else {
            // The track before ended meanwhile.
            let info = decoder.info();
            self.sequence = Some(Sequence::new(decoder));
            self.change_format(info);
        }
    }

    /// Takes up what has been loaded since the last look.
    pub(super) fn check_loading(&mut self) {
        if self.postponed && self.buffer.as_ref().is_none_or(Buffer::settled) {
            self.prepare_next();
        }
        if self.retry_at.is_some_and(|at| at <= Instant::now()) {
            self.open_next(self.wanted, self.queue.len());
        }
        let result = match &self.loading {
            None => return,
            Some(loading) => match loading.done.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err(DecodeError::Corrupt),
            },
        };
        let Some(mut loading) = self.loading.take() else {
            return;
        };
        loading.used = result.is_ok();
        let (id, buffer) = (loading.id, loading.buffer.clone());
        match (loading.job, result) {
            (Job::Current, result) => {
                self.marks.clear();
                let opened = result.map(|(decoder, start_ms)| Opened {
                    decoder,
                    start_ms,
                    buffer: Some(buffer),
                });
                if let Err(error) = &opened
                    && self.loses_source(error)
                {
                    self.lose_source(id, loading.position_ms, *error);
                } else if self.start_current(id, opened) {
                    self.play_current(0);
                }
            }
            (Job::Next { .. }, Ok((decoder, _))) => self.found_next(id, decoder, Some(buffer)),
            (Job::Next { .. }, Err(error)) if self.loses_source(&error) => {
                if self.sequence.is_none() {
                    self.lose_source(id, 0, error);
                } else {
                    // It may be back before the track is due.
                    self.retry_at = Some(Instant::now() + RETRY);
                }
            }
            (Job::Next { left }, Err(error)) => {
                self.events.push(Event::Failed(id, error));
                let next = self.other_after(id);
                self.open_next(next, left);
            }
        }
    }

    /// The track being decoded has ended and no other is ready. Goes for the next one at once if that was put off.
    pub(super) fn next_is_due(&mut self) {
        if self.prepared.is_none()
            && self.loading.is_none()
            && (self.postponed || self.retry_at.is_some())
            && let Some(decoding) = self.decoding
        {
            self.postponed = false;
            self.wanted = self.queue.after(decoding).map(|entry| entry.id);
            self.open_next(self.wanted, self.queue.len());
        }
    }

    pub(super) fn loses_source(&self, error: &DecodeError) -> bool {
        matches!(error, DecodeError::Read(kind) if is_source_trouble(*kind))
    }

    /// Pauses at this place, because the source does not answer and would not for the next track either. Resume tries
    /// again.
    pub(super) fn lose_source(&mut self, id: EntryId, position_ms: u64, error: DecodeError) {
        if self.listening.entry().is_some_and(|heard| heard != id) {
            self.listening.end(Ended::AtEnd);
        }
        self.hold(id, position_ms);
        self.events.push(Event::SourceLost(id, error));
    }
}
