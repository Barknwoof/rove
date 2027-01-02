//! Domain records as a source describes them.
//!
//! Times are Unix milliseconds in UTC (`i64`). Durations and positions are milliseconds (`u64`).

use std::sync::Arc;

use crate::ids::{ArtworkRef, ItemKey};

/// A user rating from 1 to 5. "Not rated" is `Option::None`, never zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rating(u8);

impl Rating {
    /// Returns `None` outside 1 to 5. Servers send 0 for "not rated", which also becomes `None`.
    pub const fn new(stars: u8) -> Option<Self> {
        if stars >= 1 && stars <= 5 {
            Some(Self(stars))
        } else {
            None
        }
    }

    pub const fn stars(self) -> u8 {
        self.0
    }
}

/// How an artist took part in a track or album.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CreditRole {
    /// The artist shown for the track or album.
    Main,
    Composer,
    Conductor,
    Lyricist,
    Performer,
    Producer,
    Remixer,
    /// A role the source names but Rove does not treat specially.
    Other,
}

impl CreditRole {
    /// Stable name stored in the database.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Composer => "composer",
            Self::Conductor => "conductor",
            Self::Lyricist => "lyricist",
            Self::Performer => "performer",
            Self::Producer => "producer",
            Self::Remixer => "remixer",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtistCredit {
    /// Absent when the source gives only a name.
    pub key: Option<ItemKey>,
    pub name: String,
    pub role: CreditRole,
}

/// The album a track belongs to, as the track itself states it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumRef {
    pub key: ItemKey,
    pub title: String,
}

/// Technical facts about the stored file. Everything is optional because servers omit fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioFormat {
    /// Lower-case codec name, for example `flac` or `mp3`.
    pub codec: Option<String>,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate_hz: Option<u32>,
    pub bit_depth: Option<u16>,
    pub channels: Option<u16>,
    pub size_bytes: Option<u64>,
}

/// ReplayGain values: gains in decibels, peaks as linear sample values.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReplayGain {
    pub track_gain: Option<f64>,
    pub track_peak: Option<f64>,
    pub album_gain: Option<f64>,
    pub album_peak: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub key: ItemKey,
    pub title: String,
    /// Text to sort by when it differs from the title, for example without a leading article.
    pub sort_title: Option<String>,
    /// The artist line exactly as it should be shown.
    pub artist_text: String,
    pub credits: Vec<ArtistCredit>,
    pub album: Option<AlbumRef>,
    /// Starts at 1. Sources without disc numbers use 1.
    pub disc: u32,
    pub number: Option<u32>,
    /// Zero when the source does not know. Such a track is never matched by title.
    pub duration_ms: u64,
    pub year: Option<i32>,
    pub format: AudioFormat,
    pub bpm: Option<u32>,
    pub replay_gain: ReplayGain,
    pub genres: Vec<String>,
    pub moods: Vec<String>,
    pub recording_mbid: Option<String>,
    /// Path relative to the library root, when the source reveals it.
    pub path: Option<String>,
    pub modified_ms: Option<i64>,
    pub added_ms: Option<i64>,
    pub starred_ms: Option<i64>,
    pub rating: Option<Rating>,
}

impl Track {
    /// A track with only the required fields. Fill in the rest with struct update syntax.
    pub fn new(key: ItemKey, title: impl Into<String>, artist_text: impl Into<String>) -> Self {
        Self {
            key,
            title: title.into(),
            sort_title: None,
            artist_text: artist_text.into(),
            credits: Vec::new(),
            album: None,
            disc: 1,
            number: None,
            duration_ms: 0,
            year: None,
            format: AudioFormat::default(),
            bpm: None,
            replay_gain: ReplayGain::default(),
            genres: Vec::new(),
            moods: Vec::new(),
            recording_mbid: None,
            path: None,
            modified_ms: None,
            added_ms: None,
            starred_ms: None,
            rating: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Album {
    pub key: ItemKey,
    pub title: String,
    pub sort_title: Option<String>,
    pub artist_text: String,
    pub credits: Vec<ArtistCredit>,
    pub year: Option<i32>,
    /// Year of the first release, when the source tells it apart from this edition.
    pub original_year: Option<i32>,
    /// Lower-case release type, for example `album`, `ep` or `single`.
    pub release_type: Option<String>,
    pub compilation: bool,
    pub label: Option<String>,
    /// How many tracks the release has, which can exceed the tracks held.
    pub track_total: Option<u32>,
    pub release_mbid: Option<String>,
    pub artwork: Option<ArtworkRef>,
    pub added_ms: Option<i64>,
    pub starred_ms: Option<i64>,
    pub rating: Option<Rating>,
}

impl Album {
    /// An album with only the required fields. Fill in the rest with struct update syntax.
    pub fn new(key: ItemKey, title: impl Into<String>, artist_text: impl Into<String>) -> Self {
        Self {
            key,
            title: title.into(),
            sort_title: None,
            artist_text: artist_text.into(),
            credits: Vec::new(),
            year: None,
            original_year: None,
            release_type: None,
            compilation: false,
            label: None,
            track_total: None,
            release_mbid: None,
            artwork: None,
            added_ms: None,
            starred_ms: None,
            rating: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artist {
    pub key: ItemKey,
    pub name: String,
    pub sort_name: Option<String>,
    pub artist_mbid: Option<String>,
    pub artwork: Option<ArtworkRef>,
    pub starred_ms: Option<i64>,
    pub rating: Option<Rating>,
}

impl Artist {
    /// An artist with only the required fields. Fill in the rest with struct update syntax.
    pub fn new(key: ItemKey, name: impl Into<String>) -> Self {
        Self {
            key,
            name: name.into(),
            sort_name: None,
            artist_mbid: None,
            artwork: None,
            starred_ms: None,
            rating: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Genre {
    pub key: ItemKey,
    pub name: String,
    pub track_count: Option<u32>,
    pub album_count: Option<u32>,
}

/// A playlist's header. Its tracks are fetched separately.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playlist {
    pub key: ItemKey,
    pub name: String,
    pub comment: Option<String>,
    pub track_count: Option<u32>,
    pub updated_ms: Option<i64>,
    /// False when this account may read the playlist but not change it.
    pub editable: bool,
    /// Whether the other accounts of the server see it. `None` if the server does not say.
    pub public: Option<bool>,
    pub artwork: Option<ArtworkRef>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricLine {
    /// Absent for lyrics without timing.
    pub start_ms: Option<u64>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lyrics {
    /// BCP 47 or ISO 639 code as the source gave it. Absent when unknown.
    pub lang: Option<String>,
    /// True when every line has a start time.
    pub synced: bool,
    pub lines: Vec<LyricLine>,
}

/// One item of a source's catalogue. Boxed, because a track is far larger than an artist.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Track(Box<Track>),
    Album(Box<Album>),
    Artist(Box<Artist>),
}

impl Item {
    pub fn key(&self) -> &ItemKey {
        match self {
            Self::Track(track) => &track.key,
            Self::Album(album) => &album.key,
            Self::Artist(artist) => &artist.key,
        }
    }
}

/// Something a server says it supports, with the versions it offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capability {
    pub name: Arc<str>,
    pub versions: Vec<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratings_stay_in_range() {
        assert_eq!(Rating::new(0), None);
        assert_eq!(Rating::new(6), None);
        assert_eq!(Rating::new(5).map(Rating::stars), Some(5));
    }
}
