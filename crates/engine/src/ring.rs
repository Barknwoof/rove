//! The path to the device: a ring of samples, written by the player and read on the real-time thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use rove_audio::{PcmMut, Render};
use rtrb::{Consumer, Producer, RingBuffer};

/// Counts in samples since the ring was made.
#[derive(Default)]
pub(crate) struct Counters {
    /// Taken out of the ring by the device, or thrown away.
    pub consumed: AtomicU64,
    /// Samples before this count are stale, after a seek or a skip.
    discard_until: AtomicU64,
    /// Calls that found too little audio while more was expected.
    pub underruns: AtomicU64,
    /// Silent samples written since the last audio. Reset before the audio is counted as consumed.
    pub silence: AtomicU64,
    /// Set while the player expects the ring to run dry, at the end of the queue.
    pub draining: AtomicU64,
}

pub(crate) struct Feed {
    producer: Producer<i32>,
    pub counters: Arc<Counters>,
    pub pushed: u64,
}

impl Feed {
    /// Makes a ring that holds `capacity` samples, and the end that the device reads.
    pub fn new(capacity: usize, channels: u16, volume: Arc<AtomicU32>) -> (Self, Box<dyn Render>) {
        let (producer, consumer) = RingBuffer::new(capacity);
        let counters = Arc::new(Counters::default());
        let reader = Reader {
            gain: f32::from_bits(volume.load(Ordering::Relaxed)),
            volume,
            consumer,
            counters: Arc::clone(&counters),
            channels: usize::from(channels.max(1)),
        };
        let feed = Self {
            producer,
            counters,
            pushed: 0,
        };
        (feed, Box::new(reader))
    }

    /// Takes as much of `samples` as fits and returns how many that was.
    pub fn push(&mut self, samples: &[i32]) -> usize {
        let (taken, _) = self.producer.push_partial_slice(samples);
        self.pushed += taken.len() as u64;
        taken.len()
    }

    /// Throws away what the device has not played yet.
    pub fn discard(&self) {
        self.counters
            .discard_until
            .store(self.pushed, Ordering::Release);
    }

    /// Whether the device has taken everything, and after it as much silence as it holds: `held` samples. Only then
    /// has the end been heard, and closing the device cuts nothing off.
    pub fn played_out(&self, held: u64) -> bool {
        self.consumed() >= self.pushed && self.counters.silence.load(Ordering::Relaxed) >= held
    }

    pub fn consumed(&self) -> u64 {
        self.counters.consumed.load(Ordering::Acquire)
    }
}

struct Reader {
    consumer: Consumer<i32>,
    counters: Arc<Counters>,
    channels: usize,
    /// The volume asked for, as the bits of an `f32` between 0 and 1.
    volume: Arc<AtomicU32>,
    /// The volume of the last sample written.
    gain: f32,
}

impl Reader {
    fn skip_stale(&mut self) {
        let consumed = self.counters.consumed.load(Ordering::Relaxed);
        let until = self.counters.discard_until.load(Ordering::Acquire);
        let stale = usize::try_from(until.saturating_sub(consumed)).unwrap_or(usize::MAX);
        let count = stale.min(self.consumer.slots());
        if count > 0
            && let Ok(chunk) = self.consumer.read_chunk(count)
        {
            chunk.commit_all();
            self.counters
                .consumed
                .fetch_add(count as u64, Ordering::Release);
        }
    }

    /// Moves whole frames into `out` and fills the rest with silence.
    fn fill<S: Copy + Default>(&mut self, out: &mut [S], convert: fn(i32) -> S) -> usize {
        let target = f32::from_bits(self.volume.load(Ordering::Relaxed));
        self.skip_stale();
        let ready = self.consumer.slots().min(out.len());
        let count = ready - ready % self.channels;
        if count > 0
            && let Ok(chunk) = self.consumer.read_chunk(count)
        {
            let (first, second) = chunk.as_slices();
            let samples = out.iter_mut().zip(first.iter().chain(second));
            if self.gain == 1.0 && target == 1.0 {
                // At full volume the samples reach the device untouched.
                for (to, from) in samples {
                    *to = convert(*from);
                }
            } else {
                // A change is spread over the buffer, because a step would click.
                let step = (target - self.gain) / count as f32;
                for (at, (to, from)) in samples.enumerate() {
                    let gain = self.gain + step * (at + 1) as f32;
                    *to = convert((f64::from(*from) * f64::from(gain)).round() as i32);
                }
            }
            self.gain = target;
            chunk.commit_all();
            self.counters.silence.store(0, Ordering::Relaxed);
            self.counters
                .consumed
                .fetch_add(count as u64, Ordering::Release);
        }
        out[count..].fill(S::default());
        self.counters
            .silence
            .fetch_add((out.len() - count) as u64, Ordering::Relaxed);
        if count < out.len() && self.counters.draining.load(Ordering::Relaxed) == 0 {
            self.counters.underruns.fetch_add(1, Ordering::Relaxed);
        }
        count / self.channels
    }
}

impl Render for Reader {
    fn render(&mut self, out: PcmMut<'_>) -> usize {
        match out {
            PcmMut::I32(out) => self.fill(out, |sample| sample),
            // Full scale of the integer is 1.0.
            PcmMut::F32(out) => self.fill(out, |sample| sample as f32 / 2_147_483_648.0),
        }
    }
}
