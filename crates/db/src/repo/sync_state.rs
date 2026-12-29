//! How far each sync has got.
//!
//! A scope is one thing that syncs on its own, for example `catalogue`. A full scan stamps every
//! row it sees with a generation number; rows with an older number at the end are gone from the
//! source. An incremental run keeps the number.

use rove_types::SourceId;
use rusqlite::{Connection, OptionalExtension, params};

use super::sources;
use crate::{DbError, WriteTx};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncState {
    pub cursor: Option<String>,
    pub generation: i64,
    /// When the last run ended well. `None` while a full scan is unfinished.
    pub finished_ms: Option<i64>,
    pub last_error: Option<String>,
}

pub fn get(
    conn: &Connection,
    source: &SourceId,
    scope: &str,
) -> Result<Option<SyncState>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT y.cursor, y.generation, y.finished_ms, y.last_error FROM sync_state y
         JOIN source s ON s.id = y.source_id WHERE s.uid = ?1 AND y.scope = ?2",
    )?;
    let state = query.query_row([source.as_str(), scope], |row| {
        Ok(SyncState {
            cursor: row.get(0)?,
            generation: row.get(1)?,
            finished_ms: row.get(2)?,
            last_error: row.get(3)?,
        })
    });
    Ok(state.optional()?)
}

/// Starts a full scan from the beginning and returns its generation.
///
/// To continue an interrupted scan, use the cursor and generation from [`get`] instead.
pub fn start_full(tx: &WriteTx<'_>, source: &SourceId, scope: &str) -> Result<i64, DbError> {
    let row_id = sources::row_id(tx, source)?;
    let generation = tx.query_row(
        "INSERT INTO sync_state(source_id, scope, generation) VALUES (?1, ?2, 1)
         ON CONFLICT(source_id, scope) DO UPDATE SET
           generation = generation + 1, cursor = NULL, finished_ms = NULL, last_error = NULL
         RETURNING generation",
        params![row_id, scope],
        |row| row.get(0),
    )?;
    Ok(generation)
}

/// Saves the cursor after a batch. Call it in the write that stores the batch.
pub fn save_cursor(
    tx: &WriteTx<'_>,
    source: &SourceId,
    scope: &str,
    cursor: &str,
) -> Result<(), DbError> {
    update(tx, "cursor = ?3, last_error = NULL", source, scope, cursor)
}

/// Marks the run as complete.
pub fn finish(
    tx: &WriteTx<'_>,
    source: &SourceId,
    scope: &str,
    finished_ms: i64,
) -> Result<(), DbError> {
    update(
        tx,
        "finished_ms = ?3, last_error = NULL",
        source,
        scope,
        finished_ms,
    )
}

/// Records why a run stopped. The cursor stays, so the run can continue. The text must be redacted.
pub fn fail(
    tx: &WriteTx<'_>,
    source: &SourceId,
    scope: &str,
    error: &rove_types::Redacted,
) -> Result<(), DbError> {
    update(tx, "last_error = ?3", source, scope, error.as_str())
}

/// `change` is always one of the fixed texts above.
fn update(
    tx: &WriteTx<'_>,
    change: &'static str,
    source: &SourceId,
    scope: &str,
    value: impl rusqlite::ToSql,
) -> Result<(), DbError> {
    let changed = tx
        .prepare_cached(&format!(
            "UPDATE sync_state SET {change}
             WHERE source_id = (SELECT id FROM source WHERE uid = ?1) AND scope = ?2"
        ))?
        .execute(params![source.as_str(), scope, value])?;
    if changed == 0 {
        Err(DbError::NotFound("sync state"))
    } else {
        Ok(())
    }
}
