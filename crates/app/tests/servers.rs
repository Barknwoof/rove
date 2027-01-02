//! Adding a music server and reading its library.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/server.rs"]
mod server;
#[path = "common/speaker.rs"]
mod speaker;

use std::sync::Arc;
use std::time::Instant;

use common::{Bench, PATIENCE, wait};
use rove_app::{
    NowPlaying, PlayFrom, PlayProblem, Playback, Rove, SearchLimits, Synced, TrackOrder, ViewKind,
    Wanted,
};
use rove_types::{ErrorKind, RoveError, Secret};
use server::Server;
use speaker::{Speaker, hear};

const PASSWORD: &str = "pw-canary-7312";
const FILES: [&str; 2] = ["joined/first.flac", "joined/second.flac"];

fn tracks(rove: &Rove) -> u32 {
    let order = TrackOrder::Title;
    let view = rove.open_view(ViewKind::Tracks(order)).unwrap();
    rove.close_view(view.id);
    view.total
}

#[test]
fn a_server_is_added_and_read_also_after_a_restart() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login(PASSWORD))).unwrap();
    let source = &rove.sources().unwrap()[0];
    assert_eq!((&source.id, &*source.name), (&id, "Home"));
    assert!(source.has_credential);
    let synced = wait(rove.sync_source(rove.new_operation(), id.clone(), Wanted::News)).unwrap();
    let all = Synced {
        tracks: 2,
        albums: 1,
        artists: 1,
        playlists: 0,
    };
    assert_eq!(synced, all);
    assert_eq!(tracks(&rove), 2);
    rove.close().unwrap();
    drop(rove);

    // The login comes from the secret store now.
    let rove = bench.open();
    server.drop_last_song();
    wait(rove.sync_source(rove.new_operation(), id, Wanted::News)).unwrap();
    assert_eq!(tracks(&rove), 1);
    rove.close().unwrap();
    for file in std::fs::read_dir(bench.folder.path()).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        assert!(
            !bytes
                .windows(PASSWORD.len())
                .any(|part| part == PASSWORD.as_bytes())
        );
    }
}

#[test]
fn a_refused_login_stores_nothing() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    server.refuse(true);
    let rove = bench.open();
    let error = wait(rove.add_server(rove.new_operation(), server.login(PASSWORD))).unwrap_err();
    assert!(
        matches!(
            &error,
            RoveError::Source {
                kind: ErrorKind::AuthRejected,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(server.sign_ins(), 1);
    assert!(rove.sources().unwrap().is_empty());
    assert_eq!(bench.secrets.len(), 0);
}

#[test]
fn adding_an_account_again_replaces_its_password() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    let rove = bench.open();
    let first = wait(rove.add_server(rove.new_operation(), server.login("old"))).unwrap();
    let second = wait(rove.add_server(rove.new_operation(), server.login(PASSWORD))).unwrap();
    assert_eq!(first, second);
    assert_eq!(rove.sources().unwrap().len(), 1);
    let held: Vec<Vec<u8>> = bench
        .secrets
        .items
        .lock()
        .unwrap()
        .values()
        .cloned()
        .collect();
    assert_eq!(held, [PASSWORD.as_bytes()]);
}

#[test]
fn a_login_that_is_gone_is_reported_without_asking_the_server() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login(PASSWORD))).unwrap();
    rove.close().unwrap();
    drop(rove);
    bench.secrets.items.lock().unwrap().clear();
    let rove = bench.open();
    let error = wait(rove.sync_source(rove.new_operation(), id, Wanted::News)).unwrap_err();
    assert_eq!(error, RoveError::NotFound { what: "login" });
    assert_eq!(server.sign_ins(), 1);
}

#[test]
fn two_runs_for_one_server_do_not_mix() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login(PASSWORD))).unwrap();
    let (first, second) = wait(async {
        let first = rove.sync_source(rove.new_operation(), id.clone(), Wanted::News);
        let second = rove.sync_source(rove.new_operation(), id.clone(), Wanted::News);
        (first.await, second.await)
    });
    // Either they overlapped and one was turned away, or they ran one after the other.
    assert!(first.is_ok() || second.is_ok(), "{first:?} {second:?}");
    assert_eq!(tracks(&rove), 2);
    wait(rove.sync_source(rove.new_operation(), id, Wanted::News)).unwrap();
}

fn songs(row: u32) -> PlayFrom {
    PlayFrom::Songs {
        order: TrackOrder::Title,
        row,
    }
}

fn until(playback: &Playback, done: impl Fn(&Playback, NowPlaying) -> bool) {
    let start = Instant::now();
    while !playback
        .now_playing()
        .is_some_and(|now| done(playback, now))
    {
        assert!(start.elapsed() < PATIENCE, "{:?}", playback.now_playing());
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn songs_of_a_server_play_and_come_back_after_a_restart() {
    let bench = Bench::new();
    let server = Server::start(&["flac-16-2-44100.flac"; 3]);
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login(PASSWORD))).unwrap();
    wait(rove.sync_source(rove.new_operation(), id, Wanted::News)).unwrap();
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    playback.play(songs(0)).unwrap();
    hear(&playback, &speaker, "Song 0");
    until(&playback, |playback, now| {
        !now.waiting && playback.signal().is_some()
    });
    assert!(playback.signal().unwrap().path.lossless_source);
    hear(&playback, &speaker, "Song 1");
    assert_eq!(playback.problem(), None);
    playback.toggle_pause();
    playback.save_place().unwrap();
    drop(playback);
    rove.close().unwrap();
    drop(rove);

    let rove = bench.open();
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    playback.restore().unwrap();
    until(&playback, |_, now| now.title == "Song 1" && now.paused);
    playback.toggle_pause();
    hear(&playback, &speaker, "Song 2");
    drop(playback);
    rove.close().unwrap();
}

#[test]
fn a_server_that_is_away_pauses_playback_and_a_refusal_is_told_apart() {
    let bench = Bench::new();
    let server = Server::start(&["flac-16-2-44100.flac"; 2]);
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login(PASSWORD))).unwrap();
    wait(rove.sync_source(rove.new_operation(), id, Wanted::News)).unwrap();
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();

    server.take_down(true);
    playback.play(songs(0)).unwrap();
    until(&playback, |playback, now| {
        now.paused && playback.problem() == Some(PlayProblem::ServerAway)
    });
    assert_eq!(playback.now_playing().unwrap().title, "Song 0");

    server.take_down(false);
    server.refuse(true);
    playback.toggle_pause();
    until(&playback, |playback, now| {
        now.paused && playback.problem() == Some(PlayProblem::ServerRefused)
    });

    // Signing in again is all it takes.
    server.refuse(false);
    wait(rove.add_server(rove.new_operation(), server.login(PASSWORD))).unwrap();
    playback.toggle_pause();
    hear(&playback, &speaker, "Song 1");
    assert_eq!(playback.problem(), None);
    drop(playback);
    rove.close().unwrap();
}

#[test]
fn a_cover_is_kept_while_the_server_is_away_and_goes_with_it() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login(PASSWORD))).unwrap();
    wait(rove.sync_source(rove.new_operation(), id.clone(), Wanted::News)).unwrap();
    let limits = SearchLimits {
        tracks: 1,
        albums: 0,
        artists: 0,
    };
    let track = rove.search("song", limits).unwrap().tracks.remove(0);
    let cover = track.artwork.unwrap();
    assert_eq!(
        wait(rove.artwork(cover.clone(), 64)).unwrap(),
        server::COVER
    );
    server.take_down(true);
    assert_eq!(
        wait(rove.artwork(cover.clone(), 64)).unwrap(),
        server::COVER
    );
    assert!(wait(rove.artwork(cover.clone(), 65)).is_err());
    rove.remove_source(&id).unwrap();
    assert!(wait(rove.artwork(cover, 64)).is_err());
}

#[test]
fn reading_again_signs_in_again_after_a_refusal() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login(PASSWORD))).unwrap();
    let read = || {
        let run = rove.sync_source(rove.new_operation(), id.clone(), Wanted::Everything);
        wait(run)
    };
    read().unwrap();
    server.refuse(true);
    assert!(read().is_err());
    server.refuse(false);
    read().unwrap();
}

#[test]
fn a_login_changed_while_the_old_one_is_read_is_used() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login("old"))).unwrap();
    let (other, source) = (Arc::clone(&rove), id.clone());
    *bench.secrets.after_read.lock().unwrap() = Some(Box::new(move || {
        let new = Some(Secret::new("new".to_owned()));
        other.set_source_credential(&source, new).unwrap();
    }));
    for _ in 0..2 {
        wait(rove.check_source(rove.new_operation(), id.clone())).unwrap();
    }
    let last = bench.secrets.last_read.lock().unwrap().clone();
    assert_eq!(last.as_deref(), Some(&b"new"[..]));
}
