//! Full-text search over the stored library.
//!
//! The index keeps no copy of the text. `search_ref` links its rows to tracks, albums and artists.

use rove_types::ItemKind;
use rusqlite::{Connection, params};

use crate::repo::browse::{self, AlbumRow, ArtistRow, MAX_PAGE, TrackRow};
use crate::{DbError, WriteTx};

/// Words beyond this many are ignored.
const MAX_WORDS: usize = 16;

/// The most results wanted for each kind. Zero leaves a kind out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub tracks: u32,
    pub albums: u32,
    pub artists: u32,
}

/// Best match first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    pub tracks: Vec<TrackRow>,
    pub albums: Vec<AlbumRow>,
    pub artists: Vec<ArtistRow>,
}

/// Finds items that contain every word of `text`, or words that begin with it.
///
/// Case and accents do not matter. Any text is safe: nothing in it acts as a search operator. Text
/// without a letter or digit finds nothing.
pub fn search(conn: &Connection, text: &str, limits: Limits) -> Result<Results, DbError> {
    let Some(query) = match_expression(text) else {
        return Ok(Results::default());
    };
    let mut results = Results::default();
    for id in ids(conn, "track", &query, limits.tracks)? {
        results.tracks.extend(browse::track(conn, id)?);
    }
    for id in ids(conn, "album", &query, limits.albums)? {
        results.albums.extend(browse::album(conn, id)?);
    }
    for id in ids(conn, "artist", &query, limits.artists)? {
        results.artists.extend(browse::artist(conn, id)?);
    }
    Ok(results)
}

fn ids(conn: &Connection, table: &str, query: &str, limit: u32) -> Result<Vec<i64>, DbError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    // A hit in the title weighs more than one in the artist, and that more than one in the album.
    let mut statement = conn.prepare_cached(&format!(
        "SELECT r.entity_id FROM search JOIN search_ref r ON r.rowid = search.rowid
         JOIN {table} e ON e.id = r.entity_id JOIN source s ON s.id = e.source_id
         WHERE search MATCH ?1 AND r.kind = '{table}' AND s.enabled = 1
         ORDER BY bm25(search, 10.0, 4.0, 2.0), r.entity_id LIMIT ?2"
    ))?;
    let ids = statement
        .query_map(params![query, limit.min(MAX_PAGE)], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(ids)
}

/// Turns typed text into an FTS5 expression, or `None` when there is nothing to look for.
///
/// Each word becomes a quoted string, in which FTS5 knows no operators and only the quote itself
/// needs escaping, by doubling. The star after it is ours and asks for a prefix match.
fn match_expression(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .take(MAX_WORDS)
        .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
        .collect();
    if words.is_empty() {
        None
    } else {
        Some(words.join(" "))
    }
}

/// Adds or replaces one entry.
pub(crate) fn index(
    tx: &WriteTx<'_>,
    kind: ItemKind,
    entity_id: i64,
    title: &str,
    artist: &str,
    album: &str,
) -> Result<(), DbError> {
    // The empty update makes RETURNING give the id of an existing row too.
    let rowid: i64 = tx
        .prepare_cached(
            "INSERT INTO search_ref(kind, entity_id) VALUES (?1, ?2)
             ON CONFLICT(kind, entity_id) DO UPDATE SET kind = kind RETURNING rowid",
        )?
        .query_row(params![kind.as_str(), entity_id], |row| row.get(0))?;
    tx.prepare_cached(
        "INSERT OR REPLACE INTO search(rowid, title, artist, album) VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![rowid, title, artist, album])?;
    Ok(())
}

/// Brings an album's tracks up to date after the album got another title.
pub(crate) fn index_tracks_of(tx: &WriteTx<'_>, album: i64, title: &str) -> Result<(), DbError> {
    tx.prepare_cached(
        "INSERT OR REPLACE INTO search(rowid, title, artist, album)
         SELECT r.rowid, t.title, t.artist_text, ?2 FROM track t
         JOIN search_ref r ON r.kind = 'track' AND r.entity_id = t.id WHERE t.album_id = ?1",
    )?
    .execute(params![album, title])?;
    Ok(())
}
