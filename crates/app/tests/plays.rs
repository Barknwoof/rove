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
use server::Server;
use speaker::Speaker;

/// Samples a second in the server's silent songs, which have one channel.
const SILENCE_RATE_HZ: usize = 8000;

fn setup(server: &Server, rove: &Arc<Rove>) -> SourceId {
    let id = wait(rove.add_server(rove.new_operation(), server.login("pw"))).unwrap();
    wait(rove.sync_source(rove.new_operation(), id.clone(), Wanted::News)).unwrap();
    id
}

/// Plays a song until exactly this much of it was heard.
fn play(rove: &Arc<Rove>, row: u32, until_ms: u64) {
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(rove), Box::new(speaker.clone())).unwrap();
    let order = TrackOrder::Title;
    playback.play(PlayFrom::Songs { order, row }).unwrap();
    let start = Instant::now();
    // Counted here, because the position is told late and this speaker is much faster than a real one.
    let mut left = usize::try_from(until_ms).unwrap() * SILENCE_RATE_HZ / 1000;
    let mut buffer = vec![0; 2048];
    while (playback.now_playing()).is_none_or(|now| now.position_ms < until_ms) {
        assert!(start.elapsed() < PATIENCE, "{:?}", playback.now_playing());
        if let Some(render) = speaker.0.lock().unwrap().as_mut() {
            let wanted = left.min(buffer.len());
            left -= render.render(PcmMut::I32(&mut buffer[..wanted]));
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
