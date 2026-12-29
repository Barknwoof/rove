//! Changes the sample rate of a stream, for a device that runs at another one (ARCHITECTURE.md section 6.3).

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler as _};

const CHUNK: usize = 1024;
/// Full scale of a left-justified sample.
const SCALE: f64 = 2_147_483_648.0;

#[derive(Clone, Copy, Debug, thiserror::Error, PartialEq, Eq)]
#[error("this sample rate cannot be converted")]
pub struct ResampleError;

/// Converts interleaved samples from one rate to another, a block at a time.
///
/// The output lines up with the input to within half a sample: the filter's delay is cut from the start, and [`Resampler::finish`] gives the
/// tail, so that `n` frames in come out as `n * to / from` frames, rounded up.
pub struct Resampler {
    inner: Fft<f64>,
    channels: usize,
    from: u64,
    to: u64,
    /// Interleaved input not yet converted.
    pending: Vec<f64>,
    output: Vec<f64>,
    /// Frames of filter delay still to drop.
    delay: usize,
    fed: u64,
    made: u64,
}

impl Resampler {
    pub fn new(from_hz: u32, to_hz: u32, channels: u16) -> Result<Self, ResampleError> {
        let channels = usize::from(channels);
        let inner = Fft::<f64>::new(
            from_hz as usize,
            to_hz as usize,
            CHUNK,
            channels,
            FixedSync::Input,
        )
        .map_err(|_| ResampleError)?;
        Ok(Self {
            output: vec![0.0; inner.output_frames_max() * channels],
            delay: inner.output_delay(),
            inner,
            channels,
            from: u64::from(from_hz),
            to: u64::from(to_hz),
            pending: Vec::new(),
            fed: 0,
            made: 0,
        })
    }

    /// Appends to `out` what this block makes ready.
    pub fn push(&mut self, block: &[i32], out: &mut Vec<i32>) -> Result<(), ResampleError> {
        self.fed += (block.len() / self.channels) as u64;
        self.pending
            .extend(block.iter().map(|&sample| f64::from(sample) / SCALE));
        let mut used = 0;
        loop {
            let need = self.inner.input_frames_next() * self.channels;
            if self.pending.len() - used < need {
                break;
            }
            self.step(used, None, out, u64::MAX)?;
            used += need;
        }
        self.pending.drain(..used);
        Ok(())
    }

    /// Appends the rest of the stream to `out`. The resampler is not used again.
    pub fn finish(mut self, out: &mut Vec<i32>) -> Result<(), ResampleError> {
        let total = (self.fed * self.to).div_ceil(self.from);
        let mut left = self.pending.len() / self.channels;
        // Silence after the last input pushes the tail out of the filter.
        self.pending
            .resize(self.inner.input_frames_max() * self.channels, 0.0);
        while self.made < total {
            self.step(0, Some(left), out, total)?;
            left = 0;
        }
        Ok(())
    }

    fn step(
        &mut self,
        offset: usize,
        partial: Option<usize>,
        out: &mut Vec<i32>,
        limit: u64,
    ) -> Result<(), ResampleError> {
        let need = self.inner.input_frames_next();
        let input = InterleavedSlice::new(
            &self.pending[offset..offset + need * self.channels],
            self.channels,
            need,
        )
        .map_err(|_| ResampleError)?;
        let frames = self.output.len() / self.channels;
        let mut output = InterleavedSlice::new_mut(&mut self.output, self.channels, frames)
            .map_err(|_| ResampleError)?;
        let indexing = partial.map(|frames| Indexing::new().partial_len(frames));
        let (_, made) = self
            .inner
            .process_into_buffer(&input, &mut output, indexing.as_ref())
            .map_err(|_| ResampleError)?;
        let skip = self.delay.min(made);
        self.delay -= skip;
        let keep = (made - skip).min(usize::try_from(limit - self.made).unwrap_or(usize::MAX));
        self.made += keep as u64;
        let samples = &self.output[skip * self.channels..(skip + keep) * self.channels];
        out.extend(
            samples
                .iter()
                // `as` holds at the limits of the type, so a peak that overshoots is clipped.
                .map(|&sample| (sample * SCALE).round() as i32),
        );
        Ok(())
    }
}
