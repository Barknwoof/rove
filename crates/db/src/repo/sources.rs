//! Configured sources and what their servers support.

use rove_types::{Capability, SourceId};
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::revision;
use crate::{DbError, WriteTx};

/// A source as the user configured it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub id: SourceId,
    /// Provider type, for example `opensubsonic` or `local`.
    pub kind: String,
    pub name: String,
    /// Provider settings as a JSON object. Must never contain a password, token or key.
    pub config_json: String,
    /// The keystore handle of the login. Never the login itself.
    pub credential_ref: Option<String>,
    pub enabled: bool,
}

/// The stored answer to a probe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredCapability {
    pub capability: Capability,
    pub checked_ms: i64,
}

/// Makes a new random id.
pub fn new_id(conn: &Connection) -> Result<SourceId, DbError> {
    let bytes = conn.query_row("SELECT randomblob(16)", [], |row| row.get(0))?;
    Ok(SourceId::from_random_bytes(bytes))
}

/// Adds a source at the end of the list. Fails if the id is taken.
pub fn add(tx: &WriteTx<'_>, source: &Source) -> Result<(), DbError> {
    check_config(tx, source)?;
    tx.execute(
        "INSERT INTO source(uid, kind, name, config_json, credential_ref, enabled, sort)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, (SELECT coalesce(max(sort), -1) + 1 FROM source))",
        params![
            source.id.as_str(),
            source.kind,
            source.name,
            source.config_json,
            source.credential_ref,
            source.enabled
        ],
    )?;
    Ok(())
}

/// Saves everything except the id and kind, which never change.
pub fn update(tx: &WriteTx<'_>, source: &Source) -> Result<(), DbError> {
    check_config(tx, source)?;
    let was_enabled = get(tx, &source.id)?.is_some_and(|old| old.enabled);
    let changed = tx.execute(
        "UPDATE source SET name = ?2, config_json = ?3, credential_ref = ?4, enabled = ?5
         WHERE uid = ?1",
        params![
            source.id.as_str(),
            source.name,
            source.config_json,
            source.credential_ref,
            source.enabled
        ],
    )?;
    if changed == 0 {
        return Err(DbError::NotFound("source"));
    }
    if was_enabled != source.enabled {
        // Lists leave out the items of a disabled source.
        revision::bump(tx, &revision::LISTED.into())?;
    }
    Ok(())
}

/// Every source in the user's order.
pub fn list(conn: &Connection) -> Result<Vec<Source>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT uid, kind, name, config_json, credential_ref, enabled
         FROM source ORDER BY sort, id",
    )?;
    let rows = query.query_map([], read_source)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn get(conn: &Connection, id: &SourceId) -> Result<Option<Source>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT uid, kind, name, config_json, credential_ref, enabled FROM source WHERE uid = ?1",
    )?;
    Ok(query.query_row([id.as_str()], read_source).optional()?)
}

/// Removes a source with its catalogue, sync state and server playlists.
///
/// Identities, plays and the user's own playlists stay, so the history remains readable and
/// attaches again if the source comes back. The caller deletes the login from the keystore.
pub fn remove(tx: &WriteTx<'_>, id: &SourceId) -> Result<(), DbError> {
    let row_id = row_id(tx, id)?;
    // The search index is not linked by foreign keys, so its entries go first.
    for table in ["track", "album", "artist"] {
        tx.execute(
            &format!(
                "DELETE FROM search WHERE rowid IN (SELECT r.rowid FROM search_ref r
                 JOIN {table} t ON t.id = r.entity_id WHERE r.kind = '{table}' AND t.source_id = ?1)"
            ),
            [row_id],
        )?;
        tx.execute(
            &format!(
                "DELETE FROM search_ref WHERE kind = '{table}'
                 AND entity_id IN (SELECT id FROM {table} WHERE source_id = ?1)"
            ),
            [row_id],
        )?;
    }
    tx.execute("DELETE FROM source WHERE id = ?1", [row_id])?;
    tx.execute(
        "DELETE FROM artwork WHERE origin = ?1",
        [artwork_origin(id)],
    )?;
    revision::bump(tx, &revision::LISTED.into())
}

/// Replaces the stored probe result.
pub fn set_capabilities(
    tx: &WriteTx<'_>,
    id: &SourceId,
    capabilities: &[Capability],
    checked_ms: i64,
) -> Result<(), DbError> {
    let row_id = row_id(tx, id)?;
    tx.execute(
        "DELETE FROM source_capability WHERE source_id = ?1",
        [row_id],
    )?;
    let mut insert = tx.prepare_cached(
        "INSERT OR REPLACE INTO source_capability(source_id, name, versions, checked_ms)
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for capability in capabilities {
        let versions: Vec<String> = capability.versions.iter().map(u32::to_string).collect();
        insert.execute(params![
            row_id,
            &*capability.name,
            versions.join(","),
            checked_ms
        ])?;
    }
    Ok(())
}

/// The stored probe result, by name. Empty when the source was never probed or has none.
pub fn capabilities(conn: &Connection, id: &SourceId) -> Result<Vec<StoredCapability>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT c.name, c.versions, c.checked_ms FROM source_capability c
         JOIN source s ON s.id = c.source_id WHERE s.uid = ?1 ORDER BY c.name",
    )?;
    let rows = query.query_map([id.as_str()], |row| {
        let name: String = row.get(0)?;
        let versions: String = row.get(1)?;
        let versions = versions
            .split(',')
            .filter_map(|version| version.parse().ok())
            .collect();
        let capability = Capability {
            name: name.into(),
            versions,
        };
        Ok(StoredCapability {
            capability,
            checked_ms: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(super) fn row_id(conn: &Connection, id: &SourceId) -> Result<i64, DbError> {
    conn.prepare_cached("SELECT id FROM source WHERE uid = ?1")?
        .query_row([id.as_str()], |row| row.get(0))
        .optional()?
        .ok_or(DbError::NotFound("source"))
}

pub(super) fn artwork_origin(id: &SourceId) -> String {
    format!("source:{id}")
}

fn check_config(conn: &Connection, source: &Source) -> Result<(), DbError> {
    let is_object: bool = conn.query_row(
        "SELECT CASE WHEN json_valid(?1) THEN json_type(?1) = 'object' ELSE 0 END",
        [&source.config_json],
        |row| row.get(0),
    )?;
    if is_object {
        Ok(())
    } else {
        Err(DbError::Invalid("source configuration"))
    }
}

fn read_source(row: &Row<'_>) -> Result<Source, rusqlite::Error> {
    Ok(Source {
        id: read_id(row, 0)?,
        kind: row.get(1)?,
        name: row.get(2)?,
        config_json: row.get(3)?,
        credential_ref: row.get(4)?,
        enabled: row.get(5)?,
    })
}

pub(super) fn read_id(row: &Row<'_>, column: usize) -> Result<SourceId, rusqlite::Error> {
    let text: String = row.get(column)?;
    SourceId::new(text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}
