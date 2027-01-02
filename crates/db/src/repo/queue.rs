//! The play queue and the place in it, so that they outlast the program. There is one queue.
//!
//! Entries name tracks by source and id and keep their names, so that the queue survives a scan.

use rusqlite::{Connection, OptionalExtension, params};

use crate::{DbError, WriteTx};

use super::to_i64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueEntry {
    pub source: String,
    pub remote_id: String,
    pub title: String,
    pub artist: String,
    /// What it was queued from, for the history.
    pub context: Option<String>,
}

/// Where playback is: the entry, counted from 0 in playing order, and how far into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub index: usize,
    pub position_ms: u64,
}

/// Replaces the stored queue.
pub fn save(
    tx: &WriteTx<'_>,
    entries: &[QueueEntry],
    place: Place,
    now_ms: i64,
) -> Result<(), DbError> {
    tx.execute("DELETE FROM queue_item", [])?;
    let mut insert = tx.prepare_cached(
        "INSERT INTO queue_item(entry_id, play_order, original_order, source_uid, remote_id, title, artist, context)
         VALUES (?1, ?1, ?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for (at, entry) in (0_i64..).zip(entries) {
        insert.execute(params![
            at,
            entry.source,
            entry.remote_id,
            entry.title,
            entry.artist,
            entry.context
        ])?;
    }
    save_place(tx, place, now_ms)
}

/// Notes where playback is, without writing the queue again.
pub fn save_place(tx: &WriteTx<'_>, place: Place, now_ms: i64) -> Result<(), DbError> {
    let index = to_i64(place.index as u64, "queue place")?;
    let position = to_i64(place.position_ms, "position")?;
    tx.prepare_cached(
        "INSERT INTO queue_state(id, current_entry, position_ms, repeat_mode, updated_ms)
         VALUES (1, ?1, ?2, 'off', ?3)
         ON CONFLICT(id) DO UPDATE SET current_entry = ?1, position_ms = ?2, updated_ms = ?3",
    )?
    .execute(params![index, position, now_ms])?;
    Ok(())
}

/// The stored queue in playing order, and the place in it. `None` when nothing is stored.
pub fn load(conn: &Connection) -> Result<Option<(Vec<QueueEntry>, Place)>, DbError> {
    let place = conn
        .query_row(
            "SELECT current_entry, position_ms FROM queue_state WHERE id = 1",
            [],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()?;
    let Some((index, position)) = place else {
        return Ok(None);
    };
    let mut query = conn.prepare_cached(
        "SELECT source_uid, remote_id, title, artist, context FROM queue_item ORDER BY play_order",
    )?;
    let entries = query
        .query_map([], |row| {
            Ok(QueueEntry {
                source: row.get(0)?,
                remote_id: row.get(1)?,
                title: row.get(2)?,
                artist: row.get(3)?,
                context: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if entries.is_empty() {
        return Ok(None);
    }
    let place = Place {
        index: usize::try_from(index).unwrap_or(0),
        position_ms: u64::try_from(position).unwrap_or(0),
    };
    Ok(Some((entries, place)))
}
