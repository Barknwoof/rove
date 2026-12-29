//! Opening, reopening, writing and reading the file itself.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::{AtomicBool, Ordering};

use common::{Store, id, source};
use rove_db::repo::{settings, sources, sync_state};
use rove_db::rusqlite::Connection;
use rove_db::{Database, DbError, SCHEMA_VERSION};
use rove_types::{AppConfig, Capability, Redacted, RoveError, StorageErrorKind};

#[test]
fn a_new_file_gets_the_whole_schema() {
    let store = Store::new();
    assert_eq!(store.number("PRAGMA user_version"), SCHEMA_VERSION);
    assert_eq!(store.number("PRAGMA foreign_keys"), 1);
    let sql = "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name IN
        ('setting','source','source_capability','sync_state','identity','artwork','artist','album',
         'track','genre','track_genre','track_mood','track_artist','album_artist','play',
         'track_stat','day_stat','album_progress','similar_edge','playlist','playlist_item',
         'smart_rule','queue_state','queue_item','download','pending_write','scrobble_outbox',
         'fact','lookup','lyrics','search_ref','search')";
    assert_eq!(store.number(sql), 32);
}

#[test]
fn data_survives_a_reopen() {
    let Store { folder, db } = Store::with(&["home"]);
    let config = AppConfig::default();
    let mut changed = config.clone();
    changed.playback.volume_percent = 40;
    assert_eq!(db.read(settings::load_config).unwrap(), config);
    let saved = changed.clone();
    db.write(move |tx| settings::save_config(tx, &saved))
        .unwrap();
    db.close().unwrap();
    db.close().unwrap();
    assert!(matches!(db.write(|_| Ok(())), Err(DbError::Closed)));
    assert!(matches!(db.read(|_| Ok(())), Err(DbError::Closed)));

    let path = folder.path().join("rove.db");
    assert!(
        !folder.path().join("rove.db-wal").exists(),
        "a clean close empties the log"
    );
    let db = Database::open(&path).unwrap();
    assert_eq!(db.read(settings::load_config).unwrap(), changed);
    assert_eq!(db.read(sources::list).unwrap(), [source("home")]);
    assert!(
        !folder.path().join("rove.db.v1.bak").exists(),
        "nothing was upgraded"
    );
}

#[test]
fn a_newer_file_is_refused_and_untouched() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("rove.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE future(x); PRAGMA user_version = 99;")
        .unwrap();
    drop(conn);
    let before = std::fs::read(&path).unwrap();
    let error = Database::open(&path).err().unwrap();
    assert!(matches!(
        error,
        DbError::NewerSchema {
            found: 99,
            supported: SCHEMA_VERSION
        }
    ));
    let outer = RoveError::from(error);
    assert!(matches!(
        outer,
        RoveError::Storage {
            kind: StorageErrorKind::NewerSchema,
            ..
        }
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn foreign_files_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let other = folder.path().join("other.db");
    Connection::open(&other)
        .unwrap()
        .execute_batch("CREATE TABLE x(y);")
        .unwrap();
    assert!(matches!(Database::open(&other), Err(DbError::NotRove)));

    let text = folder.path().join("text.db");
    std::fs::write(
        &text,
        "this is certainly not a database file at all".repeat(40),
    )
    .unwrap();
    let error = RoveError::from(Database::open(&text).err().unwrap());
    assert!(matches!(
        error,
        RoveError::Storage {
            kind: StorageErrorKind::Corrupt,
            ..
        }
    ));
}

#[cfg(unix)]
#[test]
fn only_the_user_can_read_the_files() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("made/for/us/rove.db");
    let mode =
        |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let db = Database::open(&path).unwrap();
    db.write(|tx| settings::set(tx, "k", "v")).unwrap();
    for name in ["rove.db", "rove.db-wal", "rove.db-shm"] {
        assert_eq!(mode(&path.with_file_name(name)), 0o600, "{name}");
    }
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    drop(db);

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    drop(Database::open(&path).unwrap());
    assert_eq!(mode(&path), 0o600);
}

#[test]
fn queued_jobs_fail_alone_and_finish_before_closing() {
    let store = Store::new();
    let queued: Vec<_> = (0..200)
        .map(|n: i32| {
            let job = store.db.submit(move |tx| {
                settings::set(tx, &format!("n{n}"), "x")?;
                match n {
                    50 => Err(DbError::Invalid("on purpose")),
                    51 => panic!("on purpose"),
                    _ => Ok(n),
                }
            });
            job.unwrap()
        })
        .collect();
    store.db.close().unwrap();
    for (n, pending) in (0..).zip(queued) {
        match (n, pending.wait()) {
            (50, Err(DbError::Invalid(_))) | (51, Err(DbError::JobPanicked)) => {}
            (_, result) => assert_eq!(result.unwrap(), n),
        }
    }
    let db = Database::open(&store.folder.path().join("rove.db")).unwrap();
    let stored = db.read(|conn| {
        Ok(conn.query_row("SELECT count(*) FROM setting", [], |row| {
            row.get::<_, i64>(0)
        })?)
    });
    assert_eq!(stored.unwrap(), 198);
}

#[test]
fn a_lost_transaction_is_reported_and_the_writer_goes_on() {
    let store = Store::new();
    let result = store.db.write(|tx| {
        settings::set(tx, "gone", "x")?;
        // What SQLite does by itself after faults such as a full disk.
        tx.execute_batch("ROLLBACK")?;
        Ok(())
    });
    assert!(matches!(result, Err(DbError::BatchLost(_))));
    store.db.write(|tx| settings::set(tx, "kept", "x")).unwrap();
    assert_eq!(store.number("SELECT count(*) FROM setting"), 1);
}

#[test]
fn a_nested_write_is_an_error_and_not_a_hang() {
    let store = std::sync::Arc::new(Store::new());
    let inner = store.clone();
    let result = store.db.write(move |_| inner.db.write(|_| Ok(())));
    assert!(matches!(result, Err(DbError::NestedWrite)));
}

#[test]
fn readers_work_during_writes_and_see_whole_transactions() {
    let store = Store::new();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let readers: Vec<_> = (0..6)
            .map(|_| {
                scope.spawn(|| {
                    let mut last = 0;
                    let mut reads = 0;
                    while !done.load(Ordering::Relaxed) || reads == 0 {
                        let (first, second) = store
                            .db
                            .read(|conn| {
                                let count = || {
                                    conn.query_row("SELECT count(*) FROM setting", [], |row| {
                                        row.get::<_, i64>(0)
                                    })
                                };
                                Ok((count()?, count()?))
                            })
                            .unwrap();
                        assert_eq!(first, second, "one read sees one snapshot");
                        assert_eq!(first % 2, 0, "half a job is never visible");
                        assert!(first >= last, "time never runs backwards");
                        last = first;
                        reads += 1;
                    }
                })
            })
            .collect();
        for n in 0..300 {
            let job = move |tx: &rove_db::WriteTx<'_>| {
                settings::set(tx, &format!("a{n}"), "x")?;
                settings::set(tx, &format!("b{n}"), "x")
            };
            store.db.write(job).unwrap();
        }
        done.store(true, Ordering::Relaxed);
        for reader in readers {
            reader.join().unwrap();
        }
    });
    assert_eq!(store.number("SELECT count(*) FROM setting"), 600);
}

#[test]
fn readers_cannot_write_and_survive_a_panic() {
    let store = Store::new();
    let result = store
        .db
        .read(|conn| Ok(conn.execute("DELETE FROM setting", [])?));
    assert!(matches!(result, Err(DbError::Sqlite(_))));
    for _ in 0..10 {
        let panicking =
            std::panic::AssertUnwindSafe(|| store.db.read(|_| -> Result<(), _> { panic!() }));
        assert!(std::panic::catch_unwind(panicking).is_err());
    }
    assert_eq!(store.number("SELECT 1"), 1);
}

#[test]
fn sources_and_their_state() {
    let store = Store::with(&["one", "two"]);
    let random = store.db.read(sources::new_id).unwrap();
    assert_ne!(random, store.db.read(sources::new_id).unwrap());

    let mut one = source("one");
    one.enabled = false;
    one.config_json = "[]".to_owned();
    let bad = one.clone();
    assert!(matches!(
        store.db.write(move |tx| sources::update(tx, &bad)),
        Err(DbError::Invalid(_))
    ));
    one.config_json = r#"{"url":"x"}"#.to_owned();
    let good = one.clone();
    store
        .db
        .write(move |tx| sources::update(tx, &good))
        .unwrap();
    assert_eq!(
        store
            .db
            .read(|conn| sources::get(conn, &id("one")))
            .unwrap(),
        Some(one)
    );
    let missing = source("missing");
    let result = store.db.write(move |tx| sources::update(tx, &missing));
    assert!(matches!(result, Err(DbError::NotFound("source"))));

    let lyrics = Capability {
        name: "songLyrics".into(),
        versions: vec![1, 2],
    };
    let bare = Capability {
        name: "formPost".into(),
        versions: vec![],
    };
    let both = [lyrics.clone(), bare.clone()];
    store
        .db
        .write(move |tx| sources::set_capabilities(tx, &id("one"), &both, 7))
        .unwrap();
    let stored = store
        .db
        .read(|conn| sources::capabilities(conn, &id("one")))
        .unwrap();
    let names: Vec<_> = stored
        .iter()
        .map(|stored| stored.capability.clone())
        .collect();
    assert_eq!(names, [bare, lyrics]);
    assert_eq!(stored[0].checked_ms, 7);

    let state = |scope: &'static str| {
        store
            .db
            .read(move |conn| sync_state::get(conn, &id("two"), scope))
            .unwrap()
    };
    assert_eq!(state("x"), None);
    let write = store.db.write(|tx| {
        let two = id("two");
        assert_eq!(sync_state::start_full(tx, &two, "x")?, 1);
        sync_state::save_cursor(tx, &two, "x", "c1")?;
        sync_state::fail(
            tx,
            &two,
            "x",
            &Redacted::text("https://h.example/?t=canary"),
        )
    });
    write.unwrap();
    let broken = state("x").unwrap();
    assert_eq!(
        (broken.cursor.as_deref(), broken.finished_ms),
        (Some("c1"), None)
    );
    assert_eq!(broken.last_error.as_deref(), Some("https://[host]/"));
    store
        .db
        .write(|tx| sync_state::finish(tx, &id("two"), "x", 9))
        .unwrap();
    assert_eq!(state("x").unwrap().finished_ms, Some(9));
    assert_eq!(state("x").unwrap().last_error, None);
    assert_eq!(
        store
            .db
            .write(|tx| sync_state::start_full(tx, &id("two"), "x"))
            .unwrap(),
        2
    );
    assert_eq!(state("x").unwrap().cursor, None);
}
