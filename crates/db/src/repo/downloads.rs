//! Which tracks of a server are kept as files.

use rove_types::{ItemKey, ItemKind, SourceId};
use rusqlite::{Connection, OptionalExtension, params};

use super::{revision, sources};
use crate::{DbError, WriteTx};

/// The tracks that one wish is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// By its id here, like the others.
    Track(i64),
    Album(i64),
    Playlist(i64),
}

impl Kept {
    /// Finds the tracks `t`. The id is the first parameter.
    const fn filter(self) -> (&'static str, i64) {
        match self {
            Self::Track(id) => ("t.id = ?1", id),
            Self::Album(id) => ("t.album_id = ?1", id),
            Self::Playlist(id) => (
                "t.id IN (SELECT track_id FROM playlist_item WHERE playlist_id = ?1)",
                id,
            ),
        }
    }
}

/// How far the files of a wish are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Those that come from a server, each counted once.
    pub tracks: u32,
    pub done: u32,
    pub waiting: u32,
    /// The server does not give them, or they could not be written.
    pub failed: u32,
}

/// A file to be fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub id: i64,
    pub track: ItemKey,
    /// The size of the whole file, once the server has told it. Without it, nothing was fetched yet.
    pub bytes_total: Option<u64>,
}

const ORIGINAL: &str = "original";

/// Asks for the files of these tracks, except those from sources of the kind `local`. Those that failed are tried
/// again. Returns the sources they come from.
pub fn want(tx: &WriteTx<'_>, kept: Kept, local: &str) -> Result<Vec<SourceId>, DbError> {
    let (filter, id) = kept.filter();
    tx.prepare_cached(&format!(
        "INSERT INTO download(source_id, remote_id, quality, state, wanted_by)
         SELECT t.source_id, t.remote_id, '{ORIGINAL}', 'queued', 'user' FROM track t
         JOIN source s ON s.id = t.source_id
         WHERE s.kind <> ?2 AND {filter} ORDER BY t.disc, t.number, t.id
         ON CONFLICT(source_id, remote_id, quality) DO UPDATE SET state = 'queued', error = NULL
           WHERE state = 'failed'"
    ))?
    .execute(params![id, local])?;
    revision::bump(tx, &[ItemKind::Track].into())?;
    let mut query = tx.prepare_cached(&format!(
        "SELECT DISTINCT s.uid FROM track t JOIN source s ON s.id = t.source_id
         WHERE s.kind <> ?2 AND {filter}"
    ))?;
    let found = query.query_map(params![id, local], |row| sources::read_id(row, 0))?;
    Ok(found.collect::<Result<_, _>>()?)
}

/// Gives up the files of these tracks, and returns their sources and ids, so that they can be deleted.
pub fn unwant(tx: &WriteTx<'_>, kept: Kept) -> Result<Vec<(SourceId, i64)>, DbError> {
    let (filter, id) = kept.filter();
    let gone = {
        let mut query = tx.prepare_cached(&format!(
            "SELECT DISTINCT s.uid, d.id FROM track t JOIN source s ON s.id = t.source_id
             JOIN download d ON d.source_id = t.source_id AND d.remote_id = t.remote_id
             WHERE {filter}"
        ))?;
        let found = query.query_map([id], |row| Ok((sources::read_id(row, 0)?, row.get(1)?)))?;
        found.collect::<Result<Vec<(SourceId, i64)>, _>>()?
    };
    for (_, id) in &gone {
        tx.prepare_cached("DELETE FROM download WHERE id = ?1")?
            .execute([id])?;
    }
    if !gone.is_empty() {
        revision::bump(tx, &[ItemKind::Track].into())?;
    }
    Ok(gone)
}

/// Leaves out what comes from sources of the kind `local`.
pub fn progress(conn: &Connection, kept: Kept, local: &str) -> Result<Progress, DbError> {
    let (filter, id) = kept.filter();
    let mut query = conn.prepare_cached(&format!(
        "SELECT count(*), coalesce(sum(d.state = 'done'), 0), coalesce(sum(d.state = 'queued'), 0),
           coalesce(sum(d.state = 'failed'), 0)
         FROM track t JOIN source s ON s.id = t.source_id
         LEFT JOIN download d ON d.source_id = t.source_id AND d.remote_id = t.remote_id
         WHERE s.kind <> ?2 AND {filter}"
    ))?;
    Ok(query.query_row(params![id, local], |row| {
        Ok(Progress {
            tracks: row.get(0)?,
            done: row.get(1)?,
            waiting: row.get(2)?,
            failed: row.get(3)?,
        })
    })?)
}

/// The one of a source to fetch next.
pub fn next(conn: &Connection, source: &SourceId) -> Result<Option<Waiting>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT d.id, d.remote_id, d.bytes_total FROM download d JOIN source s ON s.id = d.source_id
         WHERE s.uid = ?1 AND d.state = 'queued' ORDER BY d.id LIMIT 1",
    )?;
    let found = query.query_row([source.as_str()], |row| {
        Ok(Waiting {
            id: row.get(0)?,
            track: ItemKey::new(source.clone(), ItemKind::Track, row.get::<_, String>(1)?),
            bytes_total: row.get::<_, Option<i64>>(2)?.map(i64::unsigned_abs),
        })
    });
    Ok(found.optional()?)
}

/// Whether the file is still asked for. Its id alone does not tell, because ids are used again.
pub fn is_wanted(conn: &Connection, id: i64, track: &ItemKey) -> Result<bool, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT 1 FROM download d JOIN source s ON s.id = d.source_id
         WHERE d.id = ?1 AND s.uid = ?2 AND d.remote_id = ?3",
    )?;
    Ok(query.exists(params![id, track.source.as_str(), &*track.remote_id])?)
}

/// Notes the size of a file that is being fetched.
pub fn set_total(tx: &WriteTx<'_>, id: i64, bytes: Option<u64>) -> Result<(), DbError> {
    let bytes = bytes.map(|bytes| i64::try_from(bytes).unwrap_or(i64::MAX));
    tx.prepare_cached("UPDATE download SET bytes_total = ?2 WHERE id = ?1")?
        .execute(params![id, bytes])?;
    Ok(())
}

/// The file is there. Returns false if nobody wants it any more.
pub fn finish(tx: &WriteTx<'_>, id: i64, track: &ItemKey, bytes: u64) -> Result<bool, DbError> {
    if !is_wanted(tx, id, track)? {
        return Ok(false);
    }
    let bytes = i64::try_from(bytes).unwrap_or(i64::MAX);
    tx.prepare_cached(
        "UPDATE download SET state = 'done', bytes_done = ?2, bytes_total = ?2 WHERE id = ?1",
    )?
    .execute(params![id, bytes])?;
    revision::bump(tx, &[ItemKind::Track].into())?;
    Ok(true)
}

pub fn fail(tx: &WriteTx<'_>, id: i64, reason: &str) -> Result<(), DbError> {
    tx.prepare_cached(
        "UPDATE download SET state = 'failed', error = ?2, bytes_total = NULL WHERE id = ?1",
    )?
    .execute(params![id, reason])?;
    revision::bump(tx, &[ItemKind::Track].into())
}

/// The id of a track's finished file.
pub fn file_of(conn: &Connection, track: &ItemKey) -> Result<Option<i64>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT d.id FROM download d JOIN source s ON s.id = d.source_id
         WHERE s.uid = ?1 AND d.remote_id = ?2 AND d.state = 'done'",
    )?;
    let found = query.query_row([track.source.as_str(), &*track.remote_id], |row| row.get(0));
    Ok(found.optional()?)
}

/// Forgets the files of tracks that left the library, and returns the ids of those that remain.
pub fn tidy(tx: &WriteTx<'_>, source: &SourceId) -> Result<Vec<i64>, DbError> {
    let source_row = sources::row_id(tx, source)?;
    tx.prepare_cached(
        "DELETE FROM download WHERE source_id = ?1 AND NOT EXISTS (SELECT 1 FROM track t
           WHERE t.source_id = download.source_id AND t.remote_id = download.remote_id)",
    )?
    .execute([source_row])?;
    let mut query = tx.prepare_cached("SELECT id FROM download WHERE source_id = ?1")?;
    let found = query.query_map([source_row], |row| row.get(0))?;
    Ok(found.collect::<Result<_, _>>()?)
}
