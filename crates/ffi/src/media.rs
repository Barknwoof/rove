//! Finding music, and what belongs to it: covers, lyrics and favourites.

use rove_app::SearchLimits;
use rove_types::{ArtworkRef, ItemKey, ParseIdError};

use crate::core::{RoveCore, source};
use crate::error::CoreError;
use crate::rows::{AlbumRow, ArtistRow, Artwork, TrackRow, convert};

/// Best match first.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SearchResults {
    pub tracks: Vec<TrackRow>,
    pub albums: Vec<AlbumRow>,
    pub artists: Vec<ArtistRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Lyrics {
    /// BCP 47 or ISO 639 code as the source gave it. Absent when unknown.
    pub lang: Option<String>,
    /// True when every line has a start time.
    pub synced: bool,
    pub lines: Vec<LyricLine>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LyricLine {
    pub start_ms: Option<u64>,
    pub text: String,
}

impl From<rove_types::Lyrics> for Lyrics {
    fn from(lyrics: rove_types::Lyrics) -> Self {
        let line = |line: rove_types::LyricLine| LyricLine {
            start_ms: line.start_ms,
            text: line.text,
        };
        Self {
            lang: lyrics.lang,
            synced: lyrics.synced,
            lines: lyrics.lines.into_iter().map(line).collect(),
        }
    }
}

/// The `key` of a row.
pub(crate) fn item(key: String) -> Result<ItemKey, CoreError> {
    ItemKey::try_from(key).map_err(|_: ParseIdError| CoreError::InvalidInput {
        what: "item key".to_owned(),
    })
}

#[uniffi::export]
impl RoveCore {
    /// Finds what has every word of `text`, or words that begin with it, up to `limit` of each kind. It looks in what
    /// is stored here, which includes servers that are away.
    pub async fn search(&self, text: String, limit: u32) -> Result<SearchResults, CoreError> {
        let limits = SearchLimits {
            tracks: limit,
            albums: limit,
            artists: limit,
        };
        // Converted on the core's thread too, as in `page`.
        self.blocking(move |rove| {
            let found = rove.search(&text, limits)?;
            Ok(SearchResults {
                tracks: convert(found.tracks),
                albums: convert(found.albums),
                artists: convert(found.artists),
            })
        })
        .await
    }

    /// The encoded image, about `max_px` wide. Kept on the device, so ask for few different sizes.
    pub async fn artwork(&self, artwork: Artwork, max_px: u32) -> Result<Vec<u8>, CoreError> {
        let artwork = ArtworkRef {
            source: source(&artwork.source_id)?,
            remote_id: artwork.remote_id.into(),
        };
        Ok(self.rove.artwork(artwork, max_px).await?)
    }

    /// Every version that the track's server has, for example one per language. Empty when there are none.
    pub async fn lyrics(&self, track: String) -> Result<Vec<Lyrics>, CoreError> {
        Ok(convert(self.rove.lyrics(item(track)?).await?))
    }

    /// Takes the key of a track, an album or an artist.
    pub async fn is_favourite(&self, key: String) -> Result<bool, CoreError> {
        let item = item(key)?;
        self.blocking(move |rove| rove.is_favourite(&item)).await
    }

    /// Returns once it is stored here. A server is told in the background, if need be after the next start.
    pub async fn set_favourite(&self, key: String, favourite: bool) -> Result<(), CoreError> {
        Ok(self.rove.set_favourite(item(key)?, favourite).await?)
    }
}
