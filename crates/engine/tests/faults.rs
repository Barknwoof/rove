//! Files and devices at fault, against the virtual device.

#![allow(clippy::unwrap_used)]

mod common;

use std::fs::File;
use std::io::Cursor;

use common::{Virtual, decoded, path};
use rove_audio::{DecodeError, MediaSource, OutputError, Repeat};
use rove_engine::{Command, Event, Player};

const FIRST: &str = "joined/first.flac";
const SECOND: &str = "joined/second.flac";
const WHOLE: &str = "flac-16-2-44100.flac";
const SURROUND: &str = "flac-16-6-48000.flac";
/// A file with no sound in it.
const EMPTY: &str = "empty";
/// A file that is cut off after its header.
const CUT: &str = "cut";

/// The header of a WAV file in CD quality that says it holds this many bytes of sound.
fn header(length: u32) -> Vec<u8> {
    let mut file = Vec::new();
    file.extend(b"RIFF");
    file.extend((36 + length).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    file.extend(44_100_u32.to_le_bytes());
    file.extend((44_100_u32 * 4).to_le_bytes());
    file.extend(b"\x04\0\x10\0data");
    file.extend(length.to_le_bytes());
    file
}

fn player() -> (Player<&'static str>, Virtual) {
    let device = Virtual::default();
    let opener = |name: &&'static str| -> std::io::Result<Box<dyn MediaSource>> {
        Ok(match *name {
            EMPTY => Box::new(Cursor::new(header(0))),
            CUT => Box::new(Cursor::new(header(40_000))),
            name => Box::new(File::open(path(name))?),
        })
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
        if device.0.lock().unwrap().render.is_some() {
            device.pull();
        }
        events.extend(player.take_events());
        if events.contains(&Event::Ended) {
            return events;
        }
    }
    panic!("the queue did not end: {events:?}");
}

#[test]
fn a_whole_library_that_is_away_is_passed_over() {
    let (mut player, device) = player();
    play(&mut player, &["no-such.flac"; 5000]);
    let events = run(&mut player, &device);
    assert_eq!(events.len(), 5001);
    assert!(
        events[..5000]
            .iter()
            .all(|event| matches!(event, Event::Failed(..)))
    );
}

#[test]
fn a_device_that_fails_to_open_keeps_the_place() {
    let (mut player, device) = player();
    play(&mut player, &[SECOND, WHOLE]);
    player.handle(Command::Next);
    player.tick();
    for _ in 0..20 {
        device.pull();
    }
    player.tick();
    let position = player.position_ms().unwrap();
    assert!(position > 0);
    device.0.lock().unwrap().lost = true;
    player.tick();
    device.0.lock().unwrap().fault = Some(OutputError::NoDevice);
    player.take_events();
    for _ in 0..2 {
        player.handle(Command::Resume);
        let events = player.take_events();
        assert!(events.contains(&Event::OutputFailed(OutputError::NoDevice)));
        // Each try rounds to a frame and back.
        assert!(player.position_ms().unwrap().abs_diff(position) <= 2);
    }
    let position = player.position_ms().unwrap();
    device.0.lock().unwrap().fault = None;
    let before = device.played().len();
    player.handle(Command::Resume);
    run(&mut player, &device);
    let frame = (position * 44_100 / 1000) as usize;
    assert!(device.played()[before..] == decoded(WHOLE)[frame * 2..]);
}

#[test]
fn a_first_track_waits_for_a_device() {
    let (mut player, device) = player();
    device.0.lock().unwrap().fault = Some(OutputError::Failed);
    play(&mut player, &[WHOLE]);
    let failed = Event::OutputFailed(OutputError::Failed);
    assert_eq!(player.take_events(), [Event::Loaded(1), failed]);
    device.0.lock().unwrap().fault = None;
    player.handle(Command::Resume);
    run(&mut player, &device);
    assert!(device.played() == decoded(WHOLE));
}

#[test]
fn a_track_the_device_cannot_play_is_passed_over() {
    for items in [[FIRST, SURROUND, SECOND], [SURROUND, FIRST, SECOND]] {
        let (mut player, device) = player();
        device.0.lock().unwrap().only_channels = Some(2);
        play(&mut player, &items);
        let events = run(&mut player, &device);
        assert!(device.played() == decoded(WHOLE), "{events:?}");
        let failed: Vec<_> = events
            .iter()
            .filter(|event| matches!(event, Event::Failed(_, DecodeError::Unsupported)))
            .collect();
        assert_eq!(failed.len(), 1, "{events:?}");
    }
}

#[test]
fn a_track_without_sound_does_not_end_the_queue() {
    let (mut player, device) = player();
    play(&mut player, &[FIRST, EMPTY, SECOND]);
    let events = run(&mut player, &device);
    assert!(device.played() == decoded(WHOLE));
    assert_eq!(events, [Event::Started(1), Event::Started(3), Event::Ended]);
}

#[test]
fn a_queue_without_any_sound_ends_also_when_it_repeats() {
    for repeat in [Repeat::All, Repeat::One] {
        let (mut player, device) = player();
        player.handle(Command::SetRepeat(repeat));
        play(&mut player, &[EMPTY, EMPTY]);
        run(&mut player, &device);
    }
}

#[test]
fn a_track_that_breaks_at_its_start_is_the_one_that_failed() {
    let (mut player, device) = player();
    play(&mut player, &[FIRST, CUT, SECOND]);
    let failed: Vec<Event> = run(&mut player, &device)
        .into_iter()
        .filter(|event| matches!(event, Event::Failed(..)))
        .collect();
    assert_eq!(failed, [Event::Failed(2, DecodeError::Truncated)]);
}
