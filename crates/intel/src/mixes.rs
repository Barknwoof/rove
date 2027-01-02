//! Playlists that Rove makes from the library and the listening history, without a server.
//!
//! All mixes come from one read of the library and are stored like playlists. What is drawn by lot depends only on the
//! day and the track, so making the mixes again on the same day moves no more than what really changed.

mod draw;
mod library;
mod make;

use rove_db::repo::{mixes, plays};
use rove_db::{DbError, WriteTx, rusqlite::Connection};
use rove_types::ArtworkRef;
use serde::{Deserialize, Serialize};

use library::Library;

/// Raise it when the way mixes are made changes, so that stored ones are made again.
const METHOD: u32 = 1;
const DAY_MS: i64 = 24 * 60 * 60_000;
const MINUTE_MS: i64 = 60_000;

/// What a mix is. The order is the one in which clients show them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MixKind {
    /// What the listener likes, with unheard songs near it.
    ForYou,
    /// Heard to the end most often in the last 30 days.
    OnRepeat,
    /// Unheard songs near what the listener likes.
    Discovery,
    RecentlyAdded,
    /// Liked once, and not heard for half a year.
    ForgottenFavourites,
    MostPlayed,
    UnfinishedAlbums,
    /// Whole albums, drawn by lot.
    RandomAlbums,
    /// Songs of an artist and others like them, by the artist's identity.
    Artist(i64),
    /// By [`Song::genres`](mixes::Song::genres).
    Genre(i64),
    /// By its first year.
    Decade(i32),
}

impl MixKind {
    fn code(self) -> String {
        match self {
            Self::ForYou => "for-you".to_owned(),
            Self::OnRepeat => "on-repeat".to_owned(),
            Self::Discovery => "discovery".to_owned(),
            Self::RecentlyAdded => "recently-added".to_owned(),
            Self::ForgottenFavourites => "forgotten-favourites".to_owned(),
            Self::MostPlayed => "most-played".to_owned(),
            Self::UnfinishedAlbums => "unfinished-albums".to_owned(),
            Self::RandomAlbums => "random-albums".to_owned(),
            Self::Artist(identity) => format!("artist:{identity}"),
            Self::Genre(id) => format!("genre:{id}"),
            Self::Decade(year) => format!("decade:{year}"),
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        if let Some((kind, about)) = code.split_once(':') {
            return match kind {
                "artist" => about.parse().ok().map(Self::Artist),
                "genre" => about.parse().ok().map(Self::Genre),
                "decade" => about.parse().ok().map(Self::Decade),
                _ => None,
            };
        }
        let fixed = [
            Self::ForYou,
            Self::OnRepeat,
            Self::Discovery,
            Self::RecentlyAdded,
            Self::ForgottenFavourites,
            Self::MostPlayed,
            Self::UnfinishedAlbums,
            Self::RandomAlbums,
        ];
        fixed.into_iter().find(|kind| kind.code() == code)
    }

    /// Like the order of the variants, but without the numbers, which say nothing to people.
    fn place(self) -> (u8, i32) {
        match self {
            Self::ForYou => (0, 0),
            Self::OnRepeat => (1, 0),
            Self::Discovery => (2, 0),
            Self::RecentlyAdded => (3, 0),
            Self::ForgottenFavourites => (4, 0),
            Self::MostPlayed => (5, 0),
            Self::UnfinishedAlbums => (6, 0),
            Self::RandomAlbums => (7, 0),
            Self::Artist(_) => (8, 0),
            Self::Genre(_) => (9, 0),
            Self::Decade(year) => (10, year.saturating_neg()),
        }
    }
}

/// Why a track is in a mix. Clients turn it into words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Heard to the end this often.
    Played {
        times: u32,
    },
    Favourite,
    /// Played before, and then not for a long time.
    PlayedButQuiet {
        plays: u32,
        days_silent: u32,
    },
    FromDecade(i32),
    UnfinishedAlbum {
        done: u32,
        of: u32,
    },
    /// By, or with, this artist.
    SharesArtist(String),
    SharesGenre(String),
    /// Heard in the same sessions as the artist of the mix.
    HeardTogether {
        sessions: u32,
    },
    Added {
        days_ago: u32,
    },
    ByLot,
}

/// A mix as clients list it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MixRow {
    /// Works wherever the id of a playlist does for reading and playing.
    pub id: i64,
    pub kind: MixKind,
    /// The name of the artist or genre it is about. Empty for other kinds.
    pub subject: String,
    pub updated_ms: i64,
    pub track_count: u32,
    /// Up to four different covers.
    pub artwork: Vec<ArtworkRef>,
}

/// The stored mixes, in the order to show them.
pub fn list(conn: &Connection) -> Result<Vec<MixRow>, DbError> {
    let mut rows: Vec<MixRow> = mixes::list(conn)?
        .into_iter()
        // An older or newer Rove may have stored kinds that this one does not know.
        .filter_map(|mix| {
            Some(MixRow {
                id: mix.id,
                kind: MixKind::from_code(&mix.code)?,
                subject: mix.subject,
                updated_ms: mix.updated_ms,
                track_count: mix.track_count,
                artwork: mix.artwork,
            })
        })
        .collect();
    rows.sort_by_cached_key(|row| (row.kind.place(), row.subject.to_lowercase(), row.id));
    Ok(rows)
}

/// Why each track of a mix is in it, in the order of its tracks.
pub fn reasons(conn: &Connection, id: i64) -> Result<Vec<Option<Reason>>, DbError> {
    let stored = mixes::reasons(conn, id)?.into_iter();
    Ok(stored
        .map(|json| serde_json::from_str(&json?).ok())
        .collect())
}

/// Mixes that were made and are not stored yet.
pub struct Fresh {
    made_from: String,
    mixes: Vec<mixes::NewMix>,
}

/// Makes all mixes. `None` if the stored ones are still right: nothing changed, and it is the same day.
///
/// It reads the whole library, so call it where nothing waits for it.
pub fn prepare(conn: &Connection, now_ms: i64) -> Result<Option<Fresh>, DbError> {
    let offset_ms = i64::from(plays::utc_offset_min(conn, now_ms)?) * MINUTE_MS;
    let day = now_ms.saturating_add(offset_ms).div_euclid(DAY_MS);
    let made_from = format!("{METHOD} {day} {}", mixes::state(conn)?);
    if mixes::made_from(conn)?.as_ref() == Some(&made_from) {
        return Ok(None);
    }
    let today = Today {
        now_ms,
        start_ms: day.saturating_mul(DAY_MS).saturating_sub(offset_ms),
        day,
    };
    let library = Library::read(conn, today)?;
    let mixes = make::all(&library)
        .into_iter()
        .map(|mix| mixes::NewMix {
            code: mix.kind.code(),
            subject: mix.subject,
            tracks: mix.picks.into_iter().map(stored).collect(),
        })
        .collect();
    Ok(Some(Fresh { made_from, mixes }))
}

fn stored((track, reason): (i64, Reason)) -> (i64, String) {
    // A reason is a plain enum with numbers and names, for which this cannot fail.
    (track, serde_json::to_string(&reason).unwrap_or_default())
}

/// Stores the mixes in place of the old ones.
pub fn store(tx: &WriteTx<'_>, fresh: &Fresh, now_ms: i64) -> Result<(), DbError> {
    mixes::replace(tx, &fresh.mixes, &fresh.made_from, now_ms)
}

#[derive(Clone, Copy, Debug)]
struct Today {
    now_ms: i64,
    /// Midnight for the listener.
    start_ms: i64,
    /// Since 1970-01-01.
    day: i64,
}

/// A mix as it is made.
struct Mix {
    kind: MixKind,
    subject: String,
    /// Ids of tracks.
    picks: Vec<(i64, Reason)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_is_read_back_from_its_code() {
        for kind in [
            MixKind::ForYou,
            MixKind::OnRepeat,
            MixKind::Discovery,
            MixKind::RecentlyAdded,
            MixKind::ForgottenFavourites,
            MixKind::MostPlayed,
            MixKind::UnfinishedAlbums,
            MixKind::RandomAlbums,
            MixKind::Artist(7),
            MixKind::Genre(8),
            MixKind::Decade(1990),
        ] {
            assert_eq!(MixKind::from_code(&kind.code()), Some(kind));
        }
        assert_eq!(MixKind::from_code("mood:3"), None);
        assert_eq!(MixKind::from_code("artist:x"), None);
    }
}
