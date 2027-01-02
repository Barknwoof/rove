//! Information about music from public services: MusicBrainz, the Cover Art Archive and LRCLIB.
//!
//! Nothing here is needed for playing. Only names of albums, artists and songs, and MusicBrainz ids are sent; nothing
//! about the user, their files or their servers. Each service keeps to its own limit of requests, for the whole
//! program, as long as there is one [`Services`]. See docs/ARCHITECTURE.md section 10.

mod coverart;
mod lrc;
mod lrclib;
mod musicbrainz;
mod names;
mod resolve;
mod store;

use std::sync::Arc;
use std::time::Duration;

use rove_net::{ClientConfig, HttpClient, NetError, RateLimiter};

pub use coverart::{Cover, CoverArtArchive, CoverSize};
pub use lrclib::{Lrclib, Song};
pub use musicbrainz::{AlbumInfo, ArtistInfo, Genre, MusicBrainz, Outcome};
pub use resolve::Wanted;
pub use store::{keep_lyrics, kept_lyrics, store_album};

/// Where the services are, and how often each may be asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    pub musicbrainz: String,
    pub cover_art: String,
    pub lrclib: String,
    /// The least time between two requests to MusicBrainz, which allows one per second and blocks those who ask more.
    pub musicbrainz_pause: Duration,
    /// LRCLIB names about 45 requests per minute.
    pub lrclib_pause: Duration,
    /// The Cover Art Archive names no limit. This one is ours, to be polite.
    pub cover_art_pause: Duration,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            musicbrainz: "https://musicbrainz.org/ws/2".to_owned(),
            cover_art: "https://coverartarchive.org".to_owned(),
            lrclib: "https://lrclib.net/api".to_owned(),
            musicbrainz_pause: Duration::from_millis(1_100),
            lrclib_pause: Duration::from_millis(1_400),
            cover_art_pause: Duration::from_millis(500),
        }
    }
}

/// One client for each service.
#[derive(Debug)]
pub struct Services {
    pub musicbrainz: MusicBrainz,
    pub cover_art: CoverArtArchive,
    pub lrclib: Lrclib,
}

impl Services {
    pub fn new(places: &Endpoints) -> Result<Self, NetError> {
        Ok(Self {
            musicbrainz: MusicBrainz::new(
                &places.musicbrainz,
                client("musicbrainz", places.musicbrainz_pause, LIMIT)?,
            ),
            cover_art: CoverArtArchive::new(
                &places.cover_art,
                client("coverartarchive", places.cover_art_pause, LIMIT)?,
            ),
            lrclib: Lrclib::new(
                &places.lrclib,
                client("lrclib", places.lrclib_pause, LYRICS_LIMIT)?,
            ),
        })
    }
}

const LIMIT: Duration = Duration::from_secs(60);
/// Someone is waiting for the lyrics.
const LYRICS_LIMIT: Duration = Duration::from_secs(20);

fn client(alias: &str, pause: Duration, limit: Duration) -> Result<HttpClient, NetError> {
    let mut config = ClientConfig::new(alias);
    config.limiter = Some(Arc::new(RateLimiter::new(pause)));
    config.timeouts.total = limit;
    config.max_connections_per_host = 2;
    config.max_body_bytes = 4 * 1024 * 1024;
    HttpClient::new(config)
}

/// Whether this is a MusicBrainz id. Ids become part of an address, so nothing else may pass.
fn is_mbid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

fn decode<T: serde::de::DeserializeOwned>(answer: &rove_net::Response) -> Result<T, NetError> {
    serde_json::from_slice(answer.body()).map_err(|_| NetError {
        kind: rove_types::ErrorKind::BadResponse,
        retry_after: None,
        status: Some(answer.status()),
        // The message of serde_json would quote the answer.
        detail: rove_types::Redacted::text("unexpected JSON"),
    })
}

/// `None` if the service says that there is no such thing.
fn unless_missing<T>(answer: Result<T, NetError>) -> Result<Option<T>, NetError> {
    match answer {
        Ok(answer) => Ok(Some(answer)),
        Err(error) if error.kind == rove_types::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
