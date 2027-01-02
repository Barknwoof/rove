//! Adding a music server and reading its library.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/server.rs"]
mod server;

use common::{Bench, wait};
use rove_app::{Rove, Synced, ViewKind};
use rove_types::{ErrorKind, RoveError};
use server::Server;

const PASSWORD: &str = "pw-canary-7312";
const FILES: [&str; 2] = ["joined/first.flac", "joined/second.flac"];

fn tracks(rove: &Rove) -> u32 {
    let order = rove_app::TrackOrder::Title;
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
    let synced = wait(rove.sync_source(rove.new_operation(), id.clone())).unwrap();
    let all = Synced {
        tracks: 2,
        albums: 1,
        artists: 1,
    };
    assert_eq!(synced, all);
    assert_eq!(tracks(&rove), 2);
    rove.close().unwrap();
    drop(rove);

    // The login comes from the secret store now.
    let rove = bench.open();
    server.drop_last_song();
    wait(rove.sync_source(rove.new_operation(), id)).unwrap();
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
    let error = wait(rove.sync_source(rove.new_operation(), id)).unwrap_err();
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
        let first = rove.sync_source(rove.new_operation(), id.clone());
        let second = rove.sync_source(rove.new_operation(), id.clone());
        (first.await, second.await)
    });
    // Either they overlapped and one was turned away, or they ran one after the other.
    assert!(first.is_ok() || second.is_ok(), "{first:?} {second:?}");
    assert_eq!(tracks(&rove), 2);
    wait(rove.sync_source(rove.new_operation(), id)).unwrap();
}
