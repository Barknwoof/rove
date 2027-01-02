//! Lyrics from LRCLIB.

use rove_net::{HttpClient, NetError, Request};
use serde::Deserialize;

use crate::names::{key, without_edition};
use crate::resolve::same_artist;
use crate::{decode, lrc, unless_missing};

/// How far the length may be off, as LRCLIB itself has it.
const TOLERANCE_S: f64 = 2.0;

/// The song whose lyrics are wanted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: u64,
}

#[derive(Debug)]
pub struct Lrclib {
    base: String,
    http: HttpClient,
}

impl Lrclib {
    pub(crate) fn new(base: &str, http: HttpClient) -> Self {
        Self {
            base: base.trim_end_matches('/').to_owned(),
            http,
        }
    }

    /// The text in LRC format if there is one with times, or else as plain text. `None` if there is none, which
    /// includes songs without words. That takes one request or two.
    pub async fn lyrics(&self, song: &Song) -> Result<Option<String>, NetError> {
        // Without the length it could be another recording, whose times do not fit.
        if song.title.trim().is_empty() || song.artist.trim().is_empty() || song.duration_ms == 0 {
            return Ok(None);
        }
        let seconds = song.duration_ms.saturating_add(500) / 1_000;
        let mut request = Request::get(&format!("{}/get", self.base))?
            .query("track_name", &*song.title)
            .query("artist_name", &*song.artist)
            .query("duration", seconds.to_string());
        if let Some(album) = &song.album {
            request = request.query("album_name", &**album);
        }
        if let Some(answer) = unless_missing(self.http.send(request).await)? {
            let entry: Entry = decode(&answer)?;
            return Ok(entry.text());
        }
        // The album may be written in another way there.
        let request = Request::get(&format!("{}/search", self.base))?
            .query("track_name", without_edition(&song.title))
            .query("artist_name", &*song.artist);
        let found: Vec<Entry> = decode(&self.http.send(request).await?)?;
        let mut fitting: Vec<Entry> = (found.into_iter())
            .filter(|entry| entry.is_of(song))
            .collect();
        // Stable: among equals, the first is the best.
        fitting.sort_by_key(|entry| entry.synced_lyrics.is_none());
        Ok(fitting.into_iter().find_map(Entry::text))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(default)]
    track_name: Option<String>,
    #[serde(default)]
    artist_name: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    synced_lyrics: Option<String>,
}

impl Entry {
    fn is_of(&self, song: &Song) -> bool {
        let title = key(without_edition(self.track_name.as_deref().unwrap_or("")));
        let artist = key(self.artist_name.as_deref().unwrap_or(""));
        #[allow(clippy::cast_precision_loss)]
        let seconds = song.duration_ms as f64 / 1_000.0;
        let near = (self.duration).is_some_and(|found| (found - seconds).abs() <= TOLERANCE_S);
        near && title == key(without_edition(&song.title))
            && same_artist(&artist, &key(&song.artist)).is_some()
    }

    fn text(self) -> Option<String> {
        if self.instrumental {
            return None;
        }
        [self.synced_lyrics, self.plain_lyrics]
            .into_iter()
            .flatten()
            .find(|text| lrc::parse(text).is_some())
    }
}
