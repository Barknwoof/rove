//! What the audio core asks of a sound device (ARCHITECTURE.md section 6.4). `rove-output` implements it for desktops.
//!
//! So far: the default device, shared mode. Device choice, exclusive mode and the signal path are not here yet.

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

pub trait OutputBackend: Send {
    /// The rate the default device runs at by itself. Used when it refuses a file's rate.
    fn preferred_rate(&self) -> Option<u32>;
    /// Opens the default device, paused.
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
}
