//! Keeping what was found. Nothing of the catalogue itself is changed.

use rove_db::repo::facts::{self, Origin};
use rove_db::{DbError, WriteTx, rusqlite::Connection};
use rove_types::Lyrics;

use crate::musicbrainz::{AlbumInfo, Genre};
use crate::{lrc, names};

/// Stores what MusicBrainz says about an album and its artists. Tell the client afterwards with
/// [`facts::announce`], which can wait until several albums are stored.
pub fn store_album(
    tx: &WriteTx<'_>,
    album: i64,
    info: &AlbumInfo,
    now_ms: i64,
) -> Result<(), DbError> {
    let note = facts::Note {
        origin: Origin::MusicBrainz,
        confidence: info.confidence,
        now_ms,
    };
    facts::put_text(tx, album, facts::RELEASE_GROUP, &info.release_group, note)?;
    if let Some(year) = info.original_year {
        facts::put_year(tx, album, year, note)?;
    }
    if let Some(kind) = &info.release_type {
        facts::put_text(tx, album, facts::RELEASE_TYPE, kind, note)?;
    }
    if let Some(label) = &info.label {
        facts::put_text(tx, album, facts::LABEL, label, note)?;
    }
    facts::put_genres(tx, album, &pairs(&info.genres), note)?;
    let artists = facts::artists_of_album(tx, album)?;
    for found in &info.artists {
        let same = artists.iter().find(|artist| match &artist.mbid {
            Some(mbid) => *mbid == found.mbid,
            None => names::key(&artist.name) == names::key(&found.name),
        });
        if let Some(artist) = same {
            facts::put_text(tx, artist.identity, facts::MBID, &found.mbid, note)?;
            facts::put_genres(tx, artist.identity, &pairs(&found.genres), note)?;
        }
    }
    Ok(())
}

fn pairs(genres: &[Genre]) -> Vec<(&str, u32)> {
    (genres.iter())
        .map(|genre| (genre.name.as_str(), genre.votes))
        .collect()
}

/// Keeps the text that [`crate::Lrclib::lyrics`] found.
pub fn keep_lyrics(tx: &WriteTx<'_>, track: i64, text: &str, now_ms: i64) -> Result<(), DbError> {
    let synced = lrc::parse(text).is_some_and(|lyrics| lyrics.synced);
    facts::put_lyrics(tx, track, Origin::Lrclib, synced, text, now_ms)
}

/// Lyrics that were kept for a recording.
pub fn kept_lyrics(conn: &Connection, track: i64) -> Result<Option<Lyrics>, DbError> {
    let text = facts::lyrics(conn, track, Origin::Lrclib)?;
    Ok(text.and_then(|text| lrc::parse(&text)))
}
