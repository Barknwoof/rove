//! Listens stored in a real database.

#![allow(clippy::unwrap_used)]

use rove_db::Database;
use rove_db::repo::browse;
use rove_db::repo::catalogue;
use rove_db::repo::plays;
use rove_db::repo::sources::{self, Source};
use rove_intel::recorder::{self, Ended, Listen, SESSION_GAP_MS};
use rove_types::{Artist, ArtistCredit, CreditRole, ItemKey, ItemKind, SourceId, Track};
use tempfile::TempDir;

const LENGTH: u64 = 200_000;
const MBID: &str = "b1a9c0e9-d987-4042-ae91-78d6a3267d69";

struct Store {
    _folder: TempDir,
    db: Database,
    track: i64,
}

fn key(kind: ItemKind, id: &str) -> ItemKey {
    ItemKey::new(SourceId::new("home").unwrap(), kind, id)
}

/// One track, by a performer and a main artist.
fn store() -> Store {
    let folder = tempfile::tempdir().unwrap();
    let db = Database::open(&folder.path().join("rove.db")).unwrap();
    db.write(|tx| {
        let source = Source {
            id: SourceId::new("home").unwrap(),
            kind: "test".to_owned(),
            name: "Home".to_owned(),
            config_json: "{}".to_owned(),
            credential_ref: None,
            enabled: true,
        };
        sources::add(tx, &source)?;
        catalogue::batch(tx, &source.id, 1, |batch| {
            let mut credits = Vec::new();
            for (id, role) in [("guest", CreditRole::Performer), ("band", CreditRole::Main)] {
                let key = key(ItemKind::Artist, id);
                batch.artist(&Artist::new(key.clone(), id), "")?;
                credits.push(ArtistCredit {
                    key: Some(key),
                    name: id.to_owned(),
                    role,
                });
            }
            let track = Track {
                duration_ms: LENGTH,
                credits,
                recording_mbid: Some(MBID.to_owned()),
                ..Track::new(key(ItemKind::Track, "1"), "Song", "band")
            };
            batch.track(&track, "")
        })
    })
    .unwrap();
    let track = db
        .read(|conn| browse::track_by_key(conn, &key(ItemKind::Track, "1")))
        .unwrap()
        .unwrap()
        .identity;
    Store {
        _folder: folder,
        db,
        track,
    }
}

impl Store {
    fn record(&self, started_ms: i64, heard_ms: u64) -> bool {
        let listen = Listen {
            track_identity: self.track,
            album_identity: None,
            title: "Song".to_owned(),
            artist: "band".to_owned(),
            album: None,
            key: Some(key(ItemKind::Track, "1")),
            started_ms,
            heard_ms,
            duration_ms: LENGTH,
            ended: Ended::AtEnd,
            context: Some("album".to_owned()),
        };
        self.db
            .write(move |tx| recorder::record(tx, listen))
            .unwrap()
    }

    fn text(&self, sql: &str) -> Option<String> {
        self.db
            .read(|conn| Ok(conn.query_row(sql, [], |row| row.get(0))?))
            .unwrap()
    }
}

#[test]
fn a_play_says_what_was_heard_and_where() {
    let store = store();
    assert!(store.record(1_000_000, LENGTH));
    let play = store.text(
        "SELECT format('%s %s %d %d %d %s %s %s', p.recording_mbid, a.name, p.heard_ms, p.completed,
           p.session_id, p.source_uid, p.context, p.origin)
         FROM play p JOIN artist a ON a.identity_id = p.artist_identity",
    );
    let expected = format!("{MBID} band 200000 1 1000000 home album rove");
    assert_eq!(play, Some(expected));
    assert_eq!(
        store.text("SELECT format('%d %d', plays, completions) FROM track_stat"),
        Some("1 1".to_owned())
    );
}

#[test]
fn nothing_heard_is_no_play() {
    let store = store();
    assert!(!store.record(1_000_000, 0));
    assert_eq!(
        store.text("SELECT format('%d', count(*)) FROM play"),
        Some("0".to_owned())
    );
}

#[test]
fn plays_share_a_device_and_a_session_but_never_a_name() {
    let store = store();
    let second = 1_000_000 + 200_000;
    let later = second + 200_000 + SESSION_GAP_MS;
    for started in [1_000_000, second, later] {
        assert!(store.record(started, LENGTH));
    }
    let counts = store.text(
        "SELECT format('%d %d %d', count(DISTINCT uid), count(DISTINCT device_uid), min(length(uid)))
         FROM play",
    );
    assert_eq!(counts, Some("3 1 32".to_owned()));
    let sessions =
        store.text("SELECT group_concat(session_id, ' ') FROM (SELECT * FROM play ORDER BY id)");
    assert_eq!(sessions, Some(format!("1000000 1000000 {later}")));
}

#[test]
fn a_clock_that_was_set_back_breaks_only_one_session() {
    let store = store();
    let back = 10_000_000;
    for started in [90_000_000, back, back + 200_000] {
        assert!(store.record(started, LENGTH));
    }
    let sessions =
        store.text("SELECT group_concat(session_id, ' ') FROM (SELECT * FROM play ORDER BY id)");
    assert_eq!(sessions, Some(format!("90000000 {back} {back}")));
}

#[test]
fn a_track_that_left_the_library_is_still_recorded() {
    let store = store();
    store
        .db
        .write(|tx| sources::remove(tx, &SourceId::new("home").unwrap()))
        .unwrap();
    assert!(store.record(1_000_000, LENGTH));
    let play = store.text("SELECT title || ' ' || (artist_identity IS NULL) FROM play");
    assert_eq!(play, Some("Song 1".to_owned()));
}

/// Run by the test below in a process of its own, because the time zone belongs to the process.
#[test]
#[ignore = "needs the time zone set by another test"]
fn the_offset_in_central_europe() {
    let store = store();
    let offset = |at_ms| {
        store
            .db
            .read(move |conn| plays::utc_offset_min(conn, at_ms))
            .unwrap()
    };
    // 2024-01-15 and 2024-07-15, noon UTC.
    assert_eq!(offset(1_705_320_000_000), 60);
    assert_eq!(offset(1_721_044_800_000), 120);
}

#[cfg(unix)]
#[test]
fn the_offset_follows_the_time_zone_and_its_summer_time() {
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "the_offset_in_central_europe", "--ignored"])
        // Spelled out, so that no time zone files are needed.
        .env("TZ", "CET-1CEST,M3.5.0,M10.5.0/3")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success() && said.contains("1 passed"), "{said}");
}
