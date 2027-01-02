//! Typed functions, one module per part of the schema.
//!
//! Functions that change data take a [`WriteTx`](crate::WriteTx), so they run only inside
//! [`Database::write`](crate::Database::write). Functions that read take any connection, so they
//! work in both.

pub mod browse;
pub mod catalogue;
pub mod downloads;
pub mod identity;
pub mod marks;
pub mod pending;
pub mod playlists;
pub mod plays;
pub mod queue;
pub mod revision;
pub mod settings;
pub mod similar;
pub mod sources;
pub mod stats;
pub mod sync_state;
mod text;

use crate::error::DbError;

/// SQLite stores signed 64-bit numbers.
fn to_i64(value: u64, what: &'static str) -> Result<i64, DbError> {
    i64::try_from(value).map_err(|_| DbError::Invalid(what))
}
