//! Opening, settings, events and closing.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use common::{Bench, PATIENCE, listen, new_source, track, tracks, wait};
use rove_app::{Event, EventListener, LibraryChange, Rove, TrackOrder, ViewKind};
use rove_db::rusqlite::Connection;
use rove_types::{AppConfig, ConfigError, RoveError, StorageErrorKind};

const TRACKS: Event = Event::Library(LibraryChange {
    tracks: true,
    albums: false,
    artists: false,
    playlists: false,
});

fn total(rove: &Rove) -> u32 {
    let view = rove.open_view(ViewKind::Tracks(TrackOrder::Title)).unwrap();
    view.total
}

#[test]
fn settings_survive_a_restart() {
    let bench = Bench::new();
    let rove = bench.open();
    assert_eq!(rove.config(), AppConfig::default());
    let mut config = rove.config();
    config.playback.volume_percent = 35;
    rove.set_config(config.clone()).unwrap();
    assert_eq!(rove.config(), config);

    let mut wrong = config.clone();
    wrong.playback.volume_percent = 101;
    assert!(matches!(
        rove.set_config(wrong),
        Err(RoveError::Config(ConfigError::OutOfRange { .. }))
    ));
    assert_eq!(rove.config(), config);
    rove.close().unwrap();
    rove.close().unwrap();
    assert!(matches!(
        rove.set_config(AppConfig::default()),
        Err(RoveError::Storage {
            kind: StorageErrorKind::Closed,
            ..
        })
    ));

    assert_eq!(bench.open().config(), config);
}

#[test]
fn a_newer_database_is_refused_and_left_alone() {
    let bench = Bench::new();
    bench.open().close().unwrap();
    let path = bench.folder.path().join("rove.db");
    let newer = Rove::version().schema + 1;
    let conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "user_version", newer).unwrap();
    drop(conn);
    let before = std::fs::read(&path).unwrap();

    let Err(error) = Rove::open(bench.platform()) else {
        panic!("a newer database was opened");
    };
    let RoveError::Storage { kind, detail } = error else {
        panic!("{error:?}");
    };
    assert_eq!(kind, StorageErrorKind::NewerSchema);
    assert!(detail.contains(&newer.to_string()), "{detail}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn events_are_ordered_and_library_changes_merged() {
    let bench = Bench::new();
    let rove = bench.open();
    let source = rove.add_source(new_source(None)).unwrap();
    let events = listen(&rove);

    rove.store_items(&source, vec![track(&source, 0)]).unwrap();
    assert_eq!(events.recv_timeout(PATIENCE), Ok(TRACKS));

    // The clock stands still, so all of these belong to one event that is not due.
    for number in 1..50 {
        rove.store_items(&source, vec![track(&source, number)])
            .unwrap();
    }
    rove.set_config(AppConfig::default()).unwrap();
    assert_eq!(events.recv_timeout(PATIENCE), Ok(Event::ConfigChanged));
    bench.clock.advance(Duration::from_millis(99));
    assert_eq!(
        events.recv_timeout(Duration::from_millis(300)),
        Err(RecvTimeoutError::Timeout)
    );
    bench.clock.advance(Duration::from_millis(1));
    assert_eq!(events.recv_timeout(PATIENCE), Ok(TRACKS));

    // Closing delivers what is held back, and then lets go of the listener.
    rove.store_items(&source, vec![track(&source, 50)]).unwrap();
    rove.close().unwrap();
    assert_eq!(events.recv_timeout(PATIENCE), Ok(TRACKS));
    assert_eq!(
        events.recv_timeout(PATIENCE),
        Err(RecvTimeoutError::Disconnected)
    );
}

#[test]
fn a_listener_that_panics_does_not_end_the_stream() {
    struct Faulty(AtomicUsize, std::sync::mpsc::Sender<()>);
    impl EventListener for Faulty {
        fn on_event(&self, _: Event) {
            if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                panic!("expected by the test");
            }
            self.1.send(()).unwrap();
        }
    }
    let rove = Bench::new().open();
    let (sender, second) = channel();
    rove.set_event_listener(Some(Arc::new(Faulty(AtomicUsize::new(0), sender))));
    rove.set_config(AppConfig::default()).unwrap();
    rove.set_config(AppConfig::default()).unwrap();
    second.recv_timeout(PATIENCE).unwrap();
}

#[test]
fn closing_stores_every_accepted_write() {
    let bench = Bench::new();
    let rove = bench.open();
    let source = rove.add_source(new_source(None)).unwrap();
    for part in 0..200 {
        let source = source.clone();
        // The answer is not waited for.
        drop(rove.run_blocking(move |rove| {
            rove.store_items(&source, tracks(&source, part * 5..part * 5 + 5))
        }));
    }
    rove.close().unwrap();

    let late = wait(rove.run_blocking(|_| Ok(())));
    assert!(matches!(
        late,
        Err(RoveError::Storage {
            kind: StorageErrorKind::Closed,
            ..
        })
    ));
    assert_eq!(total(&bench.open()), 1000);
}

#[test]
fn dropping_the_session_without_closing_is_clean() {
    let bench = Bench::new();
    let rove = bench.open();
    let source = rove.add_source(new_source(None)).unwrap();
    let (release, held) = channel::<()>();
    let call = {
        let source = source.clone();
        rove.run_blocking(move |rove| {
            held.recv().unwrap();
            rove.store_items(&source, vec![track(&source, 1)])
        })
    };
    // The call is now the last owner, so the session ends on a thread of its own runtime.
    drop(rove);
    release.send(()).unwrap();
    wait(call).unwrap();
    assert_eq!(total(&bench.open()), 1);
}

#[test]
fn a_panic_in_a_call_becomes_an_error() {
    let rove = Bench::new().open();
    let result = wait(rove.run_blocking(|_| -> Result<(), RoveError> { panic!("expected") }));
    assert!(matches!(result, Err(RoveError::Internal { .. })));
    rove.close().unwrap();
}
