//! Plays one track after another with nothing added or lost at the join (ARCHITECTURE.md section 6.3).
//!
//! FLAC holds no encoder delay or padding, so joining is appending. Tracks that differ in rate or channels cannot
//! share a stream: the caller is told, so that it can reopen the device or resample.

use crate::{DecodeError, Decoder, StreamInfo};

/// What [`Sequence::next_block`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The block holds more of the current track.
    Block,
    /// The queued track follows the last one directly. It is now current, and the block is empty.
    Joined,
    /// The queued track has another rate or channel count. It is now current, and the block is empty.
    NewFormat(StreamInfo),
    /// The current track has ended and nothing is queued. The block is empty.
    End,
}

/// The track that is playing and, once known, the one after it.
pub struct Sequence {
    current: Decoder,
    next: Option<Decoder>,
}

impl Sequence {
    pub fn new(first: Decoder) -> Self {
        Self {
            current: first,
            next: None,
        }
    }

    /// Sets what follows the current track, or nothing. It can change until the join happens.
    pub fn queue(&mut self, next: Option<Decoder>) {
        self.next = next;
    }

    pub fn current(&self) -> &Decoder {
        &self.current
    }

    /// The current track alone. The queued one is let go.
    pub fn into_current(self) -> Decoder {
        self.current
    }

    pub fn seek(&mut self, frame: u64) -> Result<(), DecodeError> {
        self.current.seek(frame)
    }

    /// Replaces `block` with the next interleaved samples, as [`Decoder::next_block`] does.
    ///
    /// After an error the current track is finished with; queue another to go on.
    pub fn next_block(&mut self, block: &mut Vec<i32>) -> Result<Step, DecodeError> {
        if self.current.next_block(block)? {
            return Ok(Step::Block);
        }
        let Some(next) = self.next.take() else {
            return Ok(Step::End);
        };
        let (old, new) = (self.current.info(), next.info());
        self.current = next;
        if (old.sample_rate_hz, old.channels) != (new.sample_rate_hz, new.channels) {
            return Ok(Step::NewFormat(new));
        }
        // Without its first block, so that what goes wrong there is not taken for a fault of the last track.
        Ok(Step::Joined)
    }
}
