//! Keeping the music of a server.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/server.rs"]
mod server;
#[path = "common/speaker.rs"]
mod speaker;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Bench, PATIENCE, new_source, track, wait};
use rove_app::{
    AlbumOrder, DownloadProgress, Kept, PageAnswer, PlayFrom, Playback, Rove, TrackOrder, ViewKind,
    ViewRows, Wanted,
};
use rove_types::SourceId;
use server::Server;
use speaker::{Speaker, hear};

fn sync(rove: &Arc<Rove>, id: &SourceId) {
    wait(rove.sync_source(rove.new_operation(), id.clone(), Wanted::Everything)).unwrap();
}

fn setup(server: &Server, rove: &Arc<Rove>) -> SourceId {
    let id = wait(rove.add_server(rove.new_operation(), server.login("pw"))).unwrap();
    sync(rove, &id);
    id
}

fn rows(rove: &Rove, kind: ViewKind) -> ViewRows {
    let view = rove.open_view(kind).unwrap();
    match rove.page(view.id, view.version, 0, 10).unwrap() {
        PageAnswer::Page(page) => page.rows,
        other => panic!("{other:?}"),
    }
}

fn album(rove: &Rove) -> Kept {
    match rows(rove, ViewKind::Albums(AlbumOrder::Title)) {
        ViewRows::Albums(rows) => Kept::Album(rows[0].id),
        other => panic!("{other:?}"),
    }
}

fn songs(rove: &Rove) -> Vec<(Kept, bool)> {
    match rows(rove, ViewKind::Tracks(TrackOrder::Title)) {
        ViewRows::Tracks(rows) => rows
            .into_iter()
            .map(|row| (Kept::Track(row.id), row.downloaded))
            .collect(),
        other => panic!("{other:?}"),
    }
}

fn until(rove: &Rove, kept: Kept, reached: impl Fn(DownloadProgress) -> bool) {
    let start = Instant::now();
    while !reached(rove.download_progress(kept).unwrap()) {
        assert!(
            start.elapsed() < PATIENCE,
            "{:?}",
            rove.download_progress(kept)
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The files of a source, without the folder.
fn files(bench: &Bench, id: &SourceId) -> Vec<PathBuf> {
    let folder = bench.platform().paths.downloads().join(id.as_str());
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).collect()
}

#[test]
fn a_kept_album_plays_while_the_server_is_away_and_goes_when_asked() {
    let bench = Bench::new();
    let server = Server::start(&["flac-16-2-44100.flac", "flac-16-2-44100.flac"]);
    let rove = bench.open();
    let id = setup(&server, &rove);
    let kept = album(&rove);
    assert!(songs(&rove).iter().all(|(_, downloaded)| !downloaded));
    wait(rove.download(kept)).unwrap();
    until(&rove, kept, |progress| progress.done == 2);
    assert!(songs(&rove).iter().all(|(_, downloaded)| *downloaded));
    assert_eq!(files(&bench, &id).len(), 2);
    rove.close().unwrap();
    drop(rove);

    server.take_down(true);
    let streams = server.streams().len();
    let rove = bench.open();
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    let order = TrackOrder::Title;
    playback.play(PlayFrom::Songs { order, row: 0 }).unwrap();
    hear(&playback, &speaker, "Song 0");
    hear(&playback, &speaker, "Song 1");
    playback.close();
    assert_eq!(server.streams().len(), streams);

    wait(rove.remove_download(songs(&rove)[0].0)).unwrap();
    assert_eq!(rove.download_progress(kept).unwrap().done, 1);
    assert_eq!(files(&bench, &id).len(), 1);
    rove.remove_source(&id).unwrap();
    assert!(files(&bench, &id).is_empty());
    rove.close().unwrap();
}

#[test]
fn a_download_that_was_cut_off_goes_on_where_it_stopped() {
    let bench = Bench::new();
    let server = Server::start(&[]);
    server.add_silence(60);
    server.cut_streams(100_000);
    let rove = bench.open();
    let id = setup(&server, &rove);
    let kept = album(&rove);
    wait(rove.download(kept)).unwrap();
    let start = Instant::now();
    while files(&bench, &id)
        .iter()
        .all(|file| file.metadata().unwrap().len() < 100_000)
    {
        assert!(start.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rove.download_progress(kept).unwrap().waiting, 1);
    rove.close().unwrap();
    drop(rove);

    server.cut_streams(0);
    let rove = bench.open();
    sync(&rove, &id);
    until(&rove, kept, |progress| progress.done == 1);
    assert_eq!(server.streams(), [0, 100_000]);
    assert_eq!(files(&bench, &id)[0].metadata().unwrap().len(), 960_044);
    rove.close().unwrap();
}

#[test]
fn files_of_songs_that_left_the_server_are_deleted() {
    let bench = Bench::new();
    let server = Server::start(&["flac-16-2-44100.flac", "flac-16-2-44100.flac"]);
    let rove = bench.open();
    let id = setup(&server, &rove);
    let kept = album(&rove);
    wait(rove.download(kept)).unwrap();
    until(&rove, kept, |progress| progress.done == 2);
    server.drop_last_song();
    sync(&rove, &id);
    let start = Instant::now();
    while files(&bench, &id).len() > 1 {
        assert!(start.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rove.download_progress(kept).unwrap().done, 1);
    rove.close().unwrap();
}

#[test]
fn songs_in_a_folder_are_not_downloaded() {
    let bench = Bench::new();
    let rove = bench.open();
    let mut new = new_source(None);
    new.kind = "local".to_owned();
    let source = rove.add_source(new).unwrap();
    rove.store_items(&source, vec![track(&source, 0)]).unwrap();
    let kept = songs(&rove)[0].0;
    wait(rove.download(kept)).unwrap();
    let progress = rove.download_progress(kept).unwrap();
    assert_eq!((progress.tracks, progress.waiting), (1, 0));
    rove.close().unwrap();
}
