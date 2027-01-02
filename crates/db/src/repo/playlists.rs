//! Playlists of servers, and the tracks in them.

use std::collections::HashSet;

use rove_types::{ArtworkRef, ItemKey, ItemKind, Playlist, SourceId, Track};
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::browse::{self, MAX_PAGE, Page, Rows, TrackRow};
use super::catalogue::artwork_row;
use super::revision;
use super::sources::{self, read_id};
use super::text::sort_text;
use crate::{DbError, WriteTx};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistRow {
    pub id: i64,
    pub key: ItemKey,
    pub name: String,
    pub comment: Option<String>,
    /// Those that are in the library.
    pub track_count: u32,
    /// False when this account may not change it.
    pub editable: bool,
    pub artwork: Option<ArtworkRef>,
}

/// What tells whether a stored playlist is still like the one on the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub remote_id: String,
    /// Zero when the server does not say.
    pub updated_ms: i64,
    pub remote_count: Option<u32>,
    /// False when a track of it has left the catalogue. It may be back under another identity.
    pub complete: bool,
}

pub fn stamps(conn: &Connection, source: &SourceId) -> Result<Vec<Stamp>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT p.remote_id, p.updated_ms, p.remote_count,
           NOT EXISTS (SELECT 1 FROM playlist_item i WHERE i.playlist_id = p.id AND i.track_id IS NULL)
         FROM playlist p
         JOIN source s ON s.id = p.source_id WHERE s.uid = ?1",
    )?;
    let rows = query.query_map([source.as_str()], |row| {
        Ok(Stamp {
            remote_id: row.get(0)?,
            updated_ms: row.get(1)?,
            remote_count: row.get(2)?,
            complete: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Stores a playlist with its tracks. Those that are not in the catalogue are left out, so store them first.
pub fn store(
    tx: &WriteTx<'_>,
    source: &SourceId,
    playlist: &Playlist,
    tracks: &[Track],
) -> Result<(), DbError> {
    let source_row = sources::row_id(tx, source)?;
    let id = write_header(tx, source, source_row, playlist)?;
    set_tracks(tx, id, source, tracks)
}

/// Replaces the tracks of a playlist. See [`store`].
pub fn set_tracks(
    tx: &WriteTx<'_>,
    id: i64,
    source: &SourceId,
    tracks: &[Track],
) -> Result<(), DbError> {
    let source_row = sources::row_id(tx, source)?;
    tx.prepare_cached("DELETE FROM playlist_item WHERE playlist_id = ?1")?
        .execute([id])?;
    let mut insert = tx.prepare_cached(
        "INSERT INTO playlist_item(playlist_id, position, identity_id, track_id, title, artist)
         SELECT ?1, ?2, t.identity_id, t.id, ?3, ?4 FROM track t
         WHERE t.source_id = ?5 AND t.remote_id = ?6",
    )?;
    for (position, track) in (0_i64..).zip(tracks) {
        insert.execute(params![
            id,
            position,
            track.title,
            track.artist_text,
            source_row,
            &*track.key.remote_id
        ])?;
    }
    revision::bump(tx, &[ItemKind::Playlist].into())
}

/// Ends a run: renames what was only renamed, removes playlists that are not in `all`, and finds the tracks again that
/// had left the catalogue. Those in `except` stay as they are.
pub fn finish(
    tx: &WriteTx<'_>,
    source: &SourceId,
    all: &[Playlist],
    except: &HashSet<ItemKey>,
) -> Result<(), DbError> {
    let source_row = sources::row_id(tx, source)?;
    let except: HashSet<&str> = except.iter().map(|key| &*key.remote_id).collect();
    for old in stamps(tx, source)? {
        if except.contains(&*old.remote_id) {
            continue;
        }
        match all
            .iter()
            .find(|list| *list.key.remote_id == *old.remote_id)
        {
            Some(list) => drop(write_header(tx, source, source_row, list)?),
            None => {
                tx.prepare_cached("DELETE FROM playlist WHERE source_id = ?1 AND remote_id = ?2")?
                    .execute(params![source_row, old.remote_id])?;
            }
        }
    }
    tx.execute(
        "UPDATE playlist_item SET track_id = (SELECT min(t.id) FROM track t
           WHERE t.identity_id = playlist_item.identity_id AND t.source_id = ?1)
         WHERE track_id IS NULL AND playlist_id IN (SELECT id FROM playlist WHERE source_id = ?1)",
        [source_row],
    )?;
    revision::bump(tx, &[ItemKind::Playlist].into())
}

fn write_header(
    tx: &WriteTx<'_>,
    source: &SourceId,
    source_row: i64,
    playlist: &Playlist,
) -> Result<i64, DbError> {
    if playlist.key.source != *source || playlist.key.kind != ItemKind::Playlist {
        return Err(DbError::Invalid("playlist key"));
    }
    let artwork = artwork_row(tx, source, playlist.artwork.as_ref())?;
    let remote_id = &*playlist.key.remote_id;
    let id = tx
        .prepare_cached(
            "INSERT INTO playlist(uid, source_id, remote_id, kind, name, updated_ms, comment,
               editable, remote_count, artwork_id)
             VALUES (?1, ?2, ?3, 'manual', ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(source_id, remote_id) DO UPDATE SET name = excluded.name,
               updated_ms = excluded.updated_ms, comment = excluded.comment,
               editable = excluded.editable, remote_count = excluded.remote_count,
               artwork_id = excluded.artwork_id
             RETURNING id",
        )?
        .query_row(
            params![
                format!("{source} {remote_id}"),
                source_row,
                remote_id,
                playlist.name,
                playlist.updated_ms.unwrap_or(0),
                playlist.comment,
                playlist.editable,
                playlist.track_count,
                artwork
            ],
            |row| row.get(0),
        )?;
    Ok(id)
}

const PLAYLIST: &str =
    "SELECT s.uid, p.remote_id, w.origin_ref, p.id, p.name, p.comment, p.editable,
    (SELECT count(i.track_id) FROM playlist_item i WHERE i.playlist_id = p.id)
  FROM playlist p JOIN source s ON s.id = p.source_id AND s.enabled = 1
  LEFT JOIN artwork w ON w.id = p.artwork_id AND w.origin = 'source:' || s.uid";

fn read_playlist(row: &Row<'_>) -> Result<PlaylistRow, rusqlite::Error> {
    let source: SourceId = read_id(row, 0)?;
    let artwork: Option<String> = row.get(2)?;
    Ok(PlaylistRow {
        artwork: artwork.map(|remote_id| ArtworkRef {
            source: source.clone(),
            remote_id: remote_id.into(),
        }),
        key: ItemKey::new(source, ItemKind::Playlist, row.get::<_, String>(1)?),
        id: row.get(3)?,
        name: row.get(4)?,
        comment: row.get(5)?,
        editable: row.get(6)?,
        track_count: row.get(7)?,
    })
}

/// By name.
fn sorted(conn: &Connection) -> Result<Vec<PlaylistRow>, DbError> {
    // Names are sorted as titles are, which SQLite cannot do by itself. There are few playlists.
    let mut query = conn.prepare_cached(PLAYLIST)?;
    let mut rows: Vec<_> = query
        .query_map([], read_playlist)?
        .collect::<Result<_, _>>()?;
    rows.sort_by_cached_key(|row: &PlaylistRow| (sort_text(None, &row.name), row.id));
    Ok(rows)
}

/// Those of a source that this account may change, by name.
pub fn editable(conn: &Connection, source: &SourceId) -> Result<Vec<PlaylistRow>, DbError> {
    let mut rows = sorted(conn)?;
    rows.retain(|row| row.editable && row.key.source == *source);
    Ok(rows)
}

/// By name.
pub fn list(conn: &Connection, page: Page) -> Result<Rows<PlaylistRow>, DbError> {
    let rows = sorted(conn)?;
    let total = u32::try_from(rows.len()).unwrap_or(u32::MAX);
    let skipped = rows.into_iter().skip(page.offset as usize);
    let rows = skipped.take(page.limit.min(MAX_PAGE) as usize).collect();
    Ok(Rows { rows, total })
}

/// Gives a playlist another name. It does nothing if the playlist is gone.
pub fn rename(tx: &WriteTx<'_>, id: i64, name: &str) -> Result<(), DbError> {
    tx.prepare_cached("UPDATE playlist SET name = ?2 WHERE id = ?1")?
        .execute(params![id, name])?;
    revision::bump(tx, &[ItemKind::Playlist].into())
}

pub fn remove(tx: &WriteTx<'_>, id: i64) -> Result<(), DbError> {
    tx.prepare_cached("DELETE FROM playlist WHERE id = ?1")?
        .execute([id])?;
    revision::bump(tx, &[ItemKind::Playlist].into())
}

pub fn get(conn: &Connection, id: i64) -> Result<Option<PlaylistRow>, DbError> {
    let mut query = conn.prepare_cached(&format!("{PLAYLIST} WHERE p.id = ?1"))?;
    Ok(query.query_row([id], read_playlist).optional()?)
}

pub fn id_of(conn: &Connection, key: &ItemKey) -> Result<Option<i64>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT p.id FROM playlist p JOIN source s ON s.id = p.source_id
         WHERE s.uid = ?1 AND p.remote_id = ?2",
    )?;
    let found = query.query_row([key.source.as_str(), &*key.remote_id], |row| row.get(0));
    Ok(found.optional()?)
}

/// The tracks of a playlist in its order, with repeats and without those that are not in the library.
pub fn tracks(conn: &Connection, id: i64, page: Page) -> Result<Rows<TrackRow>, DbError> {
    let total = conn
        .prepare_cached("SELECT count(track_id) FROM playlist_item WHERE playlist_id = ?1")?
        .query_row([id], |row| row.get(0))?;
    let rows = browse::playlist_tracks(conn, id, page.limit.min(MAX_PAGE).into(), page.offset)?;
    Ok(Rows { rows, total })
}

/// Everything that [`tracks`] pages through, for playing it.
pub fn all_tracks(conn: &Connection, id: i64) -> Result<Vec<TrackRow>, DbError> {
    browse::playlist_tracks(conn, id, -1, 0)
}
