//! The application behind every Rove client: one [`Rove`] object that owns the database, the async
//! runtime, the settings, the sources and the event stream.
//!
//! Calls on [`Rove`] block unless their name or documentation says otherwise, so a user interface
//! goes through [`Rove::run_blocking`]. No text for display and no secret leaves this crate.

mod artwork;
mod credentials;
mod downloads;
mod editing;
mod events;
mod folders;
mod gate;
mod library;
mod lyrics;
mod online;
mod operations;
mod playback;
mod playlists;
mod providers;
mod servers;
mod session;
mod sources;
mod streaming;
mod telling;
mod views;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod watching;

pub use credentials::SecretState;
pub use events::{Event, EventListener, LIBRARY_EVENT_INTERVAL, LibraryChange, OperationOutcome};
pub use folders::FolderScan;
pub use online::AlbumDetails;
pub use operations::{Cancellation, OpId};
pub use playback::{NowPlaying, PlayFrom, PlayProblem, Playback, Signal};
pub use providers::ProviderRegistry;
pub use rove_audio::{
    Change, DeviceInfo, Evidence, Granted, OutputBackend, OutputError, OutputStream, PcmFormat,
    PcmMut, RateChange, Render, Repeat, SampleKind, SignalPath, Verdict,
};
/// The rows that views return, and their orders.
pub use rove_db::repo::browse::{AlbumOrder, AlbumRow, ArtistRow, TrackOrder, TrackRow};
pub use rove_db::repo::downloads::{Kept, Progress as DownloadProgress};
pub use rove_db::repo::playlists::PlaylistRow;
pub use rove_db::search::{Limits as SearchLimits, Results as SearchResults};
pub use rove_library::sync::{Synced, Wanted};
/// Where the services that know about music are. Tests name their own.
pub use rove_metadata::Endpoints;
pub use rove_provider::Capabilities;
pub use servers::{NewServer, ServerInfo};
pub use session::{Platform, Rove, SystemClock, VersionInfo};
pub use sources::{CredentialCleanup, NewSource, SourceInfo};
pub use views::{MAX_PAGE, PageAnswer, ViewId, ViewInfo, ViewKind, ViewPage, ViewRows};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub use watching::FolderWatch;

use rove_types::{Redacted, RoveError, StorageErrorKind};

fn closed() -> RoveError {
    RoveError::Storage {
        kind: StorageErrorKind::Closed,
        detail: "the session is closed".to_owned(),
    }
}

/// `detail` must be a fixed text or an error without private content.
fn internal(detail: &str) -> RoveError {
    RoveError::Internal {
        detail: Redacted::text(detail),
    }
}

/// None of our locks guards data that a panic could leave half changed.
fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
