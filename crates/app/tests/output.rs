//! What the user sees of a sound device that cannot be used.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/speaker.rs"]
mod speaker;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::Bench;
use rove_app::{
    OutputBackend, OutputError, OutputStream, PcmFormat, PlayFrom, PlayProblem, Playback, Render,
    TrackOrder,
};
use speaker::{Speaker, hear};

/// A speaker that can be unplugged.
struct Socket(Speaker, Arc<AtomicBool>);

impl OutputBackend for Socket {
    fn preferred_rate(&self) -> Option<u32> {
        None
    }

    fn open(
        &mut self,
        want: PcmFormat,
        render: Box<dyn Render>,
    ) -> Result<Box<dyn OutputStream>, OutputError> {
        if self.1.load(Ordering::Relaxed) {
            self.0.open(want, render)
        } else {
            Err(OutputError::NoDevice)
        }
    }
}

#[test]
fn play_works_again_once_there_is_a_device() {
    let bench = Bench::new();
    let rove = bench.open();
    let music = Path::new(env!("CARGO_MANIFEST_DIR")).join("../local/tests/music");
    rove.add_music_folder(&music).unwrap();
    let (speaker, plugged) = (Speaker::default(), Arc::new(AtomicBool::new(false)));
    let output = Socket(speaker.clone(), Arc::clone(&plugged));
    let playback = Playback::new(Arc::clone(&rove), Box::new(output)).unwrap();
    let from = PlayFrom::Songs {
        order: TrackOrder::Title,
        row: 0,
    };
    playback.play(from).unwrap();
    let start = Instant::now();
    while playback.now_playing().is_none_or(|now| !now.paused) {
        assert!(start.elapsed() < Duration::from_secs(10), "not paused");
        std::thread::sleep(Duration::from_millis(1));
    }
    let problem = playback.problem();
    assert_eq!(problem, Some(PlayProblem::Output(OutputError::NoDevice)));

    plugged.store(true, Ordering::Relaxed);
    playback.toggle_pause();
    // The second is reached only when the first has played.
    hear(&playback, &speaker, "Second Wind");
    assert!(!playback.now_playing().unwrap().paused);
    drop(playback);
    rove.close().unwrap();
}
