//! The audio core. It does no input or output of its own: it reads from whatever source the caller gives it.
//!
//! So far it holds decoding (TD-007: stock Symphonia, and libopus for Opus), gapless joins and the play queue.

mod decode;
mod dither;
mod gapless;
mod output;
mod queue;
mod resample;
mod signal;

pub use decode::{DecodeError, Decoder, StreamInfo};
pub use dither::Dither;
pub use gapless::{Sequence, Step};
pub use output::{
    DeviceInfo, Granted, OutputBackend, OutputError, OutputStream, PcmFormat, PcmMut, RateChange,
    Render, SampleKind,
};
pub use queue::{Entry, EntryId, Queue, Repeat};
pub use resample::{ResampleError, Resampler};
pub use signal::{Change, Evidence, SignalPath, Verdict};
pub use symphonia::core::io::MediaSource;
