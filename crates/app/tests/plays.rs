//! Telling a server what was played.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/server.rs"]
mod server;
#[path = "common/speaker.rs"]
mod speaker;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Bench, PATIENCE, wait};
use rove_app::{PcmMut, PlayFrom, Playback, Rove, TrackOrder, Wanted};
use rove_types::SourceId;
use server::{PlayAnswer, Server};
use speaker::Speaker;

fn setup(server: &Server, rove: &Arc<Rove>) -> SourceId {
    let id = wait(rove.add_server(rove.new_operation(), server.login("pw"))).unwrap();
    wait(rove.sync_source(rove.new_operation(), id.clone(), Wanted::News)).unwrap();
    id
}

/// Plays a song until this much of it was heard.
fn play(rove: &Arc<Rove>, row: u32, until_ms: u64) {
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(rove), Box::new(speaker.clone())).unwrap();
    let order = TrackOrder::Title;
    playback.play(PlayFrom::Songs { order, row }).unwrap();
    let start = Instant::now();
    let mut buffer = vec![0; 2048];
    while (playback.now_playing()).is_none_or(|now| now.position_ms < until_ms) {
        assert!(start.elapsed() < PATIENCE, "{:?}", playback.now_playing());
        if let Some(render) = speaker.0.lock().unwrap().as_mut() {
            render.render(PcmMut::I32(&mut buffer));
        }
        std::thread::sleep(Duration::from_micros(200));
    }
    // Ends the play and waits until it is stored.
    playback.close();
}

fn until_plays_are(server: &Server, wanted: &[&str]) {
    let start = Instant::now();
    let ids = || -> Vec<String> { server.plays().into_iter().map(|play| play.0).collect() };
    while ids() != wanted {
        assert!(start.elapsed() < PATIENCE, "{:?}", ids());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_server_hears_of_half_a_song_once_and_of_less_never() {
    let bench = Bench::new();
    let server = Server::start(&[]);
    server.add_silence(40);
    server.add_silence(40);
    let rove = bench.open();
    setup(&server, &rove);
    play(&rove, 0, 10_000);
    play(&rove, 1, 25_000);
    until_plays_are(&server, &["so1"]);

    rove.set_report_plays(false).unwrap();
    play(&rove, 0, 25_000);
    rove.set_report_plays(true).unwrap();
    play(&rove, 1, 25_000);
    until_plays_are(&server, &["so1", "so1"]);
    rove.close().unwrap();
}

#[test]
fn a_play_waits_for_the_server_also_through_a_restart() {
    let bench = Bench::new();
    let server = Server::start(&[]);
    server.add_silence(40);
    let rove = bench.open();
    let id = setup(&server, &rove);
    server.only_stream(true);
    play(&rove, 0, 25_000);
    rove.close().unwrap();
    drop(rove);
    assert!(server.plays().is_empty());

    server.only_stream(false);
    let rove = bench.open();
    wait(rove.sync_source(rove.new_operation(), id.clone(), Wanted::News)).unwrap();
    until_plays_are(&server, &["so0"]);
    // Nothing is told again.
    wait(rove.sync_source(rove.new_operation(), id, Wanted::News)).unwrap();
    rove.close().unwrap();
    assert_eq!(server.plays().len(), 1);
    assert!(server.plays()[0].1 > 0);
}

/// A session that plays songs while the server is away, so that their plays wait.
fn with_waiting_plays(bench: &Bench, server: &Server, songs: u32) -> (Arc<Rove>, SourceId) {
    for _ in 0..songs {
        server.add_silence(40);
    }
    let rove = bench.open();
    let id = setup(server, &rove);
    server.only_stream(true);
    for row in 0..songs {
        play(&rove, row, 25_000);
        bench.clock.advance(Duration::from_secs(40));
    }
    rove.close().unwrap();
    server.only_stream(false);
    (bench.open(), id)
}

fn until_tried(server: &Server, times: usize) {
    let start = Instant::now();
    while server.play_tries() < times {
        assert!(start.elapsed() < PATIENCE, "{}", server.play_tries());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_play_is_not_told_again_if_only_the_answer_was_lost() {
    let bench = Bench::new();
    let server = Server::start(&[]);
    let (rove, id) = with_waiting_plays(&bench, &server, 2);
    server.answer_plays(PlayAnswer::Lost);
    wait(rove.sync_source(rove.new_operation(), id, Wanted::News)).unwrap();
    until_tried(&server, 1);
    server.answer_plays(PlayAnswer::Sent);
    until_tried(&server, 2);
    until_plays_are(&server, &["so0", "so1"]);
    rove.close().unwrap();
}

#[test]
fn closing_while_a_play_is_told_does_not_tell_it_again() {
    let bench = Bench::new();
    let server = Server::start(&[]);
    let (rove, id) = with_waiting_plays(&bench, &server, 2);
    server.answer_plays(PlayAnswer::Held);
    wait(rove.sync_source(rove.new_operation(), id.clone(), Wanted::News)).unwrap();
    until_plays_are(&server, &["so0"]);
    rove.close().unwrap();
    drop(rove);

    server.answer_plays(PlayAnswer::Sent);
    let rove = bench.open();
    wait(rove.sync_source(rove.new_operation(), id, Wanted::News)).unwrap();
    until_tried(&server, 2);
    until_plays_are(&server, &["so0", "so1"]);
    rove.close().unwrap();
}

#[test]
fn an_unclear_answer_costs_one_play_and_not_all_that_wait() {
    let bench = Bench::new();
    let server = Server::start(&[]);
    let (rove, id) = with_waiting_plays(&bench, &server, 3);
    server.garble(Some("scrobble"));
    wait(rove.sync_source(rove.new_operation(), id, Wanted::News)).unwrap();
    until_tried(&server, 1);
    // Long enough for the others to follow at once, and shorter than the pause.
    std::thread::sleep(Duration::from_secs(1));
    server.garble(None);
    until_plays_are(&server, &["so1", "so2"]);
    rove.close().unwrap();
}

#[test]
fn a_refused_play_waits_for_the_next_sign_in() {
    let bench = Bench::new();
    let server = Server::start(&[]);
    let (rove, id) = with_waiting_plays(&bench, &server, 2);
    server.answer_plays(PlayAnswer::Refused);
    wait(rove.sync_source(rove.new_operation(), id.clone(), Wanted::News)).unwrap();
    until_tried(&server, 1);
    server.answer_plays(PlayAnswer::Sent);
    rove.close().unwrap();
    assert!(server.plays().is_empty());

    let rove = bench.open();
    wait(rove.sync_source(rove.new_operation(), id, Wanted::News)).unwrap();
    until_plays_are(&server, &["so0", "so1"]);
    rove.close().unwrap();
}
