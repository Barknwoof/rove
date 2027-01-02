//! What the user says about an item, apart from what a scan brings.

use std::collections::BTreeSet;

use rove_types::ItemKey;
use rusqlite::{Connection, OptionalExtension, params};

use super::catalogue::table_of;
use super::revision;
use crate::{DbError, WriteTx};

/// Since when the item is a favourite, or `None` if it is none or is not stored.
pub fn starred(conn: &Connection, item: &ItemKey) -> Result<Option<i64>, DbError> {
    let table = table_of(item.kind)?;
    let mut query = conn.prepare_cached(&format!(
        "SELECT starred_ms FROM {table}
         WHERE source_id = (SELECT id FROM source WHERE uid = ?1) AND remote_id = ?2"
    ))?;
    let found = query.query_row(params![item.source.as_str(), &*item.remote_id], |row| {
        row.get(0)
    });
    Ok(found.optional()?.flatten())
}

/// Returns false if the item is not stored. Nothing moves if it is so already.
pub fn set_starred(
    tx: &WriteTx<'_>,
    item: &ItemKey,
    since_ms: Option<i64>,
) -> Result<bool, DbError> {
    let table = table_of(item.kind)?;
    let (source, remote_id) = (item.source.as_str(), &*item.remote_id);
    let changed = tx
        .prepare_cached(&format!(
            "UPDATE {table} SET starred_ms = ?3
             WHERE source_id = (SELECT id FROM source WHERE uid = ?1) AND remote_id = ?2
               AND (starred_ms IS NULL) <> (?3 IS NULL)"
        ))?
        .execute(params![source, remote_id, since_ms])?;
    if changed > 0 {
        revision::bump(tx, &BTreeSet::from([item.kind]))?;
        return Ok(true);
    }
    let known = tx
        .prepare_cached(&format!(
            "SELECT 1 FROM {table}
             WHERE source_id = (SELECT id FROM source WHERE uid = ?1) AND remote_id = ?2"
        ))?
        .exists(params![source, remote_id])?;
    Ok(known)
}
