//! Key and value settings, and the application settings stored under one key.

use rove_types::AppConfig;
use rusqlite::{Connection, OptionalExtension};

use crate::{DbError, WriteTx};

const APP_CONFIG: &str = "app.config";

pub fn get(conn: &Connection, key: &str) -> Result<Option<String>, DbError> {
    let mut query = conn.prepare_cached("SELECT value FROM setting WHERE key = ?1")?;
    Ok(query.query_row([key], |row| row.get(0)).optional()?)
}

pub fn set(tx: &WriteTx<'_>, key: &str, value: &str) -> Result<(), DbError> {
    tx.prepare_cached(
        "INSERT INTO setting(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )?
    .execute([key, value])?;
    Ok(())
}

/// Returns the defaults when nothing was saved yet.
pub fn load_config(conn: &Connection) -> Result<AppConfig, DbError> {
    match get(conn, APP_CONFIG)? {
        Some(json) => Ok(AppConfig::from_json(&json)?),
        None => Ok(AppConfig::default()),
    }
}

pub fn save_config(tx: &WriteTx<'_>, config: &AppConfig) -> Result<(), DbError> {
    set(tx, APP_CONFIG, &config.to_json()?)
}
