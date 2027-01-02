//! Answers as they come over the wire.
//!
//! Servers differ in small ways: numbers as text, ids as numbers, `null` for an empty list. One odd
//! field must not cost the user the whole library, so a value of the wrong type counts as absent.

use serde::de::{Deserializer, IgnoredAny};
use serde::{Deserialize, de::DeserializeOwned};

#[derive(Deserialize)]
pub(crate) struct Envelope {
    #[serde(rename = "subsonic-response")]
    pub reply: Reply,
}

/// The common part, and the payload of every call that Rove makes.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Reply {
    #[serde(deserialize_with = "text")]
    pub status: Option<String>,
    /// The server's product name.
    #[serde(rename = "type", deserialize_with = "text")]
    pub product: Option<String>,
    #[serde(deserialize_with = "text")]
    pub server_version: Option<String>,
    #[serde(deserialize_with = "flag")]
    pub open_subsonic: bool,
    pub error: Option<Failure>,
    pub open_subsonic_extensions: Option<Vec<Extension>>,
    pub scan_status: Option<ScanStatus>,
    pub search_result3: Option<SearchResult>,
    pub artists: Option<Artists>,
    pub album_list2: Option<AlbumList>,
    pub artist: Option<Artist>,
    pub album: Option<Album>,
    pub song: Option<Song>,
    pub playlists: Option<PlaylistList>,
    pub playlist: Option<Playlist>,
    pub lyrics_list: Option<LyricsList>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct ScanStatus {
    #[serde(deserialize_with = "flag")]
    pub scanning: bool,
    #[serde(deserialize_with = "number")]
    pub count: Option<i64>,
    /// Not in the original API. Navidrome and others add it.
    #[serde(deserialize_with = "text")]
    pub last_scan: Option<String>,
}

/// The server's own message is left out, because it can name the user.
#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Failure {
    #[serde(deserialize_with = "number")]
    pub code: Option<i64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Extension {
    #[serde(deserialize_with = "text")]
    pub name: Option<String>,
    #[serde(deserialize_with = "list")]
    pub versions: Vec<u32>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct SearchResult {
    #[serde(deserialize_with = "list")]
    pub artist: Vec<Artist>,
    #[serde(deserialize_with = "list")]
    pub album: Vec<Album>,
    #[serde(deserialize_with = "list")]
    pub song: Vec<Song>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Artists {
    #[serde(deserialize_with = "list")]
    pub index: Vec<ArtistIndex>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct ArtistIndex {
    #[serde(deserialize_with = "list")]
    pub artist: Vec<Artist>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct AlbumList {
    #[serde(deserialize_with = "list")]
    pub album: Vec<Album>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Artist {
    #[serde(deserialize_with = "text")]
    pub id: Option<String>,
    #[serde(deserialize_with = "text")]
    pub name: Option<String>,
    #[serde(deserialize_with = "text")]
    pub sort_name: Option<String>,
    #[serde(deserialize_with = "text")]
    pub music_brainz_id: Option<String>,
    #[serde(deserialize_with = "text")]
    pub cover_art: Option<String>,
    #[serde(deserialize_with = "text")]
    pub starred: Option<String>,
    #[serde(deserialize_with = "number")]
    pub user_rating: Option<i64>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Album {
    #[serde(deserialize_with = "text")]
    pub id: Option<String>,
    #[serde(deserialize_with = "text")]
    pub name: Option<String>,
    #[serde(deserialize_with = "text")]
    pub sort_name: Option<String>,
    #[serde(deserialize_with = "text")]
    pub artist: Option<String>,
    #[serde(deserialize_with = "text")]
    pub display_artist: Option<String>,
    #[serde(deserialize_with = "text")]
    pub artist_id: Option<String>,
    #[serde(deserialize_with = "list")]
    pub artists: Vec<Artist>,
    #[serde(deserialize_with = "text")]
    pub cover_art: Option<String>,
    #[serde(deserialize_with = "number")]
    pub year: Option<i64>,
    pub original_release_date: Option<Date>,
    #[serde(deserialize_with = "list")]
    pub release_types: Vec<String>,
    #[serde(deserialize_with = "flag")]
    pub is_compilation: bool,
    #[serde(deserialize_with = "list")]
    pub record_labels: Vec<Named>,
    #[serde(deserialize_with = "text")]
    pub music_brainz_id: Option<String>,
    #[serde(deserialize_with = "text")]
    pub created: Option<String>,
    #[serde(deserialize_with = "text")]
    pub starred: Option<String>,
    #[serde(deserialize_with = "number")]
    pub user_rating: Option<i64>,
    /// Only in the answer for one album.
    #[serde(deserialize_with = "list")]
    pub song: Vec<Song>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Song {
    #[serde(deserialize_with = "text")]
    pub id: Option<String>,
    #[serde(deserialize_with = "flag")]
    pub is_dir: bool,
    #[serde(deserialize_with = "flag")]
    pub is_video: bool,
    #[serde(deserialize_with = "text")]
    pub title: Option<String>,
    #[serde(deserialize_with = "text")]
    pub sort_name: Option<String>,
    #[serde(deserialize_with = "text")]
    pub album: Option<String>,
    #[serde(deserialize_with = "text")]
    pub album_id: Option<String>,
    #[serde(deserialize_with = "text")]
    pub artist: Option<String>,
    #[serde(deserialize_with = "text")]
    pub display_artist: Option<String>,
    #[serde(deserialize_with = "text")]
    pub artist_id: Option<String>,
    #[serde(deserialize_with = "list")]
    pub artists: Vec<Artist>,
    #[serde(deserialize_with = "list")]
    pub contributors: Vec<Contributor>,
    #[serde(deserialize_with = "number")]
    pub track: Option<i64>,
    #[serde(deserialize_with = "number")]
    pub disc_number: Option<i64>,
    #[serde(deserialize_with = "number")]
    pub year: Option<i64>,
    #[serde(deserialize_with = "text")]
    pub genre: Option<String>,
    #[serde(deserialize_with = "list")]
    pub genres: Vec<Named>,
    #[serde(deserialize_with = "list")]
    pub moods: Vec<String>,
    /// Seconds.
    #[serde(deserialize_with = "float")]
    pub duration: Option<f64>,
    #[serde(deserialize_with = "number")]
    pub size: Option<i64>,
    #[serde(deserialize_with = "text")]
    pub suffix: Option<String>,
    #[serde(deserialize_with = "number")]
    pub bit_rate: Option<i64>,
    #[serde(deserialize_with = "number")]
    pub bit_depth: Option<i64>,
    #[serde(deserialize_with = "number")]
    pub sampling_rate: Option<i64>,
    #[serde(deserialize_with = "number")]
    pub channel_count: Option<i64>,
    #[serde(deserialize_with = "number")]
    pub bpm: Option<i64>,
    #[serde(deserialize_with = "text")]
    pub music_brainz_id: Option<String>,
    pub replay_gain: Option<ReplayGain>,
    #[serde(deserialize_with = "text")]
    pub created: Option<String>,
    #[serde(deserialize_with = "text")]
    pub starred: Option<String>,
    #[serde(deserialize_with = "number")]
    pub user_rating: Option<i64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct PlaylistList {
    #[serde(deserialize_with = "list")]
    pub playlist: Vec<Playlist>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Playlist {
    #[serde(deserialize_with = "text")]
    pub id: Option<String>,
    #[serde(deserialize_with = "text")]
    pub name: Option<String>,
    #[serde(deserialize_with = "text")]
    pub comment: Option<String>,
    #[serde(deserialize_with = "text")]
    pub owner: Option<String>,
    /// OpenSubsonic, and only from newer servers.
    #[serde(deserialize_with = "maybe_flag")]
    pub readonly: Option<bool>,
    #[serde(deserialize_with = "maybe_flag")]
    pub public: Option<bool>,
    #[serde(deserialize_with = "number")]
    pub song_count: Option<i64>,
    #[serde(deserialize_with = "text")]
    pub changed: Option<String>,
    #[serde(deserialize_with = "text")]
    pub cover_art: Option<String>,
    /// Only in the answer for one playlist.
    #[serde(deserialize_with = "list")]
    pub entry: Vec<Song>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct LyricsList {
    #[serde(deserialize_with = "list")]
    pub structured_lyrics: Vec<StructuredLyrics>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct StructuredLyrics {
    #[serde(deserialize_with = "text")]
    pub lang: Option<String>,
    #[serde(deserialize_with = "flag")]
    pub synced: bool,
    /// Milliseconds. Above zero, the lines come sooner.
    #[serde(deserialize_with = "number")]
    pub offset: Option<i64>,
    #[serde(deserialize_with = "list")]
    pub line: Vec<LyricsLine>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct LyricsLine {
    #[serde(deserialize_with = "number")]
    pub start: Option<i64>,
    #[serde(deserialize_with = "text")]
    pub value: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Contributor {
    #[serde(deserialize_with = "text")]
    pub role: Option<String>,
    pub artist: Option<Artist>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Named {
    #[serde(deserialize_with = "text")]
    pub name: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Date {
    #[serde(deserialize_with = "number")]
    pub year: Option<i64>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct ReplayGain {
    #[serde(deserialize_with = "float")]
    pub track_gain: Option<f64>,
    #[serde(deserialize_with = "float")]
    pub track_peak: Option<f64>,
    #[serde(deserialize_with = "float")]
    pub album_gain: Option<f64>,
    #[serde(deserialize_with = "float")]
    pub album_peak: Option<f64>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Loose {
    Flag(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Other(IgnoredAny),
}

/// Text that is not empty. Empty is how OpenSubsonic servers say "not set".
fn text<'de, D: Deserializer<'de>>(source: D) -> Result<Option<String>, D::Error> {
    Ok(match Loose::deserialize(source)? {
        Loose::Text(text) if !text.trim().is_empty() => Some(text),
        Loose::Int(number) => Some(number.to_string()),
        _ => None,
    })
}

fn number<'de, D: Deserializer<'de>>(source: D) -> Result<Option<i64>, D::Error> {
    Ok(match Loose::deserialize(source)? {
        Loose::Int(number) => Some(number),
        // Saturates, and the callers check the range.
        Loose::Float(number) => Some(number as i64),
        Loose::Text(text) => text.trim().parse().ok(),
        _ => None,
    })
}

fn float<'de, D: Deserializer<'de>>(source: D) -> Result<Option<f64>, D::Error> {
    let number = match Loose::deserialize(source)? {
        Loose::Int(number) => Some(number as f64),
        Loose::Float(number) => Some(number),
        Loose::Text(text) => text.trim().parse().ok(),
        _ => None,
    };
    Ok(number.filter(|number| number.is_finite()))
}

fn flag<'de, D: Deserializer<'de>>(source: D) -> Result<bool, D::Error> {
    Ok(maybe_flag(source)?.unwrap_or(false))
}

fn maybe_flag<'de, D: Deserializer<'de>>(source: D) -> Result<Option<bool>, D::Error> {
    Ok(match Loose::deserialize(source)? {
        Loose::Flag(flag) => Some(flag),
        Loose::Text(text) => Some(text.eq_ignore_ascii_case("true")),
        _ => None,
    })
}

fn list<'de, D, T>(source: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(Option::deserialize(source)?.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_values_count_as_absent_and_keep_the_rest() {
        let song: Song = serde_json::from_str(
            r#"{"id": 42, "title": "A", "year": "1999", "track": 3.0, "duration": 12.5,
                "size": {"odd": [1]}, "isDir": "true", "artists": null, "genre": "", "album": null,
                "replayGain": {"trackGain": "-3.5", "trackPeak": "NaN"}, "unknown": [[]]}"#,
        )
        .expect("read");
        assert_eq!(song.id.as_deref(), Some("42"));
        assert_eq!((song.year, song.track), (Some(1999), Some(3)));
        assert_eq!(song.duration, Some(12.5));
        assert!(song.is_dir && song.size.is_none() && song.artists.is_empty());
        assert!(song.genre.is_none() && song.album.is_none());
        let gain = song.replay_gain.expect("present");
        assert_eq!((gain.track_gain, gain.track_peak), (Some(-3.5), None));
    }
}
