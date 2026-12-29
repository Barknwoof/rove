//! The audio core. It does no input or output of its own: it reads from whatever source the caller gives it.
//!
//! So far it holds decoding (TD-007: FLAC through stock Symphonia), gapless joins and the play queue.

mod decode;
mod gapless;
mod output;
mod queue;

pub use decode::{DecodeError, Decoder, StreamInfo};
pub use gapless::{Sequence, Step};
pub use output::{OutputBackend, OutputError, OutputStream, PcmFormat, PcmMut, Render};
pub use queue::{Entry, EntryId, Queue, Repeat};
pub use symphonia::core::io::MediaSource;
