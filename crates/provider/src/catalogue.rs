//! Reading a source's library.

use rove_types::{ArtworkRef, Item, ItemKey};

use crate::contract::Fut;
use crate::playback::ByteStream;

/// A provider's own bookmark in its change feed. Others store it and hand it back unread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cursor(pub String);

/// What a run of change batches means for items it does not mention.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScanKind {
    /// The run lists the whole library. Once the last batch is stored, unseen items are gone.
    Full,
    /// The run lists differences only. Only `removed` items are gone.
    Incremental,
}

/// One step of a change run.
#[derive(Clone, Debug, PartialEq)]
pub struct ChangeBatch {
    /// The same for every batch of one run. Only the last one of a full run may be incremental: the source changed
    /// meanwhile, so the run can have missed items and nothing counts as gone.
    pub scan: ScanKind,
    /// New or changed items. Across the run, an artist comes before the albums and tracks that
    /// name it, and an album before its tracks.
    pub items: Vec<Item>,
    /// Items known to be gone. Empty in a full scan.
    pub removed: Vec<ItemKey>,
    /// Where to continue: with the next batch, or with the next run when `more` is false.
    pub next: Cursor,
    /// Whether this run has further batches.
    pub more: bool,
}

pub trait Catalogue: Send + Sync {
    /// Returns the next changes after a cursor, or starts a full scan without one.
    ///
    /// `limit` is a hint for the number of items. A cursor the source no longer understands gives
    /// a batch that starts a new [`ScanKind::Full`] run. The caller applies a batch and its cursor
    /// in one transaction, so an interrupted run resumes without gaps.
    fn changes(&self, after: Option<Cursor>, limit: u32) -> Fut<'_, ChangeBatch>;

    /// Fetches one track, album or artist. Playlists have their own feature trait; other kinds
    /// give `Unsupported`.
    fn item<'a>(&'a self, key: &'a ItemKey) -> Fut<'a, Item>;

    /// Opens an image. `max_px` is the longest side wanted; the result may be larger or smaller.
    /// `None` asks for the original.
    fn artwork<'a>(
        &'a self,
        artwork: &'a ArtworkRef,
        max_px: Option<u32>,
    ) -> Fut<'a, Box<dyn ByteStream>>;
}
