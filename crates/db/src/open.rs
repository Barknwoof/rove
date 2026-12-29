//! Opening the database file safely and tying the writer and readers together.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::error::DbError;
use crate::migrate;
use crate::reader::ReaderPool;
use crate::writer::{Pending, WriteTx, Writer};

const READERS: usize = 3;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const STATEMENT_CACHE: usize = 128;

/// The open database. Share it with `Arc`; every method takes `&self`.
///
/// Dropping it finishes the queued writes first. [`close`](Self::close) does the same and reports
/// problems.
pub struct Database {
    // Declared first, so it stops before the readers go.
    writer: Writer,
    readers: ReaderPool,
}

impl Database {
    /// Opens or creates the file, and brings its schema up to date.
    ///
    /// An existing file is copied to `<name>.v<old version>.bak` before an upgrade. A file from a
    /// newer Rove is refused and left untouched. New files are readable by this user only.
    pub fn open(path: &Path) -> Result<Self, DbError> {
        create_private(path)?;
        let mut conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // Before any setting that writes to the file.
        migrate::check_version(&conn)?;
        let mode: String =
            conn.pragma_update_and_check(None, "journal_mode", "wal", |row| row.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(DbError::NoWal);
        }
        conn.pragma_update(None, "synchronous", "normal")?;
        common_settings(&conn)?;
        migrate::run(&mut conn, path)?;

        let readers = (0..READERS)
            .map(|_| open_reader(path))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            writer: Writer::start(conn)?,
            readers: ReaderPool::new(readers),
        })
    }

    /// Runs `job` on the writer thread and waits until it is committed.
    ///
    /// If the job returns an error or panics, everything it did is rolled back and nothing else is.
    pub fn write<T, F>(&self, job: F) -> Result<T, DbError>
    where
        T: Send + 'static,
        F: FnOnce(&WriteTx<'_>) -> Result<T, DbError> + Send + 'static,
    {
        self.writer.submit(job)?.wait()
    }

    /// Queues `job` and returns at once. Jobs run in order; queued ones share a transaction.
    pub fn submit<T, F>(&self, job: F) -> Result<Pending<T>, DbError>
    where
        T: Send + 'static,
        F: FnOnce(&WriteTx<'_>) -> Result<T, DbError> + Send + 'static,
    {
        self.writer.submit(job)
    }

    /// Runs `query` on a pooled connection that cannot write. All its statements see one snapshot.
    ///
    /// Do not call `read` again inside the closure: the pool is small.
    pub fn read<T>(
        &self,
        query: impl FnOnce(&Connection) -> Result<T, DbError>,
    ) -> Result<T, DbError> {
        self.readers.read(query)
    }

    /// Finishes every queued write, then stops the writer. Later calls give [`DbError::Closed`].
    pub fn close(&self) -> Result<(), DbError> {
        self.readers.close();
        self.writer.close()
    }
}

fn open_reader(path: &Path) -> Result<Connection, DbError> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.pragma_update(None, "query_only", true)?;
    common_settings(&conn)?;
    Ok(conn)
}

fn common_settings(conn: &Connection) -> Result<(), DbError> {
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update(None, "trusted_schema", false)?;
    conn.pragma_update(None, "temp_store", "memory")?;
    conn.set_prepared_statement_cache_capacity(STATEMENT_CACHE);
    Ok(())
}

/// Makes sure the file and its folder exist, and that only this user can read the file. SQLite gives
/// the `-wal` and `-shm` files the same mode as the main file.
pub(crate) fn create_private(path: &Path) -> io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        let mut folder = fs::DirBuilder::new();
        folder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
        folder.create(parent)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if file.metadata()?.permissions().mode() & 0o777 != 0o600 {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
    }
    drop(file);
    Ok(())
}
