//! How long the core takes with a large library: reading it from a server, opening, lists and search.
//!
//! ```text
//! cargo run --release -p rove-app --example library_bench -- [tracks] [plays] [directory]
//! ```
//! The library is made up, and the same in every run. With a directory the data stays there, so that the desktop app
//! can open it with `ROVE_DATA_DIR`. The directory must not hold a library yet. Results: docs/PERFORMANCE.md.
#![allow(clippy::print_stdout)]

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rove_app::{
    AlbumOrder, NewSource, PageAnswer, Platform, Rove, SearchLimits, SystemClock, TrackOrder,
    ViewKind, Wanted,
};
use rove_db::Database;
use rove_db::repo::plays::{self, NewPlay, Outcome};
use rove_platform::{Paths, SessionOnlySecrets};
use rove_testkit::{FakeLibrary, FakeProvider, FeatureSet};
use rove_types::{
    Album, AlbumRef, Artist, ArtistCredit, ArtworkRef, AudioFormat, CreditRole, Item, ItemKind,
    Track,
};

const PAGE: u32 = 200;
const TRACKS_PER_ALBUM: u32 = 12;
const ALBUMS_PER_ARTIST: u32 = 5;
const SAMPLES: u32 = 300;
/// What the desktop app asks for.
const LIMITS: SearchLimits = SearchLimits {
    tracks: 200,
    albums: 8,
    artists: 5,
};

struct Folder(PathBuf);

impl Paths for Folder {
    fn data(&self) -> &Path {
        &self.0
    }
    fn cache(&self) -> &Path {
        &self.0
    }
    fn downloads(&self) -> &Path {
        &self.0
    }
    fn logs(&self) -> &Path {
        &self.0
    }
}

fn open(folder: &Path) -> Result<Arc<Rove>, Box<dyn Error>> {
    Ok(Rove::open(Platform {
        paths: Arc::new(Folder(folder.to_owned())),
        secrets: Arc::new(SessionOnlySecrets::new()),
        secret_fallback: None,
        clock: Arc::new(SystemClock::default()),
    })?)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let mut number = |default: u32| match arguments.next() {
        Some(text) => text.parse(),
        None => Ok(default),
    };
    let (tracks, plays) = (number(20_000)?, number(0)?);
    let temporary = tempfile::tempdir()?;
    let folder = match arguments.next() {
        Some(path) => std::path::absolute(path)?,
        None => temporary.path().to_owned(),
    };
    if folder.join("rove.db").exists() {
        return Err("the directory already holds a library".into());
    }
    std::fs::create_dir_all(&folder)?;
    println!("{tracks} tracks, {plays} plays");

    sync(&folder, tracks, plays)?;
    let size = std::fs::metadata(folder.join("rove.db"))?.len();
    println!("database: {} MB", size / 1_000_000);

    let opened: Vec<Duration> = (0..10)
        .map(|_| {
            let started = Instant::now();
            let rove = open(&folder)?;
            let taken = started.elapsed();
            rove.close()?;
            Ok::<_, Box<dyn Error>>(taken)
        })
        .collect::<Result<_, _>>()?;
    println!("open: {}", summary(opened));

    let rove = open(&folder)?;
    lists(&rove)?;
    search(&rove, tracks)?;
    rove.close()?;
    println!("{}", memory());
    Ok(())
}

/// Reads the library twice, the second time with nothing changed, and adds the plays in between.
fn sync(folder: &Path, tracks: u32, count: u32) -> Result<(), Box<dyn Error>> {
    let rove = open(folder)?;
    let source = rove.add_source(NewSource {
        kind: "benchmark".to_owned(),
        name: "Benchmark".to_owned(),
        config_json: "{}".to_owned(),
        credential: None,
    })?;
    let mut library = FakeLibrary::empty(source.clone());
    for number in 0..tracks {
        add_items(&mut library, number);
    }
    let provider = FakeProvider::new(library).with_features(FeatureSet::NONE);
    rove.providers().add(Arc::new(provider))?;
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    let read = |name: &str| {
        let started = Instant::now();
        let synced = rove.sync_source(rove.new_operation(), source.clone(), Wanted::Everything);
        let synced = runtime.block_on(synced)?;
        println!(
            "{name}: {} tracks in {:.2?}",
            synced.tracks,
            started.elapsed()
        );
        Ok::<_, Box<dyn Error>>(())
    };
    read("first sync")?;
    read("sync again, nothing changed")?;
    if count > 0 {
        let db = Database::open(&folder.join("rove.db"))?;
        let started = Instant::now();
        for first in (0..count).step_by(5_000) {
            db.write(move |tx| {
                for number in first..count.min(first + 5_000) {
                    plays::record(tx, &play(number, tracks))?;
                }
                Ok(())
            })?;
        }
        db.close()?;
        println!("{count} plays stored in {:.2?}", started.elapsed());
        read("sync again, with the plays")?;
    }
    rove.close()?;
    Ok(())
}

fn lists(rove: &Arc<Rove>) -> Result<(), Box<dyn Error>> {
    for (name, kind) in [
        ("songs by title", ViewKind::Tracks(TrackOrder::Title)),
        ("songs by date", ViewKind::Tracks(TrackOrder::RecentlyAdded)),
        ("favourites", ViewKind::Tracks(TrackOrder::Favourites)),
        ("albums by title", ViewKind::Albums(AlbumOrder::Title)),
        ("albums by artist", ViewKind::Albums(AlbumOrder::Artist)),
        (
            "albums by date",
            ViewKind::Albums(AlbumOrder::RecentlyAdded),
        ),
        ("artists", ViewKind::Artists),
    ] {
        let started = Instant::now();
        let view = rove.open_view(kind)?;
        let opened = started.elapsed();
        let last = view.total.saturating_sub(PAGE);
        let mut times = Vec::new();
        for sample in 0..SAMPLES {
            // From the first page to the last in even steps.
            let offset = u64::from(last) * u64::from(sample) / u64::from(SAMPLES - 1);
            let offset = u32::try_from(offset)?;
            let started = Instant::now();
            let answer = rove.page(view.id, view.version, offset, PAGE)?;
            times.push(started.elapsed());
            if !matches!(answer, PageAnswer::Page(_)) {
                return Err("the list moved".into());
            }
        }
        rove.close_view(view.id);
        println!(
            "{name}: {} rows, opened in {opened:.2?}, page {}",
            view.total,
            summary(times)
        );
    }
    Ok(())
}

/// Types some searches letter by letter, as the desktop app asks for them.
fn search(rove: &Rove, tracks: u32) -> Result<(), Box<dyn Error>> {
    let mut times = Vec::new();
    let mut by_length: Vec<(usize, Duration, String)> = Vec::new();
    for number in (0..tracks).step_by((tracks as usize / 40).max(1)) {
        let text = match number % 3 {
            0 => title(number),
            1 => artist_name(number / TRACKS_PER_ALBUM / ALBUMS_PER_ARTIST),
            _ => album_title(number / TRACKS_PER_ALBUM),
        };
        for (end, letter) in text.char_indices() {
            let typed = &text[..end + letter.len_utf8()];
            let started = Instant::now();
            rove.search(typed, LIMITS)?;
            times.push(started.elapsed());
            by_length.push((typed.len(), started.elapsed(), typed.to_owned()));
        }
    }
    println!("search, {} times: {}", times.len(), summary(times));
    for length in 1..=3 {
        let of_length = by_length.iter().filter(|(other, ..)| *other == length);
        let times = of_length.map(|(_, time, _)| *time).collect();
        println!("  {length} letters: {}", summary(times));
    }
    by_length.sort_by_key(|(_, time, _)| std::cmp::Reverse(*time));
    for (_, time, text) in by_length.iter().take(3) {
        println!("  slow: {time:.2?} for {text:?}");
    }
    Ok(())
}

/// Always the same mix of numbers for the same seed.
fn scatter(seed: u32) -> u32 {
    let mut value = seed.wrapping_add(0x9e37_79b9);
    value = (value ^ (value >> 16)).wrapping_mul(0x85eb_ca6b);
    value = (value ^ (value >> 13)).wrapping_mul(0xc2b2_ae35);
    value ^ (value >> 16)
}

/// A word of a made-up language of 4,000 words. Small numbers are frequent, as in a real one.
fn word(seed: u32) -> String {
    const START: [&str; 20] = [
        "b", "br", "c", "ch", "d", "f", "g", "h", "k", "l", "m", "n", "p", "r", "s", "st", "t",
        "th", "v", "w",
    ];
    const VOWEL: [&str; 10] = ["a", "e", "i", "o", "u", "ea", "ou", "ai", "oo", "é"];
    const END: [&str; 10] = ["", "n", "r", "s", "t", "ng", "ll", "ve", "nd", "m"];
    let share = f64::from(scatter(seed) % 1_000_000) / 1_000_000.0;
    let rank = (4_000_f64.powf(share) - 1.0) as u32;
    let mut mix = scatter(rank ^ 0x5bd1_e995);
    let mut text = String::new();
    for _ in 0..1 + rank.min(100) / 40 {
        text += START[mix as usize % 20];
        text += VOWEL[(mix >> 8) as usize % 10];
        text += END[(mix >> 16) as usize % 10];
        mix = scatter(mix);
    }
    text
}

fn words(seed: u32, count: u32) -> String {
    let words: Vec<String> = (0..count)
        .map(|at| {
            let word = word(seed.wrapping_mul(8).wrapping_add(at));
            let mut letters = word.chars();
            let first = letters.next().map(|first| first.to_uppercase().to_string());
            first.unwrap_or_default() + letters.as_str()
        })
        .collect();
    words.join(" ")
}

fn title(track: u32) -> String {
    words(track, 1 + scatter(track) % 5)
}

fn album_title(album: u32) -> String {
    words(album.wrapping_add(1 << 27), 1 + scatter(album) % 4)
}

fn artist_name(artist: u32) -> String {
    words(artist.wrapping_add(1 << 28), 2)
}

/// Adds a track, and before it the album and artist that start with it.
fn add_items(library: &mut FakeLibrary, number: u32) {
    let album = number / TRACKS_PER_ALBUM;
    let artist = album / ALBUMS_PER_ARTIST;
    // As long as the ids of a real server.
    let id = |kind, id: u32| library.key(kind, &format!("{:08x}{id:014x}", scatter(id)));
    let (artist_key, album_key) = (id(ItemKind::Artist, artist), id(ItemKind::Album, album));
    let key = id(ItemKind::Track, number);
    let (name, album_name) = (artist_name(artist), album_title(album));
    let added = 1_600_000_000_000 + i64::from(scatter(album) % 200_000) * 1_000_000;
    let credits = vec![ArtistCredit {
        key: Some(artist_key.clone()),
        name: name.clone(),
        role: CreditRole::Main,
    }];
    if number.is_multiple_of(TRACKS_PER_ALBUM) {
        if album.is_multiple_of(ALBUMS_PER_ARTIST) {
            let artist = Artist::new(artist_key, &name);
            library.items.push(Item::Artist(Box::new(artist)));
        }
        let new = Album::new(album_key.clone(), &album_name, &name);
        library.items.push(Item::Album(Box::new(Album {
            credits: credits.clone(),
            year: i32::try_from(1970 + album % 50).ok(),
            artwork: Some(ArtworkRef {
                source: library.source.clone(),
                remote_id: format!("al-{album}").into(),
            }),
            added_ms: Some(added),
            ..new
        })));
    }
    library.items.push(Item::Track(Box::new(Track {
        credits,
        album: Some(AlbumRef {
            key: album_key,
            title: album_name.clone(),
        }),
        number: Some(number % TRACKS_PER_ALBUM + 1),
        duration_ms: 180_000 + u64::from(number % 120) * 1000,
        year: i32::try_from(1970 + album % 50).ok(),
        genres: vec![words(scatter(artist) % 30 + (1 << 26), 1)],
        path: Some(format!("{name}/{album_name}/{number:05}.flac")),
        added_ms: Some(added),
        starred_ms: number.is_multiple_of(20).then_some(added),
        format: AudioFormat {
            codec: Some("flac".to_owned()),
            bitrate_kbps: Some(900),
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            size_bytes: Some(30_000_000),
        },
        ..Track::new(key, title(number), name)
    })));
}

/// Few tracks get most of the plays. Rows of a new library are numbered from 1, artists first, so a number below the
/// count of tracks is always an identity.
fn play(number: u32, tracks: u32) -> NewPlay {
    let share = f64::from(scatter(number) % 1_000_000) / 1_000_000.0;
    let track = (share * share * f64::from(tracks)) as i64 + 1;
    let started_ms = 1_500_000_000_000 + i64::from(number) * 300_000;
    NewPlay {
        uid: format!("{number}"),
        device_uid: "benchmark".to_owned(),
        track_identity: track,
        album_identity: None,
        artist_identity: None,
        title: "Title".to_owned(),
        artist: "Artist".to_owned(),
        album: None,
        recording_mbid: None,
        key: None,
        started_ms,
        tz_offset_min: 0,
        heard_ms: 180_000,
        duration_ms: 200_000,
        outcome: Outcome::Completed,
        session_id: i64::from(number / 20),
        context: None,
        origin: "benchmark".to_owned(),
    }
}

fn summary(mut times: Vec<Duration>) -> String {
    times.sort();
    let at = |percent: usize| times[(times.len() - 1) * percent / 100];
    format!(
        "median {:.2?}, 95% {:.2?}, worst {:.2?}",
        at(50),
        at(95),
        at(100)
    )
}

/// Linux only.
fn memory() -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let lines = status.lines().filter(|line| line.starts_with("VmHWM"));
    lines.collect()
}
