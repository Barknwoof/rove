//! What Kotlin and Swift see of Rove (ARCHITECTURE.md section 7, TD-006).
//!
//! This crate only translates. Records and enums cross; text for display, stream addresses and
//! stored secrets do not. Slow calls are async and run on the core's own runtime, so any caller's
//! executor will do. UniFFI turns a panic in a call into an exception on the other side.

mod core;
mod error;
mod events;
mod media;
mod playlists;
mod records;
mod rows;
mod secrets;
mod servers;

pub use crate::core::{AppPaths, RoveCore, core_version};
pub use error::{CoreError, SecretProblem, SourceProblem, StorageProblem};
pub use events::{CoreEvent, CoreEventListener, OperationOutcome};
pub use media::{LyricLine, Lyrics, SearchResults};
pub use records::{
    Accent, AppConfig, AppearanceConfig, CoreVersion, CredentialCleanup, HistoryConfig, NewSource,
    PlaybackConfig, SecretPersistence, SecretState, ServerCapability, SourceCheck, SourceInfo,
    Theme,
};
pub use rows::{
    AlbumOrder, AlbumRow, ArtistRow, Artwork, PageAnswer, PlaylistRow, TrackOrder, TrackRow,
    ViewInfo, ViewKind, ViewRows,
};
pub use secrets::{PlatformSecretStore, SecretStoreFailure};
pub use servers::{NewServer, ServerInfo, SyncResult};

uniffi::setup_scaffolding!();
