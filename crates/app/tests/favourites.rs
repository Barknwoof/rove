//! Favourites, here and on a server.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/server.rs"]
mod server;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Bench, PATIENCE, wait};
use rove_app::{PageAnswer, Rove, TrackOrder, ViewKind, ViewRows, Wanted};
use rove_types::{ItemKey, ItemKind, RoveError, SourceId};
use server::Server;

const FILES: [&str; 2] = ["joined/first.flac", "joined/second.flac"];

fn favourites(rove: &Rove) -> Vec<String> {
    let order = TrackOrder::Favourites;
    let view = rove.open_view(ViewKind::Tracks(order)).unwrap();
    let page = rove.page(view.id, view.version, 0, 10).unwrap();
    rove.close_view(view.id);
    let PageAnswer::Page(page) = page else {
        panic!("stale")
    };
    let ViewRows::Tracks(rows) = page.rows else {
        panic!("not tracks")
    };
    assert_eq!(page.total as usize, rows.len());
    rows.into_iter().map(|row| row.title).collect()
}

fn song(source: &SourceId, id: &str) -> ItemKey {
    ItemKey::new(source.clone(), ItemKind::Track, id)
}

fn read(rove: &Arc<Rove>, source: &SourceId, wanted: Wanted) {
    wait(rove.sync_source(rove.new_operation(), source.clone(), wanted)).unwrap();
}

fn until_stars_are(server: &Server, wanted: &[&str]) {
    let start = Instant::now();
    while server.stars() != wanted {
        assert!(start.elapsed() < PATIENCE, "{:?}", server.stars());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_favourite_is_kept_here_and_on_the_server() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    let rove = bench.open();
    let source = wait(rove.add_server(rove.new_operation(), server.login("pw"))).unwrap();
    read(&rove, &source, Wanted::News);
    assert!(favourites(&rove).is_empty());

    wait(rove.set_favourite(song(&source, "so0"), true)).unwrap();
    assert_eq!(favourites(&rove), ["Song 0"]);
    assert!(rove.is_favourite(&song(&source, "so0")).unwrap());
    until_stars_are(&server, &["so0"]);
    bench.clock.advance(Duration::from_secs(5));
    wait(rove.set_favourite(song(&source, "so1"), true)).unwrap();
    assert_eq!(favourites(&rove), ["Song 1", "Song 0"], "the latest first");
    wait(rove.set_favourite(song(&source, "so0"), false)).unwrap();
    until_stars_are(&server, &["so1"]);
    read(&rove, &source, Wanted::Everything);
    assert_eq!(favourites(&rove), ["Song 1"]);

    let gone = wait(rove.set_favourite(song(&source, "so9"), true));
    assert_eq!(gone, Err(RoveError::NotFound { what: "item" }));
    rove.close().unwrap();
}

#[test]
fn a_favourite_made_while_the_server_is_away_arrives_after_the_next_start() {
    let bench = Bench::new();
    let server = Server::start(&FILES);
    let rove = bench.open();
    let source = wait(rove.add_server(rove.new_operation(), server.login("pw"))).unwrap();
    read(&rove, &source, Wanted::News);
    server.take_down(true);
    wait(rove.set_favourite(song(&source, "so1"), true)).unwrap();
    rove.close().unwrap();
    drop(rove);
    assert!(server.stars().is_empty());

    server.take_down(false);
    let rove = bench.open();
    // What the server says about its songs is older than the change and must not undo it.
    read(&rove, &source, Wanted::Everything);
    assert_eq!(favourites(&rove), ["Song 1"]);
    until_stars_are(&server, &["so1"]);
    rove.close().unwrap();
}
