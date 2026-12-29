//! Getting audio out of a source.

use std::sync::Arc;

use rove_types::ItemKey;

use crate::contract::Fut;

/// How a source plays.
#[derive(Clone, Copy)]
pub enum Playback<'a> {
    /// Rove receives bytes. Engine, equaliser, gapless playback and cache all apply.
    Stream(&'a dyn StreamSource),
    /// Another player owns the audio. No Rove processing, no mixed queue, no signal-path claim.
    Handoff(&'a dyn HandoffPlayer),
}

pub trait StreamSource: Send + Sync {
    /// Opens a track. The stream owns what it needs and outlives this borrow.
    fn open<'a>(
        &'a self,
        track: &'a ItemKey,
        request: StreamRequest,
    ) -> Fut<'a, Box<dyn ByteStream>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamRequest {
    pub start: StreamStart,
    pub quality: Quality,
}

/// Where a stream begins. A stored file can be entered at any byte. A live transcode has no stable
/// bytes and can only be entered at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamStart {
    Byte(u64),
    TimeMs(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Quality {
    /// The stored file, byte for byte.
    Original,
    Transcode {
        codec: Arc<str>,
        max_kbps: u32,
    },
}

/// A readable body. Read by one owner at a time.
pub trait ByteStream: Send {
    fn info(&self) -> &StreamInfo;

    /// Reads up to `buf.len()` bytes. Zero means the end, unless `buf` is empty.
    ///
    /// A body that ends before its announced length is an error, never a silent end.
    fn read<'a>(&'a mut self, buf: &'a mut [u8]) -> Fut<'a, usize>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    pub mime: Option<String>,
    /// Length of the whole resource in bytes, not of the part that is left. Absent when unknown.
    pub total_bytes: Option<u64>,
    /// Where the first byte really is. A server may ignore the requested start, so check this.
    pub start: StreamStart,
    /// Whether opening again at another byte offset works.
    pub ranged: bool,
    pub transcoded: bool,
}

/// Remote control of a player Rove does not feed.
pub trait HandoffPlayer: Send + Sync {
    /// Starts a track from its beginning.
    fn play<'a>(&'a self, track: &'a ItemKey) -> Fut<'a, ()>;
    fn pause(&self) -> Fut<'_, ()>;
    /// Continues after [`pause`](Self::pause) at the same position.
    fn resume(&self) -> Fut<'_, ()>;
}
