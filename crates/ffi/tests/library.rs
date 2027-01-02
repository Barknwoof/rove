//! A server and its library, as a phone uses them.
#![allow(clippy::unwrap_used)]

#[path = "../../app/tests/common/server.rs"]
mod server;

use std::future::Future;
use std::sync::Arc;

use rove_ffi::{
    AppPaths, CoreError, NewServer, PageAnswer, PlaylistRow, RoveCore, SourceProblem, TrackOrder,
    TrackRow, ViewKind, ViewRows,
};
use server::{COVER, Server, USER};
use tempfile::TempDir;

const FILES: [&str; 2] = ["joined/first.flac", "joined/second.flac"];

fn wait<T>(future: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(future)
}

fn open(folder: &TempDir) -> Arc<RoveCore> {
    let path = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
    let paths = AppPaths {
        data: path("data"),
        cache: path("cache"),
        downloads: path("downloads"),
        logs: path("logs"),
    };
    wait(RoveCore::open(paths, None, None)).unwrap()
}

fn login(server: &Server) -> NewServer {
    NewServer {
        name: String::new(),
        url: server.url.clone(),
        user: USER.to_owned(),
        password: "pw-canary-5520".to_owned(),
    }
}

/// Adds the server, reads it and returns its source.
fn add(core: &RoveCore, server: &Server) -> String {
    let id = wait(core.add_server(core.new_operation(), login(server))).unwrap();
    wait(core.sync_source(core.new_operation(), id.clone(), false)).unwrap();
    id
}

fn rows(core: &RoveCore, kind: ViewKind) -> ViewRows {
    let view = wait(core.open_view(kind)).unwrap();
    let answer = wait(core.page(view.id, view.version, 0, 200)).unwrap();
    core.close_view(view.id);
    match answer {
        PageAnswer::Page { rows, .. } => rows,
        PageAnswer::Stale { .. } => unreachable!("nothing changes the library meanwhile"),
    }
}

fn tracks(core: &RoveCore, kind: ViewKind) -> Vec<TrackRow> {
    match rows(core, kind) {
        ViewRows::Tracks { rows } => rows,
        other => unreachable!("{other:?}"),
    }
}

fn playlists(core: &RoveCore) -> Vec<PlaylistRow> {
    match rows(core, ViewKind::Playlists) {
        ViewRows::Playlists { rows } => rows,
        other => unreachable!("{other:?}"),
    }
}

#[test]
fn a_server_is_added_read_and_searched() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(&FILES);
    let core = open(&folder);

    server.refuse(true);
    let refused = wait(core.add_server(core.new_operation(), login(&server)));
    assert!(matches!(
        refused,
        Err(CoreError::Source {
            problem: SourceProblem::AuthRejected,
            ..
        })
    ));
    assert_eq!(wait(core.servers()), Ok(Vec::new()));
    server.refuse(false);

    let id = wait(core.add_server(core.new_operation(), login(&server))).unwrap();
    let synced = wait(core.sync_source(core.new_operation(), id.clone(), true)).unwrap();
    assert_eq!((synced.tracks, synced.albums, synced.artists), (2, 1, 1));
    let servers = wait(core.servers()).unwrap();
    assert_eq!((&servers[0].id, &*servers[0].user), (&id, USER));
    assert_eq!(servers[0].url, server.url);

    let found = wait(core.search("song 1".to_owned(), 5)).unwrap();
    assert_eq!(found.tracks.len(), 1);
    assert_eq!(found.tracks[0].title, "Song 1");

    wait(core.shutdown()).unwrap();
}

#[test]
fn covers_lyrics_and_favourites_cross() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(&FILES);
    let core = open(&folder);
    let source = add(&core, &server);
    let songs = || {
        tracks(
            &core,
            ViewKind::Tracks {
                order: TrackOrder::Title,
            },
        )
    };
    let song = songs().remove(0);
    assert_eq!(song.source_id, source);

    let cover = wait(core.artwork(song.artwork.clone().unwrap(), 64));
    assert_eq!(cover.as_deref(), Ok(COVER));
    let lyrics = wait(core.lyrics(song.key.clone())).unwrap();
    let times: Vec<_> = lyrics[1].lines.iter().map(|line| line.start_ms).collect();
    assert_eq!((lyrics[0].synced, lyrics[1].synced), (false, true));
    assert_eq!(times, [Some(0), Some(600_000)]);

    wait(core.set_favourite(song.key.clone(), true)).unwrap();
    assert_eq!(wait(core.is_favourite(song.key.clone())), Ok(true));
    assert!(songs()[0].starred_ms.is_some());
    wait(core.set_favourite(song.key, false)).unwrap();
    assert!(songs()[0].starred_ms.is_none());

    let wrong = wait(core.set_favourite("not a key".to_owned(), true));
    assert!(matches!(wrong, Err(CoreError::InvalidInput { .. })));
    wait(core.shutdown()).unwrap();
}

#[test]
fn playlists_are_made_changed_and_deleted() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start(&FILES);
    let core = open(&folder);
    let source = add(&core, &server);
    let order = TrackOrder::Title;
    let keys: Vec<String> = tracks(&core, ViewKind::Tracks { order })
        .into_iter()
        .map(|track| track.key)
        .collect();

    let first = vec![keys[0].clone()];
    let id = wait(core.create_playlist(source.clone(), "Evening".to_owned(), first)).unwrap();
    wait(core.add_to_playlist(id, vec![keys[1].clone()])).unwrap();
    assert_eq!(tracks(&core, ViewKind::PlaylistTracks { id }).len(), 2);
    wait(core.take_from_playlist(id, 0, keys[0].clone())).unwrap();
    wait(core.rename_playlist(id, "Morning".to_owned())).unwrap();
    wait(core.refresh_playlist(id)).unwrap();
    assert_eq!(playlists(&core)[0].name, "Morning");
    assert_eq!(playlists(&core)[0].track_count, 1);
    let offered = wait(core.playlists_for(source)).unwrap().unwrap();
    assert_eq!(offered.len(), 1);

    wait(core.delete_playlist(id)).unwrap();
    assert!(playlists(&core).is_empty());
    wait(core.shutdown()).unwrap();
}
