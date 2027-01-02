//! Changes that a source has not been told yet.

use rove_types::SourceId;
use rusqlite::{Connection, params};

use super::sources;
use crate::{DbError, WriteTx};

/// One change. The caller decides what the texts mean.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub op: String,
    pub target: String,
    pub payload: String,
}

/// Adds a change. It takes the place of an earlier one with the same `op` and `target`.
pub fn put(tx: &WriteTx<'_>, source: &SourceId, change: &Pending) -> Result<(), DbError> {
    let source = sources::row_id(tx, source)?;
    tx.prepare_cached(
        "INSERT INTO pending_write(source_id, op, target, payload_json, next_try_ms)
         VALUES (?1, ?2, ?3, ?4, 0)
         ON CONFLICT(source_id, op, target) DO UPDATE SET payload_json = excluded.payload_json",
    )?
    .execute(params![source, change.op, change.target, change.payload])?;
    Ok(())
}

/// Oldest first.
pub fn list(conn: &Connection, source: &SourceId) -> Result<Vec<Pending>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT op, target, payload_json FROM pending_write
         WHERE source_id = (SELECT id FROM source WHERE uid = ?1) ORDER BY id",
    )?;
    let rows = query.query_map([source.as_str()], |row| {
        Ok(Pending {
            op: row.get(0)?,
            target: row.get(1)?,
            payload: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The source knows it now. A change that took its place meanwhile stays.
pub fn done(tx: &WriteTx<'_>, source: &SourceId, change: &Pending) -> Result<(), DbError> {
    let source = sources::row_id(tx, source)?;
    tx.prepare_cached(
        "DELETE FROM pending_write
         WHERE source_id = ?1 AND op = ?2 AND target = ?3 AND payload_json = ?4",
    )?
    .execute(params![source, change.op, change.target, change.payload])?;
    Ok(())
}
