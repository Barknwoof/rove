//! Playlists of a music server.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/server.rs"]
mod server;
#[path = "common/speaker.rs"]
mod speaker;

use std::sync::Arc;

use common::{Bench, wait};
use rove_app::{
    PageAnswer, PlayFrom, Playback, PlaylistRow, Rove, TrackRow, ViewKind, ViewRows, Wanted,
};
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
