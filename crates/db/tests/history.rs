//! Plays, and the counts made from them.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Store, album, id, on_album, track};
use rove_db::repo::browse::{self, TrackRow};
use rove_db::repo::plays::{self, NewPlay, Outcome};
use rove_db::repo::{sources, stats};
use rove_types::ItemKind;

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

/// An album of three long tracks and one short one.
fn library(store: &Store, source: &'static str) -> Vec<TrackRow> {
    store.scan(&id(source), move |batch| {
        let record = album(source, "lp", "LP");
        batch.album(&record, "lp band")?;
        for (number, length) in (1..).zip([200_000, 210_000, 220_000, 10_000]) {
            let song = track(
                source,
                &number.to_string(),
                &format!("Song {number}"),
                length,
            );
            batch.track(
                &on_album(song, &record, number),
                &format!("song {number} band"),
            )?;
        }
        Ok(())
    });
    let key = common::key(source, ItemKind::Track, "1");
    store
        .db
        .read(|conn| {
            let first = browse::track_by_key(conn, &key)?.unwrap();
            browse::album_tracks(conn, first.album_id.unwrap())
        })
        .unwrap()
}

fn play(uid: &str, row: &TrackRow, started_ms: i64, outcome: Outcome) -> NewPlay {
    NewPlay {
        uid: uid.to_owned(),
        device_uid: "dev".to_owned(),
        track_identity: row.identity,
        album_identity: row.album_identity,
        artist_identity: None,
        title: row.title.clone(),
        artist: row.artist_text.clone(),
        album: row.album_title.clone(),
        recording_mbid: None,
        key: Some(row.key.clone()),
        started_ms,
        tz_offset_min: 0,
        heard_ms: row.duration_ms / 2,
        duration_ms: row.duration_ms,
        outcome,
        session_id: started_ms / DAY,
        context: None,
        origin: "rove".to_owned(),
    }
}

fn record(store: &Store, play: NewPlay) -> bool {
    store.db.write(move |tx| plays::record(tx, &play)).unwrap()
}

/// Every row of every count table as text, with floats in full precision.
fn counts(store: &Store) -> Vec<String> {
    let mut rows = Vec::new();
    for sql in [
        "SELECT format('%d %d %d %d %d %d %d %!.17g %d', track_identity, plays, completions, skips,
           heard_ms, first_ms, last_ms, taste, taste_ms) FROM track_stat ORDER BY 1",
        "SELECT format('%d %d %d %d', day, track_identity, plays, heard_ms) FROM day_stat ORDER BY 1",
        "SELECT format('%d %d %d %d %d', album_id, eligible, completed, best_session, last_ms)
           FROM album_progress ORDER BY 1",
    ] {
        let read = store.db.read(|conn| {
            let mut query = conn.prepare(sql)?;
            let found = query.query_map([], |row| row.get::<_, String>(0))?;
            Ok(found.collect::<Result<Vec<_>, _>>()?)
        });
        rows.extend(read.unwrap());
    }
    rows
}

#[test]
fn plays_outlive_their_source() {
    let store = Store::with(&["a"]);
    let rows = library(&store, "a");
    for (n, row) in (0..).zip(&rows) {
        assert!(record(
            &store,
            play(&format!("p{n}"), row, n * HOUR, Outcome::Completed)
        ));
    }
    store.db.write(|tx| sources::remove(tx, &id("a"))).unwrap();
    assert_eq!(store.number("SELECT count(*) FROM track"), 0);
    assert_eq!(store.number("SELECT count(*) FROM play"), 4);
    let readable = "SELECT count(*) FROM play WHERE title LIKE 'Song _' AND artist = 'Band'
        AND album = 'LP' AND source_uid = 'a' AND remote_id IS NOT NULL";
    assert_eq!(store.number(readable), 4);
    assert_eq!(store.number("SELECT sum(plays) FROM track_stat"), 4);

    // The history attaches again when the same music returns from another source.
    store
        .db
        .write(|tx| sources::add(tx, &common::source("b")))
        .unwrap();
    let again = library(&store, "b");
    let identities = |rows: &[TrackRow]| rows.iter().map(|row| row.identity).collect::<Vec<_>>();
    assert_eq!(identities(&again), identities(&rows));
    let album_id = again[0].album_id.unwrap();
    let progress = store
        .db
        .read(|conn| stats::album(conn, album_id))
        .unwrap()
        .unwrap();
    assert_eq!((progress.eligible, progress.completed), (3, 3));
}

#[test]
fn a_play_is_counted_once() {
    let store = Store::with(&["a"]);
    let rows = library(&store, "a");
    assert!(record(&store, play("same", &rows[0], 5, Outcome::Skipped)));
    assert!(!record(&store, play("same", &rows[0], 5, Outcome::Skipped)));
    let stat = store
        .db
        .read(|conn| stats::track(conn, rows[0].identity))
        .unwrap()
        .unwrap();
    assert_eq!((stat.plays, stat.completions, stat.skips), (1, 0, 1));
    assert!(stat.taste < 0.0);
    assert_eq!(
        store
            .db
            .read(|conn| stats::track(conn, rows[1].identity))
            .unwrap(),
        None
    );
}

#[test]
fn counts_equal_a_rebuild_from_the_plays() {
    let store = Store::with(&["a", "b"]);
    let rows = library(&store, "a");
    library(&store, "b");
    let outcomes = [Outcome::Completed, Outcome::Skipped, Outcome::Partial];
    let mut seed = 12_345_u64;
    for n in 0..400 {
        // A small fixed generator: plays out of order, negative times and all time zones.
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let pick = |range: u64, shift: u32| (seed >> shift) % range;
        let started = pick(400 * 86_400_000, 11) as i64 - 20 * DAY;
        let row = &rows[pick(4, 40) as usize];
        let mut play = play(
            &format!("p{n}"),
            row,
            started,
            outcomes[pick(3, 50) as usize],
        );
        play.tz_offset_min = pick(27 * 60, 30) as i32 - 12 * 60;
        play.heard_ms = pick(300_000, 20);
        assert!(record(&store, play));
    }
    let live = counts(&store);
    assert!(live.len() > 300);
    store.db.write(stats::rebuild).unwrap();
    assert_eq!(counts(&store), live);
    assert_eq!(store.number("SELECT sum(plays) FROM day_stat"), 400);
    assert_eq!(store.number("SELECT count(*) FROM album_progress"), 2);
}

#[test]
fn days_follow_the_listeners_clock() {
    let store = Store::with(&["a"]);
    let rows = library(&store, "a");
    let mut late = play("late", &rows[0], 10 * DAY + 23 * HOUR, Outcome::Completed);
    late.tz_offset_min = 120;
    record(&store, late);
    let mut early = play("early", &rows[0], 10 * DAY + HOUR, Outcome::Completed);
    early.tz_offset_min = -120;
    record(&store, early);
    assert_eq!(store.number("SELECT max(day) FROM day_stat"), 11);
    assert_eq!(store.number("SELECT min(day) FROM day_stat"), 9);
}

#[test]
fn album_progress_follows_plays_and_catalogue() {
    let store = Store::with(&["a"]);
    let rows = library(&store, "a");
    let progress = || {
        let album_id = rows[0].album_id.unwrap();
        store.db.read(|conn| stats::album(conn, album_id)).unwrap()
    };
    assert_eq!(progress(), None);
    record(&store, play("1", &rows[0], DAY, Outcome::Completed));
    record(&store, play("2", &rows[1], DAY + 1, Outcome::Completed));
    record(&store, play("3", &rows[0], DAY + 2, Outcome::Completed));
    record(&store, play("4", &rows[2], 2 * DAY, Outcome::Completed));
    record(&store, play("5", &rows[3], 2 * DAY + 1, Outcome::Completed));
    record(&store, play("6", &rows[1], 3 * DAY, Outcome::Partial));
    let now = progress().unwrap();
    assert_eq!((now.eligible, now.completed, now.best_session), (3, 3, 2));
    assert_eq!(now.last_ms, Some(3 * DAY));

    let gone = rows[2].key.clone();
    store.scan(&id("a"), move |batch| batch.remove(&gone).map(drop));
    let now = progress().unwrap();
    assert_eq!((now.eligible, now.completed, now.best_session), (2, 2, 2));
}

#[test]
fn the_last_play_is_known_per_device() {
    let store = Store::with(&["a"]);
    let rows = library(&store, "a");
    assert_eq!(
        store.db.read(|conn| plays::last(conn, "dev")).unwrap(),
        None
    );
    record(&store, play("1", &rows[0], 3 * DAY, Outcome::Completed));
    record(&store, play("2", &rows[0], DAY, Outcome::Completed));
    let mut other = play("3", &rows[0], 9 * DAY, Outcome::Completed);
    other.device_uid = "other".to_owned();
    record(&store, other);
    let last = store
        .db
        .read(|conn| plays::last(conn, "dev"))
        .unwrap()
        .unwrap();
    assert_eq!(
        (last.session_id, last.started_ms, last.heard_ms),
        (3, 3 * DAY, 100_000)
    );
}
