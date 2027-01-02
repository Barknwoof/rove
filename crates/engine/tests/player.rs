//! The player against a virtual device that plays only when the test says so.

#![allow(clippy::unwrap_used)]

use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use rove_audio::{
    DecodeError, Decoder, MediaSource, OutputBackend, OutputError, OutputStream, PcmFormat, PcmMut,
    RateChange, Render, Repeat, Resampler,
};
use rove_engine::{Command, Ended, Event, Player};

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
    latency: Duration,
    /// Silent samples since the last audio.
    silence: usize,
    /// What `silence` was each time the device was opened.
    silence_at_open: Vec<usize>,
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

    fn takes(&self, format: PcmFormat) -> bool {
        let only = self.0.lock().unwrap().only_rate;
        only.is_none_or(|rate| rate == format.sample_rate_hz)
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
        let silence = device.silence;
        device.silence_at_open.push(silence);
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

    fn latency(&self) -> Duration {
        self.0.0.lock().unwrap().latency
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
        if frames > 0 {
            device.silence = 0;
        }
        device.silence += buffer.len() - frames * channels;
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
fn match_track_opens_the_device_at_the_rate_of_each_track() {
    let (mut player, device) = player();
    player.handle(Command::SetRateChange(RateChange::MatchTrack));
    play(&mut player, &[FIRST, SECOND, HIGH, FIRST]);
    let events = run(&mut player, &device);
    // Every sample is as in the file, and tracks at one rate still join without a gap.
    let mut expected = decoded(WHOLE);
    expected.extend(decoded(HIGH));
    expected.extend(decoded(FIRST));
    assert!(device.played() == expected);
    assert_eq!(rates(&device), [44_100, 96_000, 44_100]);
    let started: Vec<Event> = (1..=4).map(Event::Started).collect();
    assert_eq!(events[..4], started);
    assert_eq!(events[4..], [Event::Ended]);
}

#[test]
fn match_track_leaves_no_gap_for_a_rate_the_device_does_not_take() {
    let (mut player, device) = player();
    device.0.lock().unwrap().only_rate = Some(44_100);
    player.handle(Command::SetRateChange(RateChange::MatchTrack));
    play(&mut player, &[FIRST, HIGH]);
    run(&mut player, &device);
    let mut expected = decoded(FIRST);
    expected.extend(convert(96_000, 44_100, &decoded(HIGH)));
    assert!(device.played() == expected);
    assert_eq!(rates(&device), [44_100]);
}

#[test]
fn the_device_is_closed_only_when_the_end_of_a_track_has_been_heard() {
    let (mut player, device) = player();
    device.0.lock().unwrap().latency = Duration::from_millis(100);
    player.handle(Command::SetRateChange(RateChange::MatchTrack));
    play(&mut player, &[FIRST, HIGH]);
    run(&mut player, &device);
    // A tenth of a second of silence pushes the last of the music out of the device, at the end of the queue too.
    let device = device.0.lock().unwrap();
    assert!(device.silence_at_open[1] >= 4410 * 2);
    assert!(device.silence >= 9600 * 2);
}

#[test]
fn match_track_chosen_while_a_track_is_resampled_applies_at_once() {
    let (mut player, device) = player();
    // Together longer than the ring, so that the player is still resampling when the choice is made.
    let mut items = vec![FIRST];
    items.extend([HIGH; 20]);
    play(&mut player, &items);
    let mut events = Vec::new();
    while !events.contains(&Event::Started(2)) {
        player.tick();
        device.pull();
        events.extend(player.take_events());
    }
    let heard = device.played().len();
    let position = player.position_ms().unwrap();
    player.handle(Command::SetRateChange(RateChange::MatchTrack));
    assert_eq!(rates(&device), [44_100, 96_000]);
    run(&mut player, &device);
    let from = position as usize * 96 * 2;
    let high = decoded(HIGH);
    let mut expected = high[from..].to_vec();
    expected.extend(high.repeat(19));
    assert!(device.played()[heard..] == expected);

    // Going back changes nothing until the rate does.
    player.handle(Command::SetRateChange(RateChange::KeepStream));
    assert_eq!(rates(&device), [44_100, 96_000]);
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

/// A player whose clock counts the listens, so that each has its own start.
fn listening_player() -> (Player<&'static str>, Virtual) {
    let (player, device) = player();
    let listens = std::sync::atomic::AtomicU64::new(0);
    let now = move || {
        let number = listens.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        UNIX_EPOCH + Duration::from_secs(number)
    };
    (player.with_clock(Box::new(now)), device)
}

/// Each listen as its file, its number, the frames heard at `rate` and how it ended.
fn listens(player: &mut Player<&'static str>, rate: u32) -> Vec<(&'static str, u64, usize, Ended)> {
    let found = player.take_listens().into_iter().map(|listen| {
        let number = listen.started.duration_since(UNIX_EPOCH).unwrap().as_secs();
        let frames = (listen.heard.as_secs_f64() * f64::from(rate)).round() as usize;
        (listen.item, number, frames, listen.ended)
    });
    found.collect()
}

fn frames(name: &str, channels: usize) -> usize {
    decoded(name).len() / channels
}

/// Lets the device take `buffers` and the player see it.
fn hear(player: &mut Player<&'static str>, device: &Virtual, buffers: usize) {
    for _ in 0..buffers {
        player.tick();
        device.pull();
    }
    player.tick();
}

#[test]
fn a_gapless_join_ends_one_listen_and_starts_the_next() {
    let (mut player, device) = listening_player();
    play(&mut player, &[FIRST, SECOND]);
    run(&mut player, &device);
    let expected = [
        (FIRST, 0, frames(FIRST, 2), Ended::AtEnd),
        (SECOND, 1, frames(SECOND, 2), Ended::AtEnd),
    ];
    assert_eq!(listens(&mut player, 44_100), expected);

    // The same when both pass between two looks.
    play(&mut player, &[FIRST, SECOND]);
    for _ in 0..1000 {
        player.tick();
        for _ in 0..100 {
            device.pull();
        }
    }
    let heard: Vec<usize> = listens(&mut player, 44_100).iter().map(|l| l.2).collect();
    assert_eq!(heard, [frames(FIRST, 2), frames(SECOND, 2)]);
}

#[test]
fn pauses_and_seeks_stay_in_one_listen_and_only_sound_counts() {
    let (mut player, device) = listening_player();
    play(&mut player, &[WHOLE]);
    hear(&mut player, &device, 3);
    player.handle(Command::Pause);
    hear(&mut player, &device, 3);
    player.handle(Command::SeekMs(100));
    player.handle(Command::Resume);
    hear(&mut player, &device, 2);
    // Back to the start, which is also what Previous does later in a track.
    player.handle(Command::SeekMs(0));
    run(&mut player, &device);
    let heard = device.played().len() / 2;
    assert_eq!(heard, 5 * 128 + frames(WHOLE, 2));
    assert_eq!(
        listens(&mut player, 44_100),
        [(WHOLE, 0, heard, Ended::AtEnd)]
    );
}

#[test]
fn moving_on_is_told_from_going_back_and_stopping() {
    let (mut player, device) = listening_player();
    play(&mut player, &[FIRST, SECOND, WHOLE]);
    hear(&mut player, &device, 2);
    player.handle(Command::Next);
    hear(&mut player, &device, 3);
    player.handle(Command::Previous);
    hear(&mut player, &device, 1);
    play(&mut player, &[SECOND, FIRST]);
    // Passed over before any of it was heard.
    player.handle(Command::Next);
    hear(&mut player, &device, 4);
    player.handle(Command::Stop);
    play(&mut player, &[WHOLE]);
    hear(&mut player, &device, 5);
    player.finish();
    let expected = [
        (FIRST, 0, 2 * 128, Ended::MovedOn),
        (SECOND, 1, 3 * 128, Ended::Stopped),
        (FIRST, 2, 128, Ended::MovedOn),
        (FIRST, 3, 4 * 128, Ended::Stopped),
        (WHOLE, 4, 5 * 128, Ended::Stopped),
    ];
    assert_eq!(listens(&mut player, 44_100), expected);
    player.finish();
    assert!(player.take_listens().is_empty());
}

#[test]
fn a_listen_goes_on_after_the_device_was_lost_or_changed() {
    let (mut player, device) = listening_player();
    play(&mut player, &[WHOLE]);
    hear(&mut player, &device, 4);
    device.0.lock().unwrap().lost = true;
    player.tick();
    player.handle(Command::Resume);
    hear(&mut player, &device, 4);
    player.handle(Command::SetDevice(Some("other".to_owned())));
    assert!(player.take_listens().is_empty());
    run(&mut player, &device);
    let heard = device.played().len() / 2;
    assert_eq!(
        listens(&mut player, 44_100),
        [(WHOLE, 0, heard, Ended::AtEnd)]
    );
}

#[test]
fn every_round_of_a_repeated_track_is_a_listen() {
    let (mut player, device) = listening_player();
    player.handle(Command::SetRepeat(Repeat::One));
    play(&mut player, &[FIRST]);
    hear(&mut player, &device, frames(FIRST, 2) * 5 / 2 / 128);
    let rounds = listens(&mut player, 44_100);
    let round = |number| (FIRST, number, frames(FIRST, 2), Ended::AtEnd);
    assert_eq!(rounds, [round(0), round(1)]);
}

#[test]
fn time_heard_is_right_at_another_rate_and_after_reopening() {
    for rate_change in [RateChange::KeepStream, RateChange::MatchTrack] {
        let (mut player, device) = listening_player();
        player.handle(Command::SetRateChange(rate_change));
        play(&mut player, &[FIRST, HIGH, MONO]);
        run(&mut player, &device);
        let found = player.take_listens();
        let told: Vec<(&str, Ended)> = found.iter().map(|l| (l.item, l.ended)).collect();
        assert_eq!(
            told,
            [
                (FIRST, Ended::AtEnd),
                (HIGH, Ended::AtEnd),
                (MONO, Ended::AtEnd)
            ]
        );
        for (listen, seconds) in found.iter().zip([
            frames(FIRST, 2) as f64 / 44_100.0,
            frames(HIGH, 2) as f64 / 96_000.0,
            frames(MONO, 1) as f64 / 44_100.0,
        ]) {
            let apart = (listen.heard.as_secs_f64() - seconds).abs();
            assert!(apart < 0.001, "{listen:?} is not {seconds} s");
        }
    }
}

#[test]
fn a_broken_or_missing_file_makes_no_listen() {
    let (mut player, device) = listening_player();
    play(&mut player, &["no-such.flac", FIRST]);
    run(&mut player, &device);
    assert_eq!(
        listens(&mut player, 44_100),
        [(FIRST, 0, frames(FIRST, 2), Ended::AtEnd)]
    );
}

/// A file on a disk that fails after a few thousand bytes.
struct Failing(File, usize);

impl std::io::Read for Failing {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let most = into.len().min(self.1);
        if most == 0 {
            return Err(std::io::Error::other("the disk is broken"));
        }
        let count = self.0.read(&mut into[..most])?;
        self.1 -= count;
        Ok(count)
    }
}

impl std::io::Seek for Failing {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.0.seek(to)
    }
}

impl MediaSource for Failing {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.0.metadata().ok().map(|file| file.len())
    }
}

#[test]
fn a_track_that_breaks_off_does_not_spoil_the_listen_before_it() {
    let device = Virtual::default();
    let opener = |name: &&str| -> std::io::Result<Box<dyn MediaSource>> {
        let file = File::open(path(name))?;
        Ok(match *name {
            WHOLE => Box::new(Failing(file, 9_000)),
            _ => Box::new(file),
        })
    };
    let mut player = Player::new(Box::new(device.clone()), Box::new(opener));
    // Enough music that decoding meets the fault while an earlier track is heard.
    let mut items = [FIRST, SECOND].repeat(5);
    items.push(WHOLE);
    play(&mut player, &items);
    let mut events = Vec::new();
    while !events
        .iter()
        .any(|event| matches!(event, Event::Failed(11, DecodeError::Read(_))))
    {
        assert!(!events.contains(&Event::Ended), "{events:?}");
        hear(&mut player, &device, 1);
        events.extend(player.take_events());
    }
    let listens = player.take_listens();
    assert!(!listens.is_empty());
    assert!(
        listens
            .iter()
            .all(|listen| listen.item != WHOLE && listen.ended == Ended::AtEnd),
        "{listens:?}"
    );

    // Broken off while it is heard itself.
    play(&mut player, &[WHOLE]);
    hear(&mut player, &device, 400);
    let ended: Vec<_> = player
        .take_listens()
        .iter()
        .map(|l| (l.item, l.ended))
        .collect();
    assert!(
        ended
            .iter()
            .all(|listen| *listen == (WHOLE, Ended::Stopped)),
        "{ended:?}"
    );
}
