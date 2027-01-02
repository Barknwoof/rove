//! Brings the schema up to date with numbered SQL files.
//!
//! `PRAGMA user_version` is the schema version. Each migration runs in one transaction that also
//! raises the version, so a fault leaves the file exactly as it was after the previous one.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, TransactionBehavior};

use crate::error::DbError;
use crate::open::create_private;

/// Migration `n` is at index `n - 1`. Released files never change.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_playlists.sql"),
    include_str!("../migrations/0003_playlist_public.sql"),
];

/// The version this build writes, and the newest it can open.
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Refuses files this build must not touch. Only reads.
pub(crate) fn check_version(conn: &Connection) -> Result<(), DbError> {
    check(conn, SCHEMA_VERSION)
}

pub(crate) fn run(conn: &mut Connection, path: &Path) -> Result<(), DbError> {
    apply(conn, path, MIGRATIONS)
}

fn check(conn: &Connection, supported: i64) -> Result<(), DbError> {
    let found = user_version(conn)?;
    if found > supported {
        return Err(DbError::NewerSchema { found, supported });
    }
    let objects: i64 = conn.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
    if found < 0 || (found == 0 && objects > 0) {
        return Err(DbError::NotRove);
    }
    Ok(())
}

fn apply(conn: &mut Connection, path: &Path, migrations: &[&str]) -> Result<(), DbError> {
    let target = migrations.len() as i64;
    check(conn, target)?;
    let old = user_version(conn)?;
    if old == target {
        return Ok(());
    }
    if old > 0 {
        back_up(conn, path, old)?;
    }
    // Has no effect inside a transaction. A migration may need to rebuild a referenced table, so
    // references are checked as a whole at the end of each one instead.
    conn.pragma_update(None, "foreign_keys", false)?;
    let result = apply_each(conn, migrations);
    conn.pragma_update(None, "foreign_keys", true)?;
    result
}

fn apply_each(conn: &mut Connection, migrations: &[&str]) -> Result<(), DbError> {
    for (version, sql) in (1..).zip(migrations) {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Read again under the write lock: another process may have been faster.
        if user_version(&tx)? >= version {
            continue;
        }
        tx.execute_batch(sql)?;
        if tx.prepare("PRAGMA foreign_key_check")?.exists([])? {
            return Err(DbError::BrokenReferences { version });
        }
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}

/// Copies the whole database, including what is still in the write-ahead log.
fn back_up(conn: &Connection, path: &Path, version: i64) -> Result<(), DbError> {
    let unfinished = sibling(path, version, ".bak.tmp");
    match fs::remove_file(&unfinished) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    // `VACUUM INTO` accepts an empty file and keeps its permissions.
    create_private(&unfinished)?;
    let target = unfinished
        .to_str()
        .ok_or(DbError::Invalid("database path"))?;
    conn.execute("VACUUM INTO ?1", [target])?;
    fs::OpenOptions::new()
        .write(true)
        .open(&unfinished)?
        .sync_all()?;
    fs::rename(&unfinished, sibling(path, version, ".bak"))?;
    Ok(())
}

fn sibling(path: &Path, version: i64, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(format!(".v{version}{suffix}"));
    name.into()
}

fn user_version(conn: &Connection) -> Result<i64, DbError> {
    Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tables(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get(0))
            .unwrap()
    }

    fn file() -> (tempfile::TempDir, PathBuf, Connection) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("rove.db");
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "journal_mode", "wal").unwrap();
        (folder, path, conn)
    }

    #[test]
    fn a_fault_in_the_first_migration_leaves_an_empty_file() {
        let (_folder, path, mut conn) = file();
        let faulty = format!("{}\nINSERT INTO no_such_table VALUES (1);", MIGRATIONS[0]);
        assert!(matches!(
            apply(&mut conn, &path, &[&faulty]),
            Err(DbError::Sqlite(_))
        ));
        assert_eq!((tables(&conn), user_version(&conn).unwrap()), (0, 0));

        // The same file is still usable afterwards.
        run(&mut conn, &path).unwrap();
        assert_eq!(user_version(&conn).unwrap(), SCHEMA_VERSION);
        assert!(
            !sibling(&path, 0, ".bak").exists(),
            "a new file needs no backup"
        );
    }

    #[test]
    fn a_failed_upgrade_keeps_the_old_data_and_a_backup() {
        let (_folder, path, mut conn) = file();
        apply(&mut conn, &path, &MIGRATIONS[..1]).unwrap();
        conn.execute("INSERT INTO setting VALUES ('k', 'v')", [])
            .unwrap();

        let next = "ALTER TABLE setting ADD COLUMN extra TEXT; UPDATE setting SET value = 'new';";
        let faulty = format!("{next} SELECT broken;");
        let before = tables(&conn);
        assert!(apply(&mut conn, &path, &[MIGRATIONS[0], &faulty]).is_err());
        assert_eq!((tables(&conn), user_version(&conn).unwrap()), (before, 1));
        let value = |conn: &Connection| -> String {
            conn.query_row("SELECT value FROM setting", [], |row| row.get(0))
                .unwrap()
        };
        assert_eq!(value(&conn), "v");

        apply(&mut conn, &path, &[MIGRATIONS[0], next]).unwrap();
        assert_eq!(
            (value(&conn).as_str(), user_version(&conn).unwrap()),
            ("new", 2)
        );

        let backup = sibling(&path, 1, ".bak");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let old = Connection::open(backup).unwrap();
        assert_eq!(
            (value(&old).as_str(), user_version(&old).unwrap()),
            ("v", 1)
        );
        assert!(!sibling(&path, 1, ".bak.tmp").exists());
    }

    #[test]
    fn a_migration_that_breaks_references_is_rolled_back() {
        let (_folder, path, mut conn) = file();
        apply(&mut conn, &path, &MIGRATIONS[..1]).unwrap();
        let bad = "INSERT INTO sync_state(source_id, scope) VALUES (99, 'x');";
        let result = apply(&mut conn, &path, &[MIGRATIONS[0], bad]);
        assert!(matches!(
            result,
            Err(DbError::BrokenReferences { version: 2 })
        ));
        assert_eq!(user_version(&conn).unwrap(), 1);
        let on: bool = conn
            .pragma_query_value(None, "foreign_keys", |row| row.get(0))
            .unwrap();
        assert!(on);
    }
}
