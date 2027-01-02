//! Syncing from a provider that does what the test says.

#![allow(clippy::unwrap_used)]

use rove_db::Database;
use rove_db::repo::{browse, marks, sources, sync_state};
use rove_library::pending::{self, Change};
use rove_library::playlists;
use rove_library::sync::{self, CATALOGUE, Synced, Wanted};
use rove_provider::{Cursor, Provider};
use rove_testkit::{FakeLibrary, FakeProvider, now};
use rove_types::{Item, ItemKey, ItemKind, Redacted, SourceId, Track};

struct Bench {
    _folder: tempfile::TempDir,
    db: Database,
    source: SourceId,
    provider: FakeProvider,
}

impl Bench {
    fn new(tracks: usize) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let db = Database::open(&folder.path().join("rove.db")).unwrap();
        let source = SourceId::new("home").unwrap();
        let stored = sources::Source {
            id: source.clone(),
            kind: "test".to_owned(),
            name: "Home".to_owned(),
            config_json: "{}".to_owned(),
            credential_ref: None,
            enabled: true,
        };
        db.write(move |tx| sources::add(tx, &stored)).unwrap();
        Self {
            _folder: folder,
            db,
            provider: FakeProvider::new(FakeLibrary::with_tracks(source.clone(), tracks)),
            source,
        }
    }

    /// Takes at most `steps` batches. Returns what came and whether the run is complete.
    fn run(&self, steps: usize) -> (Synced, bool) {
        let mut synced = Synced::default();
        for _ in 0..steps {
            let after: Option<Cursor> = (self.db)
                .read(|conn| sync::place(conn, &self.source, Wanted::News))
                .unwrap();
            let batch = now(self.provider.catalogue().changes(after, 10)).unwrap();
            let (source, more) = (self.source.clone(), batch.more);
            synced.add(&batch.items);
            self.db
                .write(move |tx| sync::store(tx, &source, &batch, 1_000))
                .unwrap();
            if !more {
                return (synced, true);
            }
        }
        (synced, false)
    }

    fn tracks(&self) -> usize {
        let order = browse::TrackOrder::Title;
        (self.db)
            .read(|conn| Ok(browse::all_tracks(conn, order)?.len()))
            .unwrap()
    }

    fn state(&self) -> sync_state::SyncState {
        let state = (self.db).read(|conn| sync_state::get(conn, &self.source, CATALOGUE));
        state.unwrap().unwrap()
    }
}

#[test]
fn a_run_that_is_cut_off_goes_on_where_it_was() {
    let bench = Bench::new(40);
    let (first, complete) = bench.run(2);
    assert!(!complete);
    assert_eq!(bench.state().finished_ms, None);
    let (rest, complete) = bench.run(100);
    assert!(complete);
    // Nothing was asked for twice.
    assert_eq!(first.tracks + rest.tracks, 40);
    assert_eq!(bench.tracks(), 40);
    assert_eq!(bench.state().finished_ms, Some(1_000));
    assert_eq!(bench.state().generation, 1);
}

#[test]
fn the_next_run_takes_only_changes_when_the_source_can_say() {
    let bench = Bench::new(40);
    bench.run(100);
    let gone = &bench.provider.script().made(rove_testkit::Call::Changes);
    assert!(*gone > 1);
    let track = FakeLibrary::with_tracks(bench.source.clone(), 40).keys(ItemKind::Track)[3].clone();
    bench.provider.remove(&track);
    let (synced, complete) = bench.run(1);
    assert!(complete);
    assert_eq!(synced, Synced::default());
    assert_eq!(bench.tracks(), 39);
}

#[test]
fn everything_is_read_from_the_start_unless_such_a_run_is_under_way() {
    let bench = Bench::new(40);
    let place = |wanted| {
        let place = bench
            .db
            .read(|conn| sync::place(conn, &bench.source, wanted));
        place.unwrap()
    };
    assert!(!bench.run(1).1);
    assert!(place(Wanted::News).is_some());
    assert_eq!(place(Wanted::Everything), place(Wanted::News));
    assert!(bench.run(100).1);
    assert!(place(Wanted::News).is_some());
    assert_eq!(place(Wanted::Everything), None);
}

#[test]
fn a_second_full_scan_removes_what_is_gone() {
    let bench = Bench::new(40);
    bench.run(100);
    let track = FakeLibrary::with_tracks(bench.source.clone(), 40).keys(ItemKind::Track)[3].clone();
    bench.provider.remove(&track);
    bench.provider.forget_cursors();
    // Nothing is removed before the scan is complete.
    assert!(!bench.run(1).1);
    assert_eq!(bench.tracks(), 40);
    assert!(bench.run(100).1);
    assert_eq!(bench.tracks(), 39);
    assert_eq!(bench.state().generation, 2);
}

#[test]
fn a_scan_that_the_source_begins_again_loses_nothing() {
    let bench = Bench::new(40);
    bench.run(2);
    bench.provider.forget_cursors();
    assert!(bench.run(100).1);
    assert_eq!(bench.tracks(), 40);
    assert_eq!(bench.state().generation, 1);
}

#[test]
fn a_failure_is_noted_and_keeps_the_place() {
    let bench = Bench::new(40);
    let fail = |source: SourceId| {
        let why = Redacted::text("no answer");
        bench.db.write(move |tx| sync::fail(tx, &source, &why))
    };
    // Before the first batch there is nothing to note it with.
    fail(bench.source.clone()).unwrap();
    bench.run(2);
    let before = bench.state().cursor;
    fail(bench.source.clone()).unwrap();
    assert_eq!(bench.state().last_error.as_deref(), Some("no answer"));
    assert_eq!(bench.state().cursor, before);
}

#[test]
fn a_change_stays_until_the_source_has_taken_it() {
    let bench = Bench::new(5);
    bench.run(100);
    let item = FakeLibrary::with_tracks(bench.source.clone(), 5).keys(ItemKind::Track)[2].clone();
    let change = |since_ms| Change {
        item: item.clone(),
        since_ms,
    };
    let set = |change: Change| {
        (bench.db)
            .write(move |tx| pending::set_favourite(tx, &change, true))
            .unwrap()
    };
    let waiting = || (bench.db).read(|conn| pending::waiting(conn, &bench.source));
    let starred = || (bench.db).read(|conn| marks::starred(conn, &item)).unwrap();
    assert!(set(change(Some(7))));
    assert!(set(change(None)));
    assert!(set(change(Some(9))));
    assert_eq!(
        waiting().unwrap(),
        [change(Some(9))],
        "only the last counts"
    );

    // The source brings its own state again.
    bench.provider.forget_cursors();
    bench.run(100);
    assert_eq!(starred(), Some(9));

    now(pending::deliver(&bench.provider, &change(Some(9)))).unwrap();
    // The user was faster: what was told is not the last word.
    set(change(None));
    let told = change(Some(9));
    bench.db.write(move |tx| pending::done(tx, &told)).unwrap();
    assert_eq!(waiting().unwrap(), [change(None)]);
    let told = change(None);
    bench.db.write(move |tx| pending::done(tx, &told)).unwrap();
    assert!(waiting().unwrap().is_empty());

    bench.provider.forget_cursors();
    bench.run(100);
    assert!(starred().is_some(), "the source was told that it is one");
}

#[test]
fn files_read_again_leave_the_favourites() {
    let bench = Bench::new(0);
    let library = FakeLibrary::with_tracks(bench.source.clone(), 3);
    let items = library.items.clone();
    let item = library.keys(ItemKind::Track)[0].clone();
    let change = Change {
        item: item.clone(),
        since_ms: Some(5),
    };
    let source = bench.source.clone();
    (bench.db)
        .write(move |tx| {
            sync::replace(tx, &source, &items, &[], 1)?;
            pending::set_favourite(tx, &change, false)?;
            assert!(pending::waiting(tx, &source)?.is_empty());
            sync::replace(tx, &source, &items, &[], 2)
        })
        .unwrap();
    let starred = (bench.db).read(|conn| marks::starred(conn, &item)).unwrap();
    assert_eq!(starred, Some(5));
}

#[test]
fn a_playlist_is_read_again_when_a_song_of_it_was_away() {
    let bench = Bench::new(0);
    let library = FakeLibrary::with_tracks(bench.source.clone(), 3);
    let (mut playlist, _) = library.playlists[0].clone();
    playlist.updated_ms = Some(7);
    let mut songs = library.items.iter().filter_map(|item| match item {
        Item::Track(track) => Some((**track).clone()),
        _ => None,
    });
    let mut song = songs.next().unwrap();
    song.recording_mbid = None;
    playlist.track_count = Some(1);

    let outdated = || {
        let listed = [playlist.clone()];
        let found = bench
            .db
            .read(|conn| playlists::outdated(conn, &bench.source, &listed, Wanted::News));
        found.unwrap().len()
    };
    let scan = |items: Vec<Item>| {
        let (source, all) = (bench.source.clone(), [playlist.clone()]);
        let stored = bench.db.write(move |tx| {
            sync::replace(tx, &source, &items, &[], 1)?;
            playlists::finish(tx, &source, &all, &std::collections::HashSet::new())
        });
        stored.unwrap();
    };
    let store = || {
        let (source, list, song) = (bench.source.clone(), playlist.clone(), song.clone());
        let stored = (bench.db).write(move |tx| playlists::store(tx, &source, &list, &[song]));
        stored.unwrap();
    };
    store();
    assert_eq!(outdated(), 0);
    scan(Vec::new());
    scan(vec![Item::Track(Box::new(song.clone()))]);
    assert_eq!(outdated(), 1);
    store();
    assert_eq!(outdated(), 0);
}

#[test]
fn a_folder_that_could_not_be_read_keeps_its_songs() {
    let bench = Bench::new(0);
    let song = |id: &str| {
        let key = ItemKey::new(bench.source.clone(), ItemKind::Track, id);
        Item::Track(Box::new(Track::new(key, id, "")))
    };
    let all = ["a/b/1", "a/2", "a b/3", "A/4", "5"].map(song);
    let (source, unread) = (bench.source.clone(), ["a".to_owned(), "5".to_owned()]);
    (bench.db)
        .write(move |tx| {
            sync::replace(tx, &source, &all, &[], 1)?;
            sync::replace(tx, &source, &[], &unread, 2)
        })
        .unwrap();
    let order = browse::TrackOrder::Title;
    let left = bench.db.read(|conn| browse::all_tracks(conn, order));
    let left: Vec<_> = left.unwrap().into_iter().map(|row| row.title).collect();
    assert_eq!(left, ["5", "a/2", "a/b/1"]);
}
