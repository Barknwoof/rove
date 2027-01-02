//! The device that is open: at what rate, and what happens when it fails.

use std::sync::Arc;
use std::time::Duration;

use rove_audio::{
    DecodeError, EntryId, OutputError, OutputStream, PcmFormat, Resampler, StreamInfo,
};

use super::{Mark, Player};
use crate::command::Event;
use crate::ring::Feed;

/// The longest wait for a device to play what it holds, whatever it says of itself.
const LONGEST_LATENCY: Duration = Duration::from_secs(1);

pub(super) struct Output {
    pub stream: Box<dyn OutputStream>,
    pub feed: Feed,
    pub format: PcmFormat,
    /// How many of the samples it took are already in the listen they belong to.
    pub counted: u64,
}

impl Output {
    /// Whether all that was decoded has been heard, not only handed over.
    pub fn played_out(&self) -> bool {
        let latency = self.stream.latency().min(LONGEST_LATENCY).as_micros() as u64;
        let frames = (latency * u64::from(self.format.sample_rate_hz)).div_ceil(1_000_000);
        self.feed
            .played_out(frames * u64::from(self.format.channels))
    }
}

impl<T: Clone + Send> Player<T> {
    /// Lets go of the device and, unless paused, opens the one now chosen and goes on where it was.
    pub(super) fn reopen(&mut self) {
        if self.output.is_none() {
            return;
        }
        if self.paused {
            // As after a lost device: Resume opens it from here.
            self.hold_here();
        } else {
            let position = self.position_ms().unwrap_or(0);
            self.stop();
            self.play_current(position);
        }
    }

    /// Opens the device for a track that starts afresh: at the track's own rate if it takes that, and otherwise
    /// at the device's rate with resampling.
    pub(super) fn open_output(&mut self, info: StreamInfo) -> Result<(), OutputError> {
        let want = format_of(info);
        self.resampler = None;
        if let Some(output) = &mut self.output
            && output.format == want
        {
            // It may be paused from before, when a new track is asked to play.
            return output.stream.set_running(!self.paused);
        }
        self.output = None;
        let mut opened = self.open_stream(want);
        if matches!(opened, Err(OutputError::Unsupported))
            && let Some(rate) = self.backend.preferred_rate()
            && rate != want.sample_rate_hz
        {
            opened = self.open_stream(PcmFormat {
                sample_rate_hz: rate,
                ..want
            });
        }
        let output = opened?;
        let rate = output.format.sample_rate_hz;
        self.output = Some(output);
        self.convert(want.sample_rate_hz, rate, want.channels)
    }

    fn open_stream(&mut self, format: PcmFormat) -> Result<Output, OutputError> {
        // Half a second.
        let capacity = format.sample_rate_hz as usize / 2 * usize::from(format.channels);
        let (feed, render) = Feed::new(capacity, format.channels, Arc::clone(&self.volume));
        let mut stream = self.backend.open(format, render)?;
        stream.set_running(!self.paused)?;
        Ok(Output {
            stream,
            feed,
            format,
            counted: 0,
        })
    }

    /// Sets up resampling from one rate to the other, or none if they are the same.
    pub(super) fn convert(
        &mut self,
        from_hz: u32,
        to_hz: u32,
        channels: u16,
    ) -> Result<(), OutputError> {
        self.resampler = None;
        if from_hz != to_hz {
            let resampler = Resampler::new(from_hz, to_hz, channels);
            self.resampler = Some(resampler.map_err(|_| OutputError::Unsupported)?);
            self.events.push(Event::Resampling { from_hz, to_hz });
        }
        Ok(())
    }

    /// There is no device for this entry. If that is because of its format it is passed over, and otherwise playback
    /// pauses there. Returns whether there is another entry to go on with.
    pub(super) fn no_output(&mut self, id: EntryId, start_ms: u64, error: OutputError) -> bool {
        if error == OutputError::Unsupported {
            return self.pass_over(id, DecodeError::Unsupported);
        }
        self.hold(id, start_ms);
        self.events.push(Event::Loaded(id));
        self.events.push(Event::OutputFailed(error));
        false
    }

    /// The same for the prepared entry, when it is due.
    pub(super) fn go_on_without(&mut self, id: EntryId, error: OutputError) {
        if self.no_output(id, 0, error) {
            self.play_current(0);
        }
    }

    /// Pauses where the device is. Resume tries again from there.
    pub(super) fn output_failed(&mut self, error: OutputError) {
        self.hold_here();
        self.events.push(Event::OutputFailed(error));
    }

    pub(super) fn lose_device(&mut self) {
        self.hold_here();
        self.events.push(Event::DeviceLost);
    }

    fn hold_here(&mut self) {
        self.announce();
        let position = self.position_ms().unwrap_or(0);
        match self.queue.current().map(|entry| entry.id) {
            Some(entry) => self.hold(entry, position),
            None => {
                self.stop();
                self.paused = true;
            }
        }
    }

    /// Lets go of the device and pauses at this place. It is kept in the only mark, so that a resume can go back to it.
    pub(super) fn hold(&mut self, entry: EntryId, start_ms: u64) {
        self.queue.jump(entry);
        self.stop();
        self.marks.push_back(Mark {
            at: 0,
            entry,
            start_ms,
            announced: true,
        });
        self.paused = true;
    }
}

pub(super) fn format_of(info: StreamInfo) -> PcmFormat {
    PcmFormat {
        sample_rate_hz: info.sample_rate_hz,
        channels: info.channels,
    }
}
