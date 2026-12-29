//! The player against a virtual device that plays only when the test says so.

#![allow(clippy::unwrap_used)]

use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use rove_audio::{
    Decoder, MediaSource, OutputBackend, OutputError, OutputStream, PcmFormat, PcmMut, Render,
};
use rove_engine::{Command, Event, Player};

#[derive(Default)]
struct Device {
    render: Option<Box<dyn Render>>,
    running: bool,
    lost: bool,
    opened: Vec<PcmFormat>,
    played: Vec<i32>,
}

#[derive(Clone, Default)]
struct Virtual(Arc<Mutex<Device>>);

struct Stream(Virtual);

impl OutputBackend for Virtual {
    fn open(
        &mut self,
        want: PcmFormat,
        render: Box<dyn Render>,
    ) -> Result<Box<dyn OutputStream>, OutputError> {
        let mut device = self.0.lock().unwrap();
        device.render = Some(render);
        device.lost = false;
        device.opened.push(want);
        Ok(Box::new(Stream(self.clone())))
    }
}

impl OutputStream for Stream {
    fn set_running(&mut self, running: bool) -> Result<(), OutputError> {
        self.0.0.lock().unwrap().running = running;
        Ok(())
    }

    fn lost(&self) -> bool {
        self.0.0.lock().unwrap().lost
    }
}

impl Virtual {
    /// The device asks for one buffer of 256 samples, and only the audio in it is kept.
    fn pull(&self) {
        let mut device = self.0.lock().unwrap();
        if !device.running {
            return;
        }
        let channels = usize::from(device.opened.last().unwrap().channels);
        let mut buffer = [0; 256];
        let frames = device
            .render
            .as_mut()
            .unwrap()
            .render(PcmMut::I32(&mut buffer));
        device
            .played
            .extend_from_slice(&buffer[..frames * channels]);
    }

    fn played(&self) -> Vec<i32> {
        self.0.lock().unwrap().played.clone()
    }
}

const FIRST: &str = "joined/first.flac";
const SECOND: &str = "joined/second.flac";
const WHOLE: &str = "flac-16-2-44100.flac";
const HIGH: &str = "flac-24-2-96000.flac";

fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../audio/tests/fixtures")
        .join(name)
}

fn decoded(name: &str) -> Vec<i32> {
    let mut decoder = Decoder::open(Box::new(File::open(path(name)).unwrap())).unwrap();
    let (mut all, mut block) = (Vec::new(), Vec::new());
    while decoder.next_block(&mut block).unwrap() {
        all.extend_from_slice(&block);
    }
    all
}

fn player() -> (Player<&'static str>, Virtual) {
    let device = Virtual::default();
    let opener = |name: &&'static str| -> std::io::Result<Box<dyn MediaSource>> {
        Ok(Box::new(File::open(path(name))?))
    };
    (
        Player::new(Box::new(device.clone()), Box::new(opener)),
        device,
    )
}

fn play(player: &mut Player<&'static str>, items: &[&'static str]) {
    player.handle(Command::Play {
        items: items.to_vec(),
        start: 0,
    });
}

/// Runs until the queue has ended, and returns the events.
fn run(player: &mut Player<&'static str>, device: &Virtual) -> Vec<Event> {
    let mut events = Vec::new();
    for _ in 0..10_000 {
        player.tick();
        device.pull();
        events.extend(player.take_events());
        if events.contains(&Event::Ended) {
            return events;
        }
    }
    panic!("the queue did not end: {events:?}");
}

#[test]
fn two_tracks_reach_the_device_without_a_gap() {
    let (mut player, device) = player();
    play(&mut player, &[FIRST, SECOND]);
    let events = run(&mut player, &device);
    assert!(device.played() == decoded(WHOLE));
    assert_eq!(events, [Event::Started(1), Event::Started(2), Event::Ended]);
    assert_eq!(device.0.lock().unwrap().opened.len(), 1);
}

#[test]
fn a_device_that_races_ahead_still_reports_every_track() {
    let (mut player, device) = player();
    play(&mut player, &[FIRST, SECOND]);
    let mut events = Vec::new();
    for _ in 0..1000 {
        player.tick();
        // Far more than one step takes, so that both tracks pass between two looks.
        for _ in 0..100 {
            device.pull();
        }
        events.extend(player.take_events());
    }
    assert_eq!(events, [Event::Started(1), Event::Started(2), Event::Ended]);
}

#[test]
fn a_missing_file_in_the_middle_does_not_end_the_queue() {
    let (mut player, device) = player();
    play(&mut player, &[FIRST, "no-such.flac", SECOND]);
    let events = run(&mut player, &device);
    assert!(device.played() == decoded(WHOLE));
    assert!(
        matches!(
            events[..],
            [
                Event::Failed(2, _),
                Event::Started(1),
                Event::Started(3),
                Event::Ended
            ]
        ),
        "{events:?}"
    );
}

#[test]
fn playing_something_else_while_paused_is_heard() {
    let (mut player, device) = player();
    play(&mut player, &[WHOLE]);
    player.tick();
    player.handle(Command::Pause);
    play(&mut player, &[FIRST]);
    run(&mut player, &device);
    assert!(device.played() == decoded(FIRST));
}

#[test]
fn another_rate_reopens_the_device_after_the_last_sample() {
    let (mut player, device) = player();
    play(&mut player, &[FIRST, HIGH]);
    run(&mut player, &device);
    let mut expected = decoded(FIRST);
    expected.extend(decoded(HIGH));
    assert!(device.played() == expected);
    let rates: Vec<u32> = device
        .0
        .lock()
        .unwrap()
        .opened
        .iter()
        .map(|format| format.sample_rate_hz)
        .collect();
    assert_eq!(rates, [44_100, 96_000]);
}

#[test]
fn pause_holds_and_seek_moves() {
    let (mut player, device) = player();
    play(&mut player, &[WHOLE]);
    player.tick();
    device.pull();
    player.handle(Command::Pause);
    let held = device.played().len();
    device.pull();
    assert_eq!(device.played().len(), held);
    player.handle(Command::Resume);

    player.handle(Command::SeekMs(100));
    run(&mut player, &device);
    // Frame 4410 is 100 ms in. Nothing buffered from before the seek is heard.
    let whole = decoded(WHOLE);
    let played = device.played();
    assert!(played[..held] == whole[..held]);
    assert!(played[held..] == whole[4410 * 2..]);
}

#[test]
fn next_drops_what_was_buffered() {
    let (mut player, device) = player();
    play(&mut player, &[HIGH, FIRST]);
    player.tick();
    player.handle(Command::Next);
    run(&mut player, &device);
    assert!(device.played() == decoded(FIRST));
}

#[test]
fn a_missing_file_is_reported_and_passed_over() {
    let (mut player, device) = player();
    play(&mut player, &["no-such.flac", FIRST]);
    let events = run(&mut player, &device);
    assert!(matches!(events[0], Event::Failed(1, _)), "{events:?}");
    assert!(device.played() == decoded(FIRST));
}

#[test]
fn nothing_playable_ends_instead_of_looping() {
    let (mut player, device) = player();
    player.handle(Command::SetRepeat(rove_audio::Repeat::All));
    play(&mut player, &["no-such.flac", "nor-this.flac"]);
    let events = run(&mut player, &device);
    assert_eq!(events.len(), 3, "{events:?}");
}

#[test]
fn a_lost_device_pauses_and_resume_goes_on() {
    let (mut player, device) = player();
    play(&mut player, &[WHOLE]);
    player.tick();
    for _ in 0..20 {
        device.pull();
    }
    player.tick();
    let position = player.position_ms().unwrap();
    device.0.lock().unwrap().lost = true;
    player.tick();
    assert!(player.take_events().contains(&Event::DeviceLost));
    let before = device.played().len();
    player.handle(Command::Resume);
    run(&mut player, &device);
    let frame = (position * 44_100 / 1000) as usize;
    assert!(device.played()[before..] == decoded(WHOLE)[frame * 2..]);
}
