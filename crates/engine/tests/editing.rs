//! Changing the queue while it plays.

#![allow(clippy::unwrap_used)]

mod common;

use std::fs::File;

use common::{Virtual, decoded, path};
use rove_audio::MediaSource;
use rove_engine::{Command, Event, Player};

const FIRST: &str = "joined/first.flac";
const SECOND: &str = "joined/second.flac";
const WHOLE: &str = "flac-16-2-44100.flac";

fn playing(items: &[&'static str]) -> (Player<&'static str>, Virtual) {
    let device = Virtual::default();
    let opener = |name: &&'static str| -> std::io::Result<Box<dyn MediaSource>> {
        Ok(Box::new(File::open(path(name))?))
    };
    let mut player = Player::new(Box::new(device.clone()), Box::new(opener));
    player.handle(Command::Play {
        items: items.to_vec(),
        start: 0,
    });
    // The short files are decoded to the end of the queue at once, far ahead of what is heard.
    player.tick();
    device.pull();
    player.tick();
    (player, device)
}

fn run(player: &mut Player<&'static str>, device: &Virtual) -> Vec<Event> {
    let mut events = Vec::new();
    for _ in 0..10_000 {
        player.tick();
        device.pull();
        events.extend(player.take_events());
        if events
            .iter()
            .any(|event| matches!(event, Event::Ended | Event::Stopped))
        {
            return events;
        }
    }
    panic!("the queue did not end: {events:?}");
}

fn joined(names: &[&str]) -> Vec<i32> {
    names.iter().flat_map(|name| decoded(name)).collect()
}

#[test]
fn what_is_taken_out_is_not_heard_even_if_it_was_decoded() {
    for command in [Command::Remove(2), Command::ClearUpcoming] {
        let (mut player, device) = playing(&[FIRST, SECOND]);
        player.handle(command);
        let events = run(&mut player, &device);
        assert_eq!(events.last(), Some(&Event::Ended));
        assert!(!events.contains(&Event::Started(2)), "{events:?}");
        // The current track goes on where it was, to the nearest millisecond.
        let (heard, whole) = (device.played().len(), decoded(FIRST).len());
        assert!(heard.abs_diff(whole) < 100 * 2, "{heard} of {whole}");
    }
}

#[test]
fn a_moved_entry_plays_at_its_new_place() {
    let (mut player, device) = playing(&[FIRST, WHOLE, SECOND]);
    player.handle(Command::Move { entry: 3, to: 1 });
    let events = run(&mut player, &device);
    let started: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Started(entry) => Some(*entry),
            _ => None,
        })
        .collect();
    assert!(started.ends_with(&[3, 2]), "{events:?}");
    let played = device.played();
    assert!(played.ends_with(&joined(&[SECOND, WHOLE])));
}

#[test]
fn taking_out_the_current_entry_goes_on_or_stops() {
    let (mut player, device) = playing(&[FIRST, SECOND]);
    player.handle(Command::Remove(1));
    run(&mut player, &device);
    assert!(device.played().ends_with(&decoded(SECOND)));

    let (mut player, _) = playing(&[FIRST]);
    player.handle(Command::Remove(1));
    assert_eq!(player.take_events().last(), Some(&Event::Stopped));
    assert!(player.queue().is_empty());
}

#[test]
fn a_jump_plays_also_when_paused_or_at_the_end() {
    let (mut player, device) = playing(&[FIRST, SECOND]);
    player.handle(Command::Pause);
    player.handle(Command::Jump(2));
    run(&mut player, &device);
    assert!(device.played().ends_with(&decoded(SECOND)));

    // At the end, taking out an entry starts nothing, and a jump does.
    player.handle(Command::Remove(2));
    player.tick();
    assert_eq!(player.take_events(), []);
    player.handle(Command::Jump(1));
    let events = run(&mut player, &device);
    assert_eq!(events, [Event::Started(1), Event::Ended]);
}
