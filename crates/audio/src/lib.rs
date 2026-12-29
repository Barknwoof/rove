//! The audio core. It does no input or output of its own: it reads from whatever source the caller gives it.
//!
//! So far it holds decoding (TD-007): FLAC through stock Symphonia.

mod decode;

pub use decode::{DecodeError, Decoder, StreamInfo};
pub use symphonia::core::io::MediaSource;
