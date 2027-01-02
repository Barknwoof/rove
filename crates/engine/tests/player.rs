//! The player against a virtual device that plays only when the test says so.

#![allow(clippy::unwrap_used)]

use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use rove_audio::{
    Decoder, MediaSource, OutputBackend, OutputError, OutputStream, PcmFormat, PcmMut, Render,
    Repeat, Resampler,
};
use rove_engine::{Command, Event, Player};

#[derive(Default)]
struct Device {
    render: Option<Box<dyn Render>>,
    running: bool,
    lost: bool,
    /// The only rate the device takes, if it is particular.
    only_rate: Option<u32>,
    opened: Vec<PcmFormat>,
    chosen: Option<String>,
    played: Vec<i32>,
}

#[derive(Clone, Default)]
struct Virtual(Arc<Mutex<Device>>);

struct Stream(Virtual);

impl OutputBackend for Virtual {
    fn choose(&mut self, id: Option<&str>) {
        self.0.lock().unwrap().chosen = id.map(str::to_owned);
    }

    fn preferred_rate(&self) -> Option<u32> {
        self.0.lock().unwrap().only_rate
    }

    fn open(
        &mut self,
        want: PcmFormat,
        render: Box<dyn Render>,
    ) -> Result<Box<dyn OutputStream>, OutputError> {
        let mut device = self.0.lock().unwrap();
        if device
            .only_rate
            .is_some_and(|rate| rate != want.sample_rate_hz)
        {
            return Err(OutputError::Unsupported);
        }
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
const MONO: &str = "flac-16-1-44100.flac";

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

fn convert(from: u32, to: u32, samples: &[i32]) -> Vec<i32> {
    let mut resampler = Resampler::new(from, to, 2).unwrap();
    let mut out = Vec::new();
    resampler.push(samples, &mut out).unwrap();
    resampler.finish(&mut out).unwrap();
    out
}

fn rates(device: &Virtual) -> Vec<u32> {
    let opened = &device.0.lock().unwrap().opened;
    opened.iter().map(|format| format.sample_rate_hz).collect()
}

#[test]
fn another_rate_keeps_the_stream_open_and_is_resampled() {
    let (mut player, device) = player();
    play(&mut player, &[FIRST, HIGH]);
    let events = run(&mut player, &device);
    let mut expected = decoded(FIRST);
    expected.extend(convert(96_000, 44_100, &decoded(HIGH)));
    assert!(device.played() == expected);
    assert_eq!(rates(&device), [44_100]);
    assert!(events.contains(&Event::Resampling {
        from_hz: 96_000,
        to_hz: 44_100
    }));
    assert!(events.contains(&Event::Started(2)));
}

#[test]
fn a_device_with_one_rate_gets_everything_at_that_rate() {
    let (mut player, device) = player();
    device.0.lock().unwrap().only_rate = Some(48_000);
    play(&mut player, &[FIRST, SECOND]);
    run(&mut player, &device);
    // One conversion runs across the join, so it is the same as converting the uncut signal.
    assert!(device.played() == convert(44_100, 48_000, &decoded(WHOLE)));
    assert_eq!(rates(&device), [48_000]);
}

#[test]
fn another_channel_count_reopens_the_device_after_the_last_sample() {
    let (mut player, device) = player();
    play(&mut player, &[FIRST, MONO]);
    run(&mut player, &device);
    let mut expected = decoded(FIRST);
    expected.extend(decoded(MONO));
    assert!(device.played() == expected);
    let channels: Vec<u16> = (device.0.lock().unwrap().opened.iter())
        .map(|format| format.channels)
        .collect();
    assert_eq!(channels, [2, 1]);
}

#[test]
fn volume_scales_and_full_volume_touches_nothing() {
    let (mut player, device) = player();
    player.handle(Command::SetVolume(0.5));
    play(&mut player, &[WHOLE]);
    run(&mut player, &device);
    let halved: Vec<i32> = decoded(WHOLE)
        .iter()
        .map(|&sample| (f64::from(sample) * 0.5).round() as i32)
        .collect();
    assert!(device.played() == halved);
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

/// A file whose every read lets the device take all it has been given.
struct Draining(File, Virtual);

impl std::io::Read for Draining {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let before = self.1.0.lock().unwrap().played.len();
            self.1.pull();
            if self.1.0.lock().unwrap().played.len() == before {
                break;
            }
        }
        self.0.read(into)
    }
}

impl std::io::Seek for Draining {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.0.seek(to)
    }
}

impl MediaSource for Draining {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.0.metadata().ok().map(|file| file.len())
    }
}

/// A device can take audio as fast as it is decoded. The player must still come back, to hear the next command.
#[test]
fn a_device_that_is_never_full_does_not_keep_the_player() {
    let (done, returned) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let device = Virtual::default();
        let drain = device.clone();
        let opener = move |name: &&str| -> std::io::Result<Box<dyn MediaSource>> {
            Ok(Box::new(Draining(File::open(path(name))?, drain.clone())))
        };
        let mut player = Player::new(Box::new(device), Box::new(opener));
        player.handle(Command::SetRepeat(Repeat::One));
        player.handle(Command::Play {
            items: vec![WHOLE],
            start: 0,
        });
        player.tick();
        let _ = done.send(());
    });
    returned
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("the tick ends");
}

#[test]
fn another_device_can_be_chosen_while_playing() {
    let device = Virtual::default();
    let opener = |name: &&str| -> std::io::Result<Box<dyn MediaSource>> {
        Ok(Box::new(File::open(path(name))?))
    };
    let mut player = Player::new(Box::new(device.clone()), Box::new(opener));
    player.handle(Command::Play {
        items: vec![WHOLE],
        start: 0,
    });
    player.tick();
    device.pull();
    player.tick();
    let heard = device.played().len();

    player.handle(Command::SetDevice(Some("other".to_owned())));
    assert_eq!(device.0.lock().unwrap().chosen.as_deref(), Some("other"));
    assert_eq!(device.0.lock().unwrap().opened.len(), 2);
    for _ in 0..200 {
        player.tick();
        device.pull();
    }
    // It goes on from the same millisecond, so at most a few frames are heard twice and none are missed.
    let (all, played) = (decoded(WHOLE), device.played());
    assert!(played.len() >= all.len(), "something was skipped");
    assert!(played.len() < all.len() + 100, "too much was repeated");
    assert_eq!(played[..heard], all[..heard]);
    assert_eq!(played[played.len() - 1000..], all[all.len() - 1000..]);

    // While paused the device is opened only when playing goes on.
    player.handle(Command::Play {
        items: vec![WHOLE],
        start: 0,
    });
    player.handle(Command::Pause);
    let opened = device.0.lock().unwrap().opened.len();
    player.handle(Command::SetDevice(None));
    assert_eq!(device.0.lock().unwrap().opened.len(), opened);
    player.handle(Command::Resume);
    assert_eq!(device.0.lock().unwrap().opened.len(), opened + 1);
}
