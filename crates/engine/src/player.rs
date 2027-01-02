//! The playback state machine. It moves only when [`Player::handle`] or [`Player::tick`] is called.

mod device;
mod loading;

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Instant, SystemTime};

use rove_audio::{
    DecodeError, Decoder, EntryId, Granted, MediaSource, OutputBackend, OutputError, PcmFormat,
    Queue, RateChange, Resampler, Sequence, Step, StreamInfo,
};

use crate::command::{Command, Event};
use crate::listen::{Ended, Listen, Listening};
use crate::remote::{Buffer, RemoteSource};
use device::{Output, format_of};
use loading::{Loading, Opened, place};

/// Turns a queue item into the bytes to decode, for example by opening a file.
pub trait Open<T>: Send {
    /// Called on the playback thread, so it must not take long.
    fn open(&mut self, item: &T) -> std::io::Result<Box<dyn MediaSource>>;

    /// For an item that comes from a server. It is then opened while the player goes on, and `open` is not asked.
    fn remote(&mut self, _item: &T) -> Option<RemoteSource> {
        None
    }
}

impl<T, F> Open<T> for F
where
    F: FnMut(&T) -> std::io::Result<Box<dyn MediaSource>> + Send,
{
    fn open(&mut self, item: &T) -> std::io::Result<Box<dyn MediaSource>> {
        self(item)
    }
}

/// How many decoded blocks one tick passes on at most: more than the half second the device is given.
const BLOCKS_PER_TICK: u32 = 128;

/// Where in the ring a track begins.
struct Mark {
    at: u64,
    entry: EntryId,
    /// Where in the track this is.
    start_ms: u64,
    announced: bool,
}

pub struct Player<T> {
    queue: Queue<T>,
    backend: Box<dyn OutputBackend>,
    opener: Box<dyn Open<T>>,
    output: Option<Output>,
    sequence: Option<Sequence>,
    /// The entry being decoded, which can be ahead of the one being heard.
    decoding: Option<EntryId>,
    /// The entry prepared to follow it.
    prepared: Option<EntryId>,
    /// What the queue had next when that was prepared. It differs from `prepared` if an entry could not be opened.
    wanted: Option<EntryId>,
    /// What has arrived of the track being decoded and of the prepared one, for those that come from a server.
    buffer: Option<Buffer>,
    next_buffer: Option<Buffer>,
    loading: Option<Loading>,
    /// Set while the next track waits until the one being decoded is safely here.
    postponed: bool,
    /// When to ask again for a next track that its source could not give.
    retry_at: Option<Instant>,
    /// Set while the track being decoded has too little left to go on.
    starved: bool,
    /// Set while the track being decoded runs at another rate than the device.
    resampler: Option<Resampler>,
    decoded: Vec<i32>,
    /// What goes into the ring next.
    block: Vec<i32>,
    volume: Arc<AtomicU32>,
    /// How much of `block` is in the ring.
    sent: usize,
    marks: VecDeque<Mark>,
    /// Set while the ring empties before the device is reopened for another format.
    switching: Option<StreamInfo>,
    rate_change: RateChange,
    paused: bool,
    failures: usize,
    /// How many tracks in a row were begun without any sound coming out of them.
    silent: usize,
    events: Vec<Event>,
    listening: Listening<T>,
}

impl<T: Clone + Send> Player<T> {
    pub fn new(backend: Box<dyn OutputBackend>, opener: Box<dyn Open<T>>) -> Self {
        Self {
            queue: Queue::default(),
            backend,
            opener,
            output: None,
            sequence: None,
            decoding: None,
            prepared: None,
            wanted: None,
            buffer: None,
            next_buffer: None,
            loading: None,
            postponed: false,
            retry_at: None,
            starved: false,
            resampler: None,
            decoded: Vec::new(),
            block: Vec::new(),
            volume: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
            sent: 0,
            marks: VecDeque::new(),
            switching: None,
            rate_change: RateChange::default(),
            paused: false,
            failures: 0,
            silent: 0,
            events: Vec::new(),
            listening: Listening::new(Box::new(SystemTime::now)),
        }
    }

    /// Takes the start of each listen from this clock instead of the system's.
    #[must_use]
    pub fn with_clock(mut self, now: Box<dyn Fn() -> SystemTime + Send>) -> Self {
        self.listening = Listening::new(now);
        self
    }

    pub fn queue(&self) -> &Queue<T> {
        &self.queue
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// The listens that have ended since the last call, oldest first.
    pub fn take_listens(&mut self) -> Vec<Listen<T>> {
        self.listening.take()
    }

    /// Lets go of the device and ends the current listen, because the player will not be used again.
    pub fn finish(&mut self) {
        self.announce();
        self.stop();
        self.listening.end(Ended::Stopped);
    }

    /// Times the device ran out of audio.
    pub fn underruns(&self) -> u64 {
        self.output.as_ref().map_or(0, |output| {
            output.feed.counters.underruns.load(Ordering::Relaxed)
        })
    }

    /// How far into the audible track the device is.
    pub fn position_ms(&self) -> Option<u64> {
        // Without a device, the place that Resume would start from.
        let Some(output) = self.output.as_ref() else {
            return self.marks.front().map(|mark| mark.start_ms);
        };
        let consumed = output.feed.consumed();
        let mark = self
            .marks
            .iter()
            .rev()
            .find(|mark| mark.at <= consumed)
            .or_else(|| self.marks.front())?;
        let frames = consumed.saturating_sub(mark.at) / u64::from(output.format.channels);
        Some(mark.start_ms + frames * 1000 / u64::from(output.format.sample_rate_hz))
    }

    /// The device that is open, and at what rate and shape.
    pub fn output(&self) -> Option<(PcmFormat, Option<Granted>)> {
        let output = self.output.as_ref()?;
        Some((output.format, output.stream.granted()))
    }

    fn set_rate_change(&mut self, rate_change: RateChange) {
        self.rate_change = rate_change;
        // A track that is being resampled gets its own rate now, not only when the next one comes.
        if rate_change == RateChange::MatchTrack
            && self.resampler.is_some()
            && let Some(sequence) = &self.sequence
            && self.backend.takes(format_of(sequence.current().info()))
        {
            self.reopen();
        }
    }

    pub fn handle(&mut self, command: Command<T>) {
        // What was heard so far belongs to the track it came from, whatever the command does.
        self.announce();
        match command {
            Command::Play { items, start } => {
                self.listening.end(Ended::MovedOn);
                self.queue.replace(items, start);
                self.paused = false;
                self.failures = 0;
                self.play_current(0);
            }
            Command::Pause => self.pause(),
            Command::Resume => self.resume(),
            Command::Next => {
                if self.queue.skip_forward().is_some() {
                    self.listening.end(Ended::MovedOn);
                    self.play_current(0);
                }
            }
            Command::Previous => {
                if self.position_ms().is_none_or(|position| position <= 3000) {
                    self.queue.skip_back();
                }
                self.play_current(0);
            }
            Command::SeekMs(position) => self.seek(position),
            Command::Load {
                items,
                start,
                position_ms,
            } => {
                self.stop();
                self.listening.end(Ended::Stopped);
                self.queue.replace(items, start);
                self.failures = 0;
                self.paused = true;
                if let Some(entry) = self.queue.current().map(|entry| entry.id) {
                    self.marks.push_back(Mark {
                        at: 0,
                        entry,
                        start_ms: position_ms,
                        announced: true,
                    });
                    self.events.push(Event::Loaded(entry));
                }
            }
            Command::AddNext(items) => {
                self.queue.add_next(items);
                self.prepare_next();
            }
            Command::AddLast(items) => {
                self.queue.add_last(items);
                self.prepare_next();
            }
            Command::SetRepeat(repeat) => {
                self.queue.set_repeat(repeat);
                self.prepare_next();
            }
            Command::SetShuffle(seed) => {
                self.queue.set_shuffle(seed);
                self.prepare_next();
            }
            Command::SetVolume(volume) => {
                let volume = if volume.is_nan() { 0.0 } else { volume };
                self.volume
                    .store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
            }
            Command::SetDevice(id) => {
                self.backend.choose(id.as_deref());
                self.reopen();
            }
            Command::SetRateChange(rate_change) => self.set_rate_change(rate_change),
            Command::Stop => {
                self.stop();
                self.listening.end(Ended::Stopped);
                self.events.push(Event::Stopped);
            }
        }
    }

    /// Decodes into the ring and notes what the device has reached. Returns `false` when there is nothing to do.
    pub fn tick(&mut self) -> bool {
        if self
            .output
            .as_ref()
            .is_some_and(|output| output.stream.lost())
        {
            self.lose_device();
            return false;
        }
        self.announce();
        self.check_loading();
        let worked = self.fill();
        self.finish_if_played();
        worked
    }

    fn stop(&mut self) {
        self.output = None;
        self.decoding = None;
        self.resampler = None;
        self.forget();
    }

    /// Lets go of every track that is open or being opened, and of what was decoded.
    fn forget(&mut self) {
        self.block.clear();
        self.sent = 0;
        self.marks.clear();
        self.switching = None;
        self.sequence = None;
        self.prepared = None;
        self.wanted = None;
        self.buffer = None;
        self.next_buffer = None;
        self.loading = None;
        self.postponed = false;
        self.retry_at = None;
        self.starved = false;
        self.silent = 0;
    }

    fn pause(&mut self) {
        if let Some(output) = &mut self.output
            && !self.paused
        {
            match output.stream.set_running(false) {
                Ok(()) => {
                    self.paused = true;
                    self.events.push(Event::Paused);
                }
                // It is paused all the same, without the device.
                Err(error) => self.output_failed(error),
            }
        } else if !self.paused && self.loading_current() {
            self.paused = true;
            self.events.push(Event::Paused);
        }
    }

    fn resume(&mut self) {
        if !self.paused {
            return;
        }
        self.paused = false;
        let loading = self.loading_current();
        match &mut self.output {
            Some(output) => match output.stream.set_running(true) {
                Ok(()) => self.events.push(Event::Resumed),
                Err(error) => self.output_failed(error),
            },
            None if loading => self.events.push(Event::Resumed),
            // The device was lost. `marks` still says where.
            None => {
                let start_ms = self.marks.front().map_or(0, |mark| mark.start_ms);
                self.events.push(Event::Resumed);
                self.play_current(start_ms);
            }
        }
    }

    fn seek(&mut self, position_ms: u64) {
        // The audible track is the one to move in, even when decoding has gone on to the next.
        self.play_current(position_ms);
    }

    fn open(&mut self, id: EntryId) -> Result<Decoder, DecodeError> {
        let entry = self.queue.get(id).ok_or(DecodeError::Seek)?;
        let source = self
            .opener
            .open(&entry.item)
            .map_err(|error| DecodeError::Read(error.kind()))?;
        Decoder::open(source)
    }

    /// Drops what is buffered and starts the current entry at a position, or else the first after it that plays.
    fn play_current(&mut self, mut position_ms: u64) {
        // Not a recursion, because a whole library can be away.
        while self.try_current(position_ms) {
            position_ms = 0;
        }
    }

    /// Returns `true` if the entry was passed over and the one that is current now is to be tried.
    fn try_current(&mut self, position_ms: u64) -> bool {
        let Some(id) = self.queue.current().map(|entry| entry.id) else {
            self.stop();
            self.listening.end(Ended::Stopped);
            return false;
        };
        if self.listening.entry() != Some(id) {
            self.listening.end(Ended::Stopped);
        }
        // A track from a server that is already open only moves, which saves fetching it again.
        let same = match (self.sequence.take(), self.buffer.take()) {
            (Some(sequence), Some(buffer))
                if self.decoding == Some(id) && self.switching.is_none() =>
            {
                Some((sequence.into_current(), buffer))
            }
            _ => None,
        };
        self.forget();
        if let Some(output) = &self.output {
            output.feed.discard();
        }
        if self.load_current(id, position_ms, same) {
            return false;
        }
        let opened = self.open(id).and_then(|mut decoder| {
            Ok(Opened {
                start_ms: place(&mut decoder, position_ms)?,
                decoder,
                buffer: None,
            })
        });
        self.start_current(id, opened)
    }

    /// Returns the same as [`try_current`](Self::try_current).
    fn start_current(&mut self, id: EntryId, opened: Result<Opened, DecodeError>) -> bool {
        match opened {
            Ok(Opened {
                decoder,
                start_ms,
                buffer,
            }) => {
                let info = decoder.info();
                if let Err(error) = self.open_output(info) {
                    return self.no_output(id, start_ms, error);
                }
                self.sequence = Some(Sequence::new(decoder));
                self.buffer = buffer;
                self.decoding = Some(id);
                self.mark(id, start_ms);
                // A paused device reaches nothing, so whoever shows the track is told now.
                if self.paused {
                    self.events.push(Event::Loaded(id));
                }
                self.prepare_next();
                false
            }
            Err(error) => self.pass_over(id, error),
        }
    }

    /// Reports an entry that cannot be played and makes the next one current, unless every entry has failed.
    /// Returns whether there is one to go on with.
    fn pass_over(&mut self, id: EntryId, error: DecodeError) -> bool {
        if self.loses_source(&error) {
            let heard = self.queue.current().is_some_and(|entry| entry.id == id);
            let position = self.position_ms().filter(|_| heard);
            self.lose_source(id, position.unwrap_or(0), error);
            return false;
        }
        // Decoding runs ahead, so the one being heard can be the track before, of which only the last moment is lost.
        let before = self.listening.entry().is_some_and(|heard| heard != id);
        self.listening
            .end(if before { Ended::AtEnd } else { Ended::Stopped });
        self.events.push(Event::Failed(id, error));
        self.failures += 1;
        self.queue.jump(id);
        if self.failures < self.queue.len() && self.queue.skip_forward().is_some() {
            true
        } else {
            self.stop();
            self.events.push(Event::Ended);
            false
        }
    }

    /// Puts what the resampler still holds at the end of `block`.
    fn flush(&mut self) {
        if let Some(resampler) = self.resampler.take()
            && resampler.finish(&mut self.block).is_err()
        {
            self.output_failed(OutputError::Unsupported);
        }
    }

    /// Notes that what goes into the ring after what is waiting belongs to `entry`.
    fn mark(&mut self, entry: EntryId, start_ms: u64) {
        if let Some(output) = &self.output {
            let waiting = (self.block.len() - self.sent) as u64;
            let at = output.feed.pushed + waiting;
            // A track without sound is never heard, so it is not reported either.
            self.marks.pop_back_if(|last| last.at == at);
            self.marks.push_back(Mark {
                at,
                entry,
                start_ms,
                announced: false,
            });
        }
    }

    /// Reports each track that the device has reached, in order, also when it passed several since the last look, and
    /// counts what was heard of each.
    fn announce(&mut self) {
        let Some(output) = &mut self.output else {
            return;
        };
        let consumed = output.feed.consumed();
        let counted = std::mem::replace(&mut output.counted, consumed);
        let format = output.format;
        // A mark is reached once the device has taken a sample past it.
        while let Some(mark) = self.marks.front_mut()
            && consumed > mark.at
        {
            if !mark.announced {
                mark.announced = true;
                self.failures = 0;
                self.queue.jump(mark.entry);
                self.events.push(Event::Started(mark.entry));
            }
            let (at, entry) = (mark.at, mark.entry);
            let queue = &self.queue;
            self.listening
                .reached(entry, || queue.get(entry).map(|entry| entry.item.clone()));
            let next = self.marks.get(1).map(|next| next.at);
            // Samples before the mark were thrown away by a seek or a skip.
            let samples = next
                .map_or(consumed, |next| next.min(consumed))
                .saturating_sub(at.max(counted));
            self.listening.heard(
                samples / u64::from(format.channels.max(1)),
                format.sample_rate_hz,
            );
            if next.is_none_or(|next| next >= consumed) {
                break;
            }
            self.listening.end(Ended::AtEnd);
            self.marks.pop_front();
        }
    }

    fn fill(&mut self) -> bool {
        let mut worked = false;
        // Bounded, because a device that takes audio as fast as it is decoded would otherwise keep the player here
        // until the music ends, deaf to commands.
        for _ in 0..BLOCKS_PER_TICK {
            let Some(output) = &mut self.output else {
                return worked;
            };
            if self.sent < self.block.len() {
                let taken = output.feed.push(&self.block[self.sent..]);
                self.sent += taken;
                worked |= taken > 0;
                if self.sent < self.block.len() {
                    return worked;
                }
            }
            if self.switching.is_some() {
                return worked;
            }
            let Some(sequence) = &mut self.sequence else {
                return worked;
            };
            self.starved = (self.buffer.as_ref()).is_some_and(|data| !data.ready(self.starved));
            if self.starved {
                return worked;
            }
            self.sent = 0;
            self.block.clear();
            match sequence.next_block(&mut self.decoded) {
                Ok(Step::Block) => self.take_decoded(),
                Ok(Step::Joined) => {
                    if let Some(id) = self.prepared.take() {
                        self.go_on_with(id);
                    }
                }
                Ok(Step::NewFormat(info)) => self.change_format(info),
                Ok(Step::End) => {
                    self.sequence = None;
                    self.flush();
                    self.next_is_due();
                }
                Err(error) => {
                    let trouble = self.buffer.as_ref().and_then(Buffer::trouble);
                    let error = trouble.map_or(error, DecodeError::Read);
                    let failed = self.decoding;
                    self.sequence = None;
                    self.resampler = None;
                    if let Some(id) = failed
                        && self.pass_over(id, error)
                    {
                        self.play_current(0);
                    }
                    return true;
                }
            }
        }
        worked
    }

    /// Moves a decoded block into `block`, through the resampler if there is one.
    fn take_decoded(&mut self) {
        if !self.decoded.is_empty() {
            self.silent = 0;
        }
        match &mut self.resampler {
            Some(resampler) => {
                if resampler.push(&self.decoded, &mut self.block).is_err() {
                    self.output_failed(OutputError::Unsupported);
                }
            }
            None => std::mem::swap(&mut self.block, &mut self.decoded),
        }
    }

    /// The next track has another rate or channel count. For another rate the stream stays open, so that there is no
    /// gap, unless the user wants the track's rate and the device takes it. Then, and for another channel count, the
    /// device is opened again once what is buffered has played.
    fn change_format(&mut self, info: StreamInfo) {
        self.flush();
        let Some(output) = &self.output else {
            return;
        };
        let format = output.format;
        let rematch = self.rate_change == RateChange::MatchTrack
            && info.sample_rate_hz != format.sample_rate_hz
            && self.backend.takes(format_of(info));
        if info.channels != format.channels || rematch {
            self.switching = Some(info);
            return;
        }
        let Some(id) = self.prepared.take() else {
            return;
        };
        match self.convert(info.sample_rate_hz, format.sample_rate_hz, format.channels) {
            Ok(()) => self.go_on_with(id),
            Err(error) => self.go_on_without(id, error),
        }
    }

    /// Once the device has played all that was decoded: reopens for a new format, or ends.
    fn finish_if_played(&mut self) {
        let Some(output) = &self.output else {
            return;
        };
        let drying = self.sequence.is_none() || self.switching.is_some();
        output
            .feed
            .counters
            .draining
            .store(u64::from(drying), Ordering::Relaxed);
        if !drying || self.loading.is_some() || self.sent < self.block.len() || !output.played_out()
        {
            return;
        }
        // The device may have finished the last track since the look at the start of this step.
        self.announce();
        self.listening.end(Ended::AtEnd);
        if let Some(info) = self.switching.take() {
            self.marks.clear();
            if let Some(id) = self.prepared.take() {
                match self.open_output(info) {
                    Ok(()) => self.go_on_with(id),
                    Err(error) => self.go_on_without(id, error),
                }
            }
        } else {
            self.stop();
            self.events.push(Event::Ended);
        }
    }
}
