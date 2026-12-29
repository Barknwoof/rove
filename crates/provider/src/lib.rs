//! The contract between Rove and a music source.
//!
//! A provider must implement a descriptor, a probe, a catalogue and one way to play. Everything
//! else is an optional feature trait. See docs/ARCHITECTURE.md section 5.
//!
//! Rules every provider follows:
//! - All traits are object safe. Futures are boxed, `Send`, and need no particular runtime.
//! - Dropping a future cancels the work.
//! - Errors carry no URL, token, host or user name.
//! - An [`ItemKey`](rove_types::ItemKey) of another source is answered with
//!   [`ErrorKind::NotFound`].

pub mod catalogue;
pub mod contract;
pub mod error;
pub mod features;
pub mod playback;

pub use catalogue::{Catalogue, ChangeBatch, Cursor, ScanKind};
pub use contract::{Capabilities, Descriptor, Fut, Locality, Provider};
pub use error::{ErrorKind, ProviderError};
pub use features::{
    Favourites, Features, LyricsSource, PlayReport, PlayReports, PlayState, PlayingNow,
    PlaylistEdit, Playlists, QueueSnapshot, Ratings, RemoteQueue, SavedQueue, Search, SearchHits,
    SearchLimits, SimilarArtist, SimilarTrack, Similarity,
};
pub use playback::{
    ByteStream, HandoffPlayer, Playback, Quality, StreamInfo, StreamRequest, StreamSource,
    StreamStart,
};
