//! Adding, reading and playing from a real server. It only reads, so any library will do.
//!
//! Run by `tools/navidrome/test.sh`. The address and the login come from the environment.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/speaker.rs"]
mod speaker;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Bench, PATIENCE, wait};
use rove_app::{NewServer, PcmMut, PlayFrom, Playback, Synced, TrackOrder, Wanted};
use rove_types::Secret;
use speaker::Speaker;

fn server() -> NewServer {
    let value = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    NewServer {
        name: "Home".to_owned(),
        url: value("ROVE_NAVIDROME_URL"),
        user: value("ROVE_NAVIDROME_USER"),
        password: Secret::new(value("ROVE_NAVIDROME_PASSWORD")),
    }
}

/// Takes sound until the track has come this far, and says how long that took.
fn play_to(playback: &Playback, speaker: &Speaker, position_ms: u64) -> Duration {
    let start = Instant::now();
    let mut buffer = vec![0; 256];
    while playback
        .now_playing()
        .is_none_or(|now| now.position_ms < position_ms || now.waiting)
    {
        assert_eq!(playback.problem(), None);
        assert!(start.elapsed() < PATIENCE, "{:?}", playback.now_playing());
        if let Some(render) = speaker.0.lock().unwrap().as_mut() {
            render.render(PcmMut::I32(&mut buffer));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    start.elapsed()
}

#[test]
#[ignore = "needs a Navidrome server"]
fn a_real_server_is_read_and_played() {
    let bench = Bench::new();
    let rove = bench.open();
    // It can be someone's own library.
    rove.set_report_plays(false).unwrap();
    let start = Instant::now();
    let id = wait(rove.add_server(rove.new_operation(), server())).unwrap();
    println!("signed in after {:?}", start.elapsed());
    let start = Instant::now();
    let synced = wait(rove.sync_source(rove.new_operation(), id.clone(), Wanted::News)).unwrap();
    println!("read {synced:?} in {:?}", start.elapsed());
    assert!(synced.tracks > 1);
    let start = Instant::now();
    let news = wait(rove.sync_source(rove.new_operation(), id.clone(), Wanted::News)).unwrap();
    println!("asked for news in {:?}", start.elapsed());
    assert_eq!(news, Synced::default());
    let start = Instant::now();
    let again = wait(rove.sync_source(rove.new_operation(), id, Wanted::Everything)).unwrap();
    println!("read again in {:?}", start.elapsed());
    assert_eq!(again, synced);

    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    playback
        .play(PlayFrom::Songs {
            order: TrackOrder::Title,
            row: 0,
        })
        .unwrap();
    println!("first sound after {:?}", play_to(&playback, &speaker, 1));
    let first = playback.now_playing().unwrap();
    let middle = first.duration_ms / 2;
    playback.seek_ms(middle);
    println!(
        "sound after a seek in {:?}",
        play_to(&playback, &speaker, middle + 1)
    );
    assert_eq!(playback.now_playing().unwrap().title, first.title);
    playback.next();
    // Shown at once, heard a little later.
    let start = Instant::now();
    while playback.now_playing().unwrap().position_ms > middle
        || playback.now_playing().unwrap().waiting
    {
        assert!(start.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(1));
    }
    play_to(&playback, &speaker, 1);
    println!("the next after {:?}", start.elapsed());
    drop(playback);
    rove.close().unwrap();
}
