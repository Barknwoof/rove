//! Rove's one SQLite file: schema, one writer thread, a small pool of readers, and typed queries.
//!
//! ```no_run
//! # fn main() -> Result<(), rove_db::DbError> {
//! use rove_db::{Database, repo::settings};
//! let db = Database::open("rove.db".as_ref())?;
//! db.write(|tx| settings::set(tx, "example", "1"))?;
//! let value = db.read(|conn| settings::get(conn, "example"))?;
//! db.close()?;
//! # Ok(()) }
//! ```
//!
//! Every call blocks. From async code, use a blocking task, or [`Database::submit`] many jobs first
//! and wait for them together, which also lets them share a transaction.
//!
//! This crate does not know any provider and never sees a secret: a source row holds only a
//! keystore handle.

mod error;
mod migrate;
mod open;
mod reader;
pub mod repo;
pub mod search;
mod writer;

pub use error::DbError;
pub use migrate::SCHEMA_VERSION;
pub use open::Database;
/// Re-exported so that crates with their own queries use the same version.
pub use rusqlite;
pub use writer::{Pending, WriteTx};
