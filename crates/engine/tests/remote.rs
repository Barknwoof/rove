//! Tracks from a server that does what the test says, against the virtual device.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::HashMap;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{Virtual, decoded, path};
use rove_audio::{Decoder, MediaSource};
use rove_engine::{Command, Event, Fetch, Open, Player, RemoteSource};
use rove_provider::{ByteStream, ErrorKind, Fut, ProviderError, StreamInfo, StreamStart};
use tokio::runtime::Runtime;

const PATIENCE: Duration = Duration::from_secs(20);
const FIRST: &str = "joined/first.flac";
const SECOND: &str = "joined/second.flac";
const WHOLE: &str = "flac-16-2-44100.flac";
const MONO: &str = "flac-16-1-44100.flac";
const LONG: &str = "long.wav";

#[derive(Default)]
struct State {
    files: HashMap<&'static str, Arc<[u8]>>,
    /// What opening a file answers instead.
    faults: HashMap<&'static str, ErrorKind>,
    /// Every stream breaks at this byte, and none can be opened there.
    limit: Option<usize>,
    /// How long opening takes.
    delay: Duration,
    ignores_ranges: bool,
    opened: Vec<(&'static str, u64)>,
}

#[derive(Clone)]
struct Server(Arc<Mutex<State>>, Arc<Runtime>);

struct Track(Server, &'static str);

struct Body {
    server: Server,
    file: Arc<[u8]>,
    at: usize,
    info: StreamInfo,
}

impl Fetch for Track {
    fn open(&self, start: u64) -> Fut<'_, Box<dyn ByteStream>> {
        Box::pin(async move {
            let delay = self.0.0.lock().unwrap().delay;
            tokio::time::sleep(delay).await;
            let mut state = self.0.0.lock().unwrap();
            state.opened.push((self.1, start));
            if let Some(kind) = state.faults.get(self.1) {
                return Err(ProviderError::from(*kind));
            }
            if state.limit.is_some_and(|limit| start as usize >= limit) {
                return Err(ErrorKind::Offline.into());
            }
            let file = Arc::clone(&state.files[self.1]);
            let start = if state.ignores_ranges { 0 } else { start };
            Ok(Box::new(Body {
                server: self.0.clone(),
                at: start as usize,
                info: StreamInfo {
                    mime: None,
                    total_bytes: Some(file.len() as u64),
                    start: StreamStart::Byte(start),
                    ranged: !state.ignores_ranges,
                    transcoded: false,
                },
                file,
            }) as Box<dyn ByteStream>)
        })
    }
}

impl ByteStream for Body {
    fn info(&self) -> &StreamInfo {
        &self.info
    }

    fn read<'a>(&'a mut self, buf: &'a mut [u8]) -> Fut<'a, usize> {
        Box::pin(async move {
            let limit = self.server.0.lock().unwrap().limit;
            let end = limit.unwrap_or(usize::MAX).min(self.file.len());
            if self.at >= end && end < self.file.len() {
                return Err(ErrorKind::Offline.into());
            }
            let count = buf.len().min(end - self.at);
            buf[..count].copy_from_slice(&self.file[self.at..self.at + count]);
            self.at += count;
            Ok(count)
        })
    }
}

impl Open<&'static str> for Server {
    fn open(&mut self, _: &&'static str) -> std::io::Result<Box<dyn MediaSource>> {
        panic!("everything is on the server")
    }

    fn remote(&mut self, name: &&'static str) -> Option<RemoteSource> {
        let track = Track(self.clone(), name);
        Some(RemoteSource::start(Arc::new(track), self.1.handle()))
    }
}

/// Fifty seconds of stereo in which every sample differs from its neighbours.
fn long() -> Vec<u8> {
    let frames = 44_100_u32 * 50;
    let mut file = Vec::new();
    file.extend(b"RIFF");
    file.extend((36 + frames * 4).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    for field in [1_u16, 2] {
        file.extend(field.to_le_bytes());
    }
    file.extend(44_100_u32.to_le_bytes());
    file.extend((44_100_u32 * 4).to_le_bytes());
    for field in [4_u16, 16] {
        file.extend(field.to_le_bytes());
    }
    file.extend(b"data");
    file.extend((frames * 4).to_le_bytes());
    for frame in 0..frames {
        file.extend((frame as u16).to_le_bytes());
        file.extend(((frame >> 8) as u16).to_le_bytes());
    }
    file
}

fn samples(file: Vec<u8>) -> Vec<i32> {
    let mut decoder = Decoder::open(Box::new(Cursor::new(file))).unwrap();
    let (mut all, mut block) = (Vec::new(), Vec::new());
    while decoder.next_block(&mut block).unwrap() {
        all.extend_from_slice(&block);
    }
    all
}

struct Bench {
    server: Server,
    player: Player<&'static str>,
    device: Virtual,
    events: Vec<Event>,
}

impl Bench {
    fn new() -> Self {
        let mut files = HashMap::from([(LONG, Arc::from(long()))]);
        for name in [FIRST, SECOND, WHOLE, MONO] {
            files.insert(name, Arc::from(std::fs::read(path(name)).unwrap()));
        }
        let state = State {
            files,
            ..State::default()
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build();
        let server = Server(Arc::new(Mutex::new(state)), Arc::new(runtime.unwrap()));
        let device = Virtual::default();
        Self {
            player: Player::new(Box::new(device.clone()), Box::new(server.clone())),
            server,
            device,
            events: Vec::new(),
        }
    }

    fn set(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.server.0.lock().unwrap());
    }

    fn opened(&self) -> Vec<(&'static str, u64)> {
        self.server.0.lock().unwrap().opened.clone()
    }

    fn play(&mut self, items: &[&'static str]) {
        self.player.handle(Command::Play {
            items: items.to_vec(),
            start: 0,
        });
    }

    fn step(&mut self) {
        let before = self.device.0.lock().unwrap().played.len();
        self.player.tick();
        for _ in 0..50 {
            if self.device.0.lock().unwrap().render.is_some() {
                self.device.pull();
            }
        }
        self.events.extend(self.player.take_events());
        if self.device.0.lock().unwrap().played.len() == before {
            sleep(Duration::from_millis(1));
        }
    }

    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < PATIENCE, "{what}: {:?}", self.events);
            self.step();
        }
    }

    fn until_event(&mut self, event: Event) {
        self.until(&format!("{event:?}"), |bench| bench.events.contains(&event));
    }
}

#[test]
fn tracks_join_without_a_gap() {
    let mut bench = Bench::new();
    bench.play(&[FIRST, SECOND]);
    bench.until_event(Event::Ended);
    assert!(bench.device.played() == decoded(WHOLE));
    assert_eq!(bench.device.0.lock().unwrap().opened.len(), 1);
    let expected = [
        Event::Loading(1),
        Event::Started(1),
        Event::Started(2),
        Event::Ended,
    ];
    assert_eq!(bench.events, expected);
    assert_eq!(bench.opened(), [(FIRST, 0), (SECOND, 0)]);
}

#[test]
fn a_next_track_that_comes_late_is_waited_for() {
    for (next, sound) in [(SECOND, decoded(SECOND)), (MONO, decoded(MONO))] {
        let mut bench = Bench::new();
        bench.play(&[FIRST, next]);
        bench.until_event(Event::Started(1));
        // The first is a quarter of a second long, and the test does not even wait for that.
        bench.player.handle(Command::Stop);
        bench.device.0.lock().unwrap().played.clear();
        bench.events.clear();
        bench.set(|state| state.delay = Duration::from_millis(200));
        bench.play(&[FIRST, next]);
        bench.until("the wait", |bench| {
            bench.events.iter().any(|e| matches!(e, Event::Started(_))) && bench.player.waiting()
        });
        bench.until_event(Event::Ended);
        let mut expected = decoded(FIRST);
        expected.extend(sound);
        assert!(bench.device.played() == expected);
    }
}

#[test]
fn an_outage_holds_the_place_and_nothing_is_lost() {
    let mut bench = Bench::new();
    bench.set(|state| state.limit = Some(4_000_000));
    bench.play(&[LONG]);
    bench.until("running out", |bench| {
        !bench.device.played().is_empty() && bench.player.waiting()
    });
    for _ in 0..50 {
        bench.step();
    }
    let position = bench.player.position_ms().unwrap();
    for _ in 0..50 {
        bench.step();
    }
    assert_eq!(bench.player.position_ms(), Some(position));
    assert!(position > 15_000, "{position}");
    bench.set(|state| state.limit = None);
    bench.until_event(Event::Ended);
    assert!(bench.device.played() == samples(long()));
    assert_eq!(bench.events[1..], [Event::Started(1), Event::Ended]);
    // Nothing that had arrived was fetched again.
    assert!(
        bench.opened()[1..]
            .iter()
            .all(|open| *open == (LONG, 4_000_000))
    );
}

#[test]
fn a_server_that_is_away_pauses_instead_of_skipping_everything() {
    for kind in [ErrorKind::Offline, ErrorKind::AuthRejected] {
        let mut bench = Bench::new();
        bench.set(|state| {
            state.faults.insert(WHOLE, kind);
        });
        bench.play(&[WHOLE, FIRST]);
        let lost = |bench: &Bench| {
            let mut events = bench.events.iter();
            events.any(|event| matches!(event, Event::SourceLost(1, _)))
        };
        bench.until("the fault", lost);
        assert!(!bench.events.iter().any(|e| matches!(e, Event::Failed(..))));
        assert_eq!(bench.opened().len(), 1);
        bench.set(|state| state.faults.clear());
        bench.player.handle(Command::Resume);
        bench.until_event(Event::Ended);
        let mut expected = decoded(WHOLE);
        expected.extend(decoded(FIRST));
        assert!(bench.device.played() == expected);
    }
}

#[test]
fn a_track_that_is_gone_is_passed_over() {
    let mut bench = Bench::new();
    bench.set(|state| {
        state.faults.insert(MONO, ErrorKind::NotFound);
    });
    bench.play(&[MONO, FIRST, MONO, SECOND]);
    bench.until_event(Event::Ended);
    assert!(bench.device.played() == decoded(WHOLE));
    let failed = bench
        .events
        .iter()
        .filter(|e| matches!(e, Event::Failed(..)));
    assert_eq!(failed.count(), 2);
}

#[test]
fn a_seek_fetches_only_what_is_missing() {
    for ignores_ranges in [false, true] {
        let mut bench = Bench::new();
        // So little arrives that the end is far outside the window.
        bench.set(|state| {
            state.limit = Some(1_000_000);
            state.ignores_ranges = ignores_ranges;
        });
        bench.play(&[LONG]);
        bench.until_event(Event::Started(1));
        bench.set(|state| state.limit = None);
        bench.player.handle(Command::SeekMs(40_000));
        bench.device.0.lock().unwrap().played.clear();
        bench.events.clear();
        bench.until_event(Event::Started(1));
        let opened = bench.opened();
        assert!(opened.last().unwrap().1 > 6_000_000, "{opened:?}");

        // A second later is here already.
        bench.player.handle(Command::SeekMs(41_000));
        bench.device.0.lock().unwrap().played.clear();
        bench.until_event(Event::Ended);
        assert_eq!(bench.opened(), opened);
        let whole = samples(long());
        assert!(bench.device.played() == whole[41 * 44_100 * 2..]);
    }
}

#[test]
fn pausing_while_a_track_is_fetched_keeps_it_silent() {
    let mut bench = Bench::new();
    bench.set(|state| state.delay = Duration::from_millis(50));
    bench.play(&[WHOLE]);
    bench.player.handle(Command::Pause);
    bench.until_event(Event::Loaded(1));
    for _ in 0..20 {
        bench.step();
    }
    assert!(bench.device.played().is_empty());
    bench.player.handle(Command::Resume);
    bench.until_event(Event::Ended);
    assert!(bench.device.played() == decoded(WHOLE));
}

/// Some formats read while they look for a place, so an old fault must not meet them there.
#[test]
fn a_seek_after_a_short_outage_asks_the_server_again() {
    let bench = Bench::new();
    bench.set(|state| state.limit = Some(1_000_000));
    let track = Track(bench.server.clone(), LONG);
    let mut source = RemoteSource::start(Arc::new(track), bench.server.1.handle());
    assert!(source.read_to_end(&mut Vec::new()).is_err());
    bench.set(|state| {
        state.limit = None;
        state.delay = Duration::from_millis(50);
    });
    source.seek(SeekFrom::Start(6_000_000)).unwrap();
    let mut read = [0; 1000];
    source.read_exact(&mut read).unwrap();
    assert!(read == long()[6_000_000..6_001_000]);
}
