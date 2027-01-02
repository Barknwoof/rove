//! Full-text search over the stored library.
//!
//! The index keeps no copy of the text. `search_ref` links its rows to tracks, albums and artists.

use std::collections::HashSet;

use rove_types::{ItemKind, SourceId};
use rusqlite::{Connection, OptionalExtension, params};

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
    let [tracks, albums, artists] = ranked(conn, &query)?;
    let hidden = hidden_sources(conn)?;
    let shown = |source: &SourceId| !hidden.contains(source.as_str());
    Ok(Results {
        tracks: best(tracks, limits.tracks, |id| {
            Ok(browse::track(conn, id)?.filter(|row| shown(&row.key.source)))
        })?,
        albums: best(albums, limits.albums, |id| {
            Ok(browse::album(conn, id)?.filter(|row| shown(&row.key.source)))
        })?,
        artists: best(artists, limits.artists, |id| {
            Ok(browse::artist(conn, id)?.filter(|row| shown(&row.key.source)))
        })?,
    })
}

/// How well an item matches, where less is better, and its id.
type Hit = (f64, i64);

/// The tracks, albums and artists that match, in no order.
///
/// One or two letters match most of a library, and nearly all the time goes into weighing the matches. So they are
/// weighed once for all kinds, and only the rows that are shown are read.
fn ranked(conn: &Connection, query: &str) -> Result<[Vec<Hit>; 3], DbError> {
    // A hit in the title weighs more than one in the artist, and that more than one in the album.
    let mut statement = conn.prepare_cached(
        "SELECT r.kind, bm25(search, 10.0, 4.0, 2.0), r.entity_id
         FROM search JOIN search_ref r ON r.rowid = search.rowid WHERE search MATCH ?1",
    )?;
    let mut found: [Vec<Hit>; 3] = Default::default();
    let mut rows = statement.query([query])?;
    while let Some(row) = rows.next()? {
        let kind = match row.get_ref(0)?.as_str().unwrap_or_default() {
            "track" => 0,
            "album" => 1,
            "artist" => 2,
            _ => continue,
        };
        found[kind].push((row.get(1)?, row.get(2)?));
    }
    Ok(found)
}

/// The best `limit` of the hits for which `read` finds a row to show.
fn best<T>(
    mut hits: Vec<Hit>,
    limit: u32,
    read: impl Fn(i64) -> Result<Option<T>, DbError>,
) -> Result<Vec<T>, DbError> {
    let limit = limit.min(MAX_PAGE) as usize;
    if limit == 0 {
        return Ok(Vec::new());
    }
    hits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let rows = hits.into_iter().filter_map(|(_, id)| read(id).transpose());
    rows.take(limit).collect()
}

/// The sources that are turned off. Nearly always there are none.
fn hidden_sources(conn: &Connection) -> Result<HashSet<String>, DbError> {
    let mut query = conn.prepare_cached("SELECT uid FROM source WHERE enabled = 0")?;
    let uids = query.query_map([], |row| row.get(0))?;
    Ok(uids.collect::<Result<_, _>>()?)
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
    let stored: Option<i64> = tx
        .prepare_cached("SELECT rowid FROM search_ref WHERE kind = ?1 AND entity_id = ?2")?
        .query_row(params![kind.as_str(), entity_id], |row| row.get(0))
        .optional()?;
    // FTS5 looks for the entry to replace in all its segments, so a new entry is added the short way.
    let (rowid, sql) = match stored {
        Some(rowid) => (
            rowid,
            "INSERT OR REPLACE INTO search(rowid, title, artist, album) VALUES (?1, ?2, ?3, ?4)",
        ),
        None => {
            tx.prepare_cached("INSERT INTO search_ref(kind, entity_id) VALUES (?1, ?2)")?
                .execute(params![kind.as_str(), entity_id])?;
            (
                tx.last_insert_rowid(),
                "INSERT INTO search(rowid, title, artist, album) VALUES (?1, ?2, ?3, ?4)",
            )
        }
    };
    tx.prepare_cached(sql)?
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
