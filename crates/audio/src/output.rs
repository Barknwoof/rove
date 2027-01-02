//! What the audio core asks of a sound device (ARCHITECTURE.md section 6.4). `rove-output` implements it for desktops.
//!
//! So far: shared mode. Exclusive mode is not here yet.

use std::time::Duration;

/// The shape of a stream of interleaved samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcmFormat {
    pub sample_rate_hz: u32,
    pub channels: u16,
}

/// The device's buffer, in one of the two sample types that keep 24 bits.
pub enum PcmMut<'a> {
    F32(&'a mut [f32]),
    /// Left-justified, as the decoder gives them.
    I32(&'a mut [i32]),
}

/// Fills the device's buffer. It runs on the real-time thread: no lock, allocation, log or system call.
pub trait Render: Send {
    /// Writes all of `out`, with silence where there is no audio, and returns the frames of audio written.
    fn render(&mut self, out: PcmMut<'_>) -> usize;
}

#[derive(Clone, Copy, Debug, thiserror::Error, PartialEq, Eq)]
pub enum OutputError {
    #[error("there is no sound device")]
    NoDevice,
    #[error("the sound device cannot play this sample rate or channel count")]
    Unsupported,
    #[error("the sound device failed")]
    Failed,
}

/// A device the user can choose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Stays the same from one run to the next.
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleKind {
    Float32,
    Int32,
    Int16,
}

/// What to do when the next track has another sample rate than the device runs at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RateChange {
    /// The device stays as it is and the track is resampled, without a gap.
    #[default]
    KeepStream,
    /// The device is opened again at the track's rate, after a short gap.
    MatchTrack,
}

/// What the device really gave, not what was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Granted {
    pub name: String,
    pub sample: SampleKind,
    /// One channel is played on two.
    pub spread: bool,
}

pub trait OutputBackend: Send {
    /// Which device to open from now on. `None`, or one that is not there, means the system's default.
    fn choose(&mut self, _id: Option<&str>) {}
    /// The rate the device runs at by itself. Used when it refuses a file's rate.
    fn preferred_rate(&self) -> Option<u32>;
    /// Whether the device runs in this format. `true` also when that is known only by trying.
    fn takes(&self, _format: PcmFormat) -> bool {
        true
    }
    /// Opens the device, paused.
    fn open(
        &mut self,
        want: PcmFormat,
        render: Box<dyn Render>,
    ) -> Result<Box<dyn OutputStream>, OutputError>;
}

/// An open device. It stays on the thread that opened it.
pub trait OutputStream {
    fn set_running(&mut self, running: bool) -> Result<(), OutputError>;
    /// Whether the device has gone, for example unplugged.
    fn lost(&self) -> bool;
    /// How long a sample takes from the render call to being heard.
    fn latency(&self) -> Duration {
        Duration::ZERO
    }
    /// What was opened, if the backend can say.
    fn granted(&self) -> Option<Granted> {
        None
    }
}
