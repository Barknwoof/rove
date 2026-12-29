//! A fixed set of read-only connections.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rusqlite::Connection;

use crate::error::DbError;

/// Longer than any sane query, so that a nested read ends in an error instead of a hang.
const WAIT: Duration = Duration::from_secs(10);

pub(crate) struct ReaderPool {
    /// `None` after closing.
    idle: Mutex<Option<Vec<Connection>>>,
    returned: Condvar,
}

impl ReaderPool {
    pub(crate) fn new(connections: Vec<Connection>) -> Self {
        Self {
            idle: Mutex::new(Some(connections)),
            returned: Condvar::new(),
        }
    }

    pub(crate) fn read<T>(
        &self,
        query: impl FnOnce(&Connection) -> Result<T, DbError>,
    ) -> Result<T, DbError> {
        let lease = self.take()?;
        let conn = lease.conn.as_ref().ok_or(DbError::Closed)?;
        // Rolls back on drop, which is all a read needs, also after a panic in `query`.
        let snapshot = conn.unchecked_transaction()?;
        query(&snapshot)
    }

    pub(crate) fn close(&self) {
        *self.lock() = None;
        self.returned.notify_all();
    }

    fn take(&self) -> Result<Lease<'_>, DbError> {
        let empty = |idle: &mut Option<Vec<Connection>>| idle.as_ref().is_some_and(Vec::is_empty);
        let (mut idle, _) = self
            .returned
            .wait_timeout_while(self.lock(), WAIT, empty)
            .unwrap_or_else(PoisonError::into_inner);
        let conn = idle
            .as_mut()
            .ok_or(DbError::Closed)?
            .pop()
            .ok_or(DbError::ReadersBusy)?;
        Ok(Lease {
            pool: self,
            conn: Some(conn),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Option<Vec<Connection>>> {
        self.idle.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Gives the connection back when dropped.
struct Lease<'a> {
    pool: &'a ReaderPool,
    conn: Option<Connection>,
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        if let (Some(conn), Some(idle)) = (self.conn.take(), self.pool.lock().as_mut()) {
            idle.push(conn);
        }
        self.pool.returned.notify_one();
    }
}
