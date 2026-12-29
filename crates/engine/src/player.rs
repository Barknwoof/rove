//! The playback state machine. It moves only when [`Player::handle`] or [`Player::tick`] is called.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;

use rove_audio::{
    DecodeError, Decoder, EntryId, MediaSource, OutputBackend, OutputError, OutputStream,
    PcmFormat, Queue, Repeat, Sequence, Step, StreamInfo,
};

use crate::ring::Feed;

/// Turns a queue item into the bytes to decode, for example by opening a file.
pub trait Open<T>: Send {
    fn open(&mut self, item: &T) -> std::io::Result<Box<dyn MediaSource>>;
}

impl<T, F> Open<T> for F
where
    F: FnMut(&T) -> std::io::Result<Box<dyn MediaSource>> + Send,
{
    fn open(&mut self, item: &T) -> std::io::Result<Box<dyn MediaSource>> {
        self(item)
    }
}

#[derive(Clone, Debug)]
pub enum Command<T> {
    /// Replaces the queue and plays from `start`.
    Play {
        items: Vec<T>,
        start: usize,
    },
    Pause,
    Resume,
    Next,
    /// Restarts the track after its first three seconds, otherwise goes to the one before.
    Previous,
    SeekMs(u64),
    AddNext(Vec<T>),
    AddLast(Vec<T>),
    SetRepeat(Repeat),
    SetShuffle(Option<u64>),
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The device has reached this entry.
    Started(EntryId),
    Paused,
    Resumed,
    Stopped,
    /// The queue has played to its end.
    Ended,
    /// This entry cannot be played and is passed over.
    Failed(EntryId, DecodeError),
    /// The device has gone, so playback is paused. Resume opens the default device again.
    DeviceLost,
    OutputFailed(OutputError),
}

/// Where in the ring a track begins.
struct Mark {
    at: u64,
    entry: EntryId,
    frame: u64,
    announced: bool,
}

struct Output {
    stream: Box<dyn OutputStream>,
    feed: Feed,
    format: PcmFormat,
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
    block: Vec<i32>,
    /// How much of `block` is in the ring.
    sent: usize,
    marks: VecDeque<Mark>,
    /// Set while the ring empties before the device is reopened for another format.
    switching: Option<StreamInfo>,
    paused: bool,
    failures: usize,
    events: Vec<Event>,
}

impl<T: Send> Player<T> {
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
            block: Vec::new(),
            sent: 0,
            marks: VecDeque::new(),
            switching: None,
            paused: false,
            failures: 0,
            events: Vec::new(),
        }
    }

    pub fn queue(&self) -> &Queue<T> {
        &self.queue
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Times the device ran out of audio.
    pub fn underruns(&self) -> u64 {
        self.output.as_ref().map_or(0, |output| {
            output.feed.counters.underruns.load(Ordering::Relaxed)
        })
    }

    /// How far into the audible track the device is.
    pub fn position_ms(&self) -> Option<u64> {
        let output = self.output.as_ref()?;
        let consumed = output.feed.consumed();
        let mark = self
            .marks
            .iter()
            .rev()
            .find(|mark| mark.at <= consumed)
            .or_else(|| self.marks.front())?;
        let frames =
            mark.frame + consumed.saturating_sub(mark.at) / u64::from(output.format.channels);
        Some(frames * 1000 / u64::from(output.format.sample_rate_hz))
    }

    pub fn handle(&mut self, command: Command<T>) {
        match command {
            Command::Play { items, start } => {
                self.queue.replace(items, start);
                self.paused = false;
                self.failures = 0;
                self.play_current(0);
            }
            Command::Pause => self.pause(),
            Command::Resume => self.resume(),
            Command::Next => {
                if self.queue.skip_forward().is_some() {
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
            Command::Stop => {
                self.stop();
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
        let worked = self.fill();
        self.finish_if_played();
        worked
    }

    fn stop(&mut self) {
        self.output = None;
        self.sequence = None;
        self.decoding = None;
        self.prepared = None;
        self.wanted = None;
        self.switching = None;
        self.marks.clear();
        self.block.clear();
        self.sent = 0;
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
                Err(error) => self.events.push(Event::OutputFailed(error)),
            }
        }
    }

    fn resume(&mut self) {
        if !self.paused {
            return;
        }
        self.paused = false;
        match &mut self.output {
            Some(output) => match output.stream.set_running(true) {
                Ok(()) => self.events.push(Event::Resumed),
                Err(error) => self.events.push(Event::OutputFailed(error)),
            },
            // The device was lost. `marks` still says where.
            None => {
                let frame_ms = self.marks.front().map_or(0, |mark| mark.frame);
                self.events.push(Event::Resumed);
                self.play_current(frame_ms);
            }
        }
    }

    /// Keeps the position in milliseconds in the only mark, so that a resume can go back to it.
    fn lose_device(&mut self) {
        let position = self.position_ms().unwrap_or(0);
        let entry = self.queue.current().map(|entry| entry.id);
        self.stop();
        if let Some(entry) = entry {
            self.marks.push_back(Mark {
                at: 0,
                entry,
                frame: position,
                announced: true,
            });
        }
        self.paused = true;
        self.events.push(Event::DeviceLost);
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

    /// Drops what is buffered and starts the current entry at a position.
    fn play_current(&mut self, position_ms: u64) {
        let Some(id) = self.queue.current().map(|entry| entry.id) else {
            self.stop();
            return;
        };
        self.block.clear();
        self.sent = 0;
        self.marks.clear();
        self.switching = None;
        self.sequence = None;
        self.prepared = None;
        self.wanted = None;
        if let Some(output) = &self.output {
            output.feed.discard();
        }
        let opened = self.open(id).and_then(|mut decoder| {
            let rate = u64::from(decoder.info().sample_rate_hz);
            let mut frame = position_ms.saturating_mul(rate) / 1000;
            if let Some(frames) = decoder.info().frames {
                frame = frame.min(frames.saturating_sub(1));
            }
            if frame > 0 {
                decoder.seek(frame)?;
            }
            Ok((decoder, frame))
        });
        match opened {
            Ok((decoder, frame)) => {
                let info = decoder.info();
                if !self.open_output(info) {
                    return;
                }
                self.sequence = Some(Sequence::new(decoder));
                self.decoding = Some(id);
                self.mark(id, frame);
                self.prepare_next();
            }
            Err(error) => self.pass_over(id, error),
        }
    }

    /// Reports an entry that cannot be played and goes on, unless every entry has failed.
    fn pass_over(&mut self, id: EntryId, error: DecodeError) {
        self.events.push(Event::Failed(id, error));
        self.failures += 1;
        self.queue.jump(id);
        if self.failures < self.queue.len() && self.queue.skip_forward().is_some() {
            self.play_current(0);
        } else {
            self.stop();
            self.events.push(Event::Ended);
        }
    }

    /// Makes sure the device takes this format. Returns `false` after reporting why it cannot.
    fn open_output(&mut self, info: StreamInfo) -> bool {
        let format = PcmFormat {
            sample_rate_hz: info.sample_rate_hz,
            channels: info.channels,
        };
        if let Some(output) = &mut self.output
            && output.format == format
        {
            // It may be paused from before, when a new track is asked to play.
            return match output.stream.set_running(!self.paused) {
                Ok(()) => true,
                Err(error) => {
                    self.stop();
                    self.events.push(Event::OutputFailed(error));
                    false
                }
            };
        }
        self.output = None;
        // Half a second.
        let capacity = format.sample_rate_hz as usize / 2 * usize::from(format.channels);
        let (feed, render) = Feed::new(capacity, format.channels);
        let opened = self.backend.open(format, render).and_then(|mut stream| {
            stream.set_running(!self.paused)?;
            Ok(stream)
        });
        match opened {
            Ok(stream) => {
                self.output = Some(Output {
                    stream,
                    feed,
                    format,
                });
                true
            }
            Err(error) => {
                self.stop();
                self.events.push(Event::OutputFailed(error));
                false
            }
        }
    }

    /// Notes that what goes into the ring from here on belongs to `entry`.
    fn mark(&mut self, entry: EntryId, frame: u64) {
        if let Some(output) = &self.output {
            self.marks.push_back(Mark {
                at: output.feed.pushed,
                entry,
                frame,
                announced: false,
            });
        }
    }

    /// Opens the track after the one being decoded, so that the join has no gap. An entry that cannot be opened is
    /// reported and the one after it is tried, at most once round the queue.
    fn prepare_next(&mut self) {
        let Some(decoding) = self.decoding else {
            return;
        };
        let wanted = self.queue.after(decoding).map(|entry| entry.id);
        if wanted == self.wanted || self.switching.is_some() {
            return;
        }
        self.wanted = wanted;
        let mut next = wanted;
        let mut found = None;
        for _ in 0..self.queue.len() {
            let Some(id) = next else {
                break;
            };
            match self.open(id) {
                Ok(decoder) => {
                    found = Some((id, decoder));
                    break;
                }
                Err(error) => {
                    self.events.push(Event::Failed(id, error));
                    // With repeat one there is no other entry to go on to.
                    next = self
                        .queue
                        .after(id)
                        .map(|entry| entry.id)
                        .filter(|after| *after != id);
                }
            }
        }
        self.prepared = found.as_ref().map(|(id, _)| *id);
        if let Some(sequence) = &mut self.sequence {
            sequence.queue(found.map(|(_, decoder)| decoder));
        }
    }

    /// Reports each track that the device has reached, in order, also when it passed several since the last look.
    fn announce(&mut self) {
        let Some(output) = &self.output else {
            return;
        };
        let consumed = output.feed.consumed();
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
            if self.marks.get(1).is_none_or(|next| next.at >= consumed) {
                break;
            }
            self.marks.pop_front();
        }
    }

    fn fill(&mut self) -> bool {
        let mut worked = false;
        loop {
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
            self.sent = 0;
            match sequence.next_block(&mut self.block) {
                Ok(Step::Block) => {}
                Ok(Step::Joined) => {
                    if let Some(id) = self.prepared.take() {
                        self.decoding = Some(id);
                        self.mark(id, 0);
                        self.wanted = None;
                        self.prepare_next();
                    }
                }
                Ok(Step::NewFormat(info)) => {
                    self.switching = Some(info);
                    return worked;
                }
                Ok(Step::End) => {
                    self.sequence = None;
                    return worked;
                }
                Err(error) => {
                    self.block.clear();
                    let failed = self.decoding;
                    self.sequence = None;
                    if let Some(id) = failed {
                        self.pass_over(id, error);
                    }
                    return true;
                }
            }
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
        if !drying || self.sent < self.block.len() || output.feed.consumed() < output.feed.pushed {
            return;
        }
        if let Some(info) = self.switching.take() {
            self.marks.clear();
            if let Some(id) = self.prepared.take()
                && self.open_output(info)
            {
                self.decoding = Some(id);
                self.mark(id, 0);
                self.wanted = None;
                self.prepare_next();
            }
        } else {
            // The device may have finished the last track since the look at the start of this step.
            self.announce();
            self.stop();
            self.events.push(Event::Ended);
        }
    }
}
