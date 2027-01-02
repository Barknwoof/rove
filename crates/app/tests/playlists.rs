//! Playlists of a music server.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/server.rs"]
mod server;
#[path = "common/speaker.rs"]
mod speaker;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Bench, PATIENCE, wait};
use rove_app::{
    PageAnswer, PlayFrom, Playback, PlaylistRow, Rove, TrackRow, ViewKind, ViewRows, Wanted,
};
use rove_types::{ItemKey, ItemKind};
use server::Server;
use speaker::{Speaker, hear};

const FILES: [&str; 3] = [
    "joined/first.flac",
    "joined/second.flac",
    "joined/first.flac",
];

fn rows(rove: &Rove, kind: ViewKind) -> ViewRows {
    let view = rove.open_view(kind).unwrap();
    let answer = rove.page(view.id, view.version, 0, 200).unwrap();
    rove.close_view(view.id);
    match answer {
        PageAnswer::Page(page) => page.rows,
        PageAnswer::Stale { .. } => panic!("nothing else writes"),
    }
}

fn playlists(rove: &Rove) -> Vec<PlaylistRow> {
    match rows(rove, ViewKind::Playlists) {
        ViewRows::Playlists(rows) => rows,
        other => panic!("{other:?}"),
    }
}

fn titles(rove: &Rove, playlist: &PlaylistRow) -> Vec<String> {
    match rows(rove, ViewKind::PlaylistTracks(playlist.id)) {
        ViewRows::Tracks(rows) => rows.into_iter().map(|row: TrackRow| row.title).collect(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn playlists_follow_the_server_and_only_what_changed_is_read() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    server.add_playlist("night", &[2, 0, 2]);
    server.add_playlist("Morning", &[1]);
    for at in 0..6 {
        server.add_playlist(&format!("z{at}"), &[]);
    }
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login("pw"))).unwrap();
    let sync = |wanted| {
        let run = rove.sync_source(rove.new_operation(), id.clone(), wanted);
        wait(run).unwrap().playlists
    };
    assert_eq!(sync(Wanted::News), 8);
    let all = playlists(&rove);
    let names: Vec<_> = all
        .iter()
        .map(|row| (&*row.name, row.track_count))
        .collect();
    assert_eq!(names[..3], [("Morning", 1), ("night", 3), ("z0", 0)]);
    assert!(all[1].editable && all[1].artwork.is_some());
    assert_eq!(titles(&rove, &all[1]), ["Song 2", "Song 0", "Song 2"]);

    assert_eq!(sync(Wanted::News), 0);
    server.change_playlist(0, &[0, 1], true);
    server.drop_last_playlist();
    assert_eq!(sync(Wanted::News), 1);
    let all = playlists(&rove);
    assert_eq!(all.len(), 7);
    assert_eq!(titles(&rove, &all[1]), ["Song 0", "Song 1"]);
    assert_eq!(sync(Wanted::Everything), 7);

    // As a smart playlist does.
    server.change_playlist(0, &[1, 2], false);
    assert_eq!(sync(Wanted::News), 0);
    wait(rove.refresh_playlist(all[1].id)).unwrap();
    assert_eq!(titles(&rove, &all[1]), ["Song 1", "Song 2"]);
    let reads = server.playlist_reads();
    let view = rove.open_view(ViewKind::Playlists).unwrap();
    wait(rove.refresh_playlist(all[1].id)).unwrap();
    assert_eq!(server.playlist_reads(), reads + 1);
    let after = rove.open_view(ViewKind::Playlists).unwrap();
    assert_eq!(view.version, after.version, "nothing new moves no list");

    rove.remove_source(&id).unwrap();
    assert!(playlists(&rove).is_empty());
}

#[test]
fn a_playlist_plays_in_its_order_from_the_chosen_row() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    server.add_playlist("Night", &[2, 1, 2, 0]);
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login("pw"))).unwrap();
    wait(rove.sync_source(rove.new_operation(), id, Wanted::News)).unwrap();
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    let id = playlists(&rove)[0].id;
    playback.play(PlayFrom::Playlist { id, row: 2 }).unwrap();
    hear(&playback, &speaker, "Song 2");
    playback.next();
    hear(&playback, &speaker, "Song 0");
    drop(playback);
    rove.close().unwrap();
}

#[test]
fn playlists_are_made_changed_and_deleted_on_the_server_first() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    server.add_playlist("Night", &[2, 0, 2]);
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login("pw"))).unwrap();
    wait(rove.sync_source(rove.new_operation(), id.clone(), Wanted::News)).unwrap();
    let song = |at: usize| ItemKey::new(id.clone(), ItemKind::Track, format!("so{at}"));
    let night = rove.playlists_for(&id).unwrap().unwrap()[0].id;
    let now = || {
        let all = playlists(&rove);
        let all = all.iter().map(|row| (row.name.clone(), titles(&rove, row)));
        all.collect::<Vec<_>>()
    };

    wait(rove.add_to_playlist(night, vec![song(1)])).unwrap();
    assert_eq!(now()[0].1, ["Song 2", "Song 0", "Song 2", "Song 1"]);
    wait(rove.take_from_playlist(night, 2, song(2))).unwrap();
    assert_eq!(now()[0].1, ["Song 2", "Song 0", "Song 1"]);

    // Changed elsewhere: one song is found at its new place, and of two equal ones none is guessed.
    server.change_playlist(0, &[1, 1, 0], true);
    wait(rove.take_from_playlist(night, 1, song(0))).unwrap();
    assert!(wait(rove.take_from_playlist(night, 2, song(1))).is_err());
    wait(rove.refresh_playlist(night)).unwrap();
    assert_eq!(now()[0].1, ["Song 1", "Song 1"]);

    let made = wait(rove.create_playlist(id.clone(), " New one ".into(), vec![song(0)])).unwrap();
    wait(rove.rename_playlist(night, "Day".into())).unwrap();
    let both = [("Day".to_owned(), 2), ("New one".to_owned(), 1)];
    let counts: Vec<_> = now()
        .into_iter()
        .map(|(name, songs)| (name, songs.len()))
        .collect();
    assert_eq!(counts, both);
    assert!(wait(rove.rename_playlist(night, "  ".into())).is_err());

    // Nothing changes here if the server cannot be told.
    server.take_down(true);
    assert!(wait(rove.add_to_playlist(made, vec![song(1)])).is_err());
    assert!(wait(rove.delete_playlist(made)).is_err());
    assert_eq!(now().len(), 2);
    server.take_down(false);
    wait(rove.delete_playlist(made)).unwrap();
    assert_eq!(now().len(), 1);
    wait(rove.sync_source(rove.new_operation(), id, Wanted::Everything)).unwrap();
    assert_eq!(now(), [("Day".to_owned(), vec!["Song 1".to_owned(); 2])]);
}

fn until_read(server: &Server, reads: usize) {
    let start = Instant::now();
    while server.playlist_reads() < reads {
        assert!(start.elapsed() < PATIENCE, "{}", server.playlist_reads());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn songs_taken_out_at_the_same_time_are_the_ones_that_were_meant() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    server.add_playlist("Night", &[0, 1, 2]);
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login("pw"))).unwrap();
    wait(rove.sync_source(rove.new_operation(), id.clone(), Wanted::News)).unwrap();
    let song = |at: usize| ItemKey::new(id.clone(), ItemKind::Track, format!("so{at}"));
    let night = playlists(&rove)[0].clone();

    let reads = server.playlist_reads();
    server.hold_playlist_reads(&[300, 600].map(Duration::from_millis));
    let first = rove.take_from_playlist(night.id, 0, song(0));
    until_read(&server, reads + 1);
    let second = rove.take_from_playlist(night.id, 1, song(1));
    wait(first).unwrap();
    wait(second).unwrap();
    assert_eq!(titles(&rove, &night), ["Song 2"]);
    wait(rove.refresh_playlist(night.id)).unwrap();
    assert_eq!(titles(&rove, &night), ["Song 2"]);
}

#[test]
fn what_is_changed_during_a_sync_stays() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    server.add_playlist("Night", &[0]);
    server.add_playlist("Day", &[1]);
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login("pw"))).unwrap();
    wait(rove.sync_source(rove.new_operation(), id.clone(), Wanted::News)).unwrap();
    let song = |at: usize| ItemKey::new(id.clone(), ItemKind::Track, format!("so{at}"));
    let night = playlists(&rove)[1].clone();

    let reads = server.playlist_reads();
    server.hold_playlist_reads(&[Duration::from_millis(1500); 2]);
    let sync = rove.sync_source(rove.new_operation(), id.clone(), Wanted::Everything);
    until_read(&server, reads + 2);
    let start = Instant::now();
    wait(rove.create_playlist(id.clone(), "New".into(), vec![song(2)])).unwrap();
    wait(rove.rename_playlist(night.id, "Evening".into())).unwrap();
    wait(rove.add_to_playlist(night.id, vec![song(2)])).unwrap();
    assert!(start.elapsed() < Duration::from_secs(1), "it did not wait");
    wait(sync).unwrap();

    let names = || -> Vec<String> { playlists(&rove).into_iter().map(|row| row.name).collect() };
    assert_eq!(names(), ["Day", "Evening", "New"]);
    assert_eq!(titles(&rove, &night), ["Song 0", "Song 2"]);
    wait(rove.sync_source(rove.new_operation(), id, Wanted::News)).unwrap();
    assert_eq!(names(), ["Day", "Evening", "New"]);
    assert_eq!(titles(&rove, &night), ["Song 0", "Song 2"]);
}

#[test]
fn a_playlist_that_cannot_be_read_does_not_stop_the_others() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    server.add_playlist("Night", &[0]);
    server.add_playlist("Zero", &[]);
    let rove = bench.open();
    let id = wait(rove.add_server(rove.new_operation(), server.login("pw"))).unwrap();
    let sync = |wanted| {
        let run = rove.sync_source(rove.new_operation(), id.clone(), wanted);
        wait(run).map(|synced| synced.playlists)
    };
    assert_eq!(sync(Wanted::News), Ok(2));
    server.change_playlist(0, &[1], true);
    server.drop_last_playlist();
    server.garble(Some("getPlaylist"));
    assert_eq!(sync(Wanted::News), Ok(0));
    let all = playlists(&rove);
    assert_eq!(all.len(), 1, "what is gone there goes here");
    assert_eq!(titles(&rove, &all[0]), ["Song 0"]);

    server.garble(None);
    assert_eq!(sync(Wanted::News), Ok(1));
    assert_eq!(titles(&rove, &all[0]), ["Song 1"]);
}
