//! Ids, domain records, errors, secrets and configuration shared by every Rove crate.
//!
//! This crate has no internal dependencies and does no I/O. See docs/ARCHITECTURE.md section 3.

pub mod config;
pub mod error;
pub mod ids;
pub mod records;
pub mod secret;

pub use config::{AppConfig, ConfigError};
pub use error::{ErrorKind, RoveError, SecretErrorKind, StorageErrorKind};
pub use ids::{ArtworkRef, ItemKey, ItemKind, ParseIdError, SourceId};
pub use records::{
    Album, AlbumRef, Artist, ArtistCredit, AudioFormat, Capability, CreditRole, Genre, Item,
    LyricLine, Lyrics, Playlist, Rating, ReplayGain, Track,
};
pub use secret::{Redacted, Secret};
