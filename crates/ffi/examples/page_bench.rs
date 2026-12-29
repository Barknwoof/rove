//! Spike S1, the Rust half: how long a page of 200 rows takes.
//!
//! ```text
//! cargo run --release -p rove-ffi --example page_bench -- [rows] [directory]
//! ```
//! With a directory, the data stays there, so that a phone app can open the same library as its
//! `paths.data`. The directory must not hold a library yet. The rows are made up for the measurement.
#![allow(clippy::print_stdout)]

use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rove_app::{NewSource, Platform, Rove, SystemClock};
use rove_ffi::{AlbumOrder, AppPaths, PageAnswer, RoveCore, TrackOrder, ViewKind};
use rove_platform::{Paths, SessionOnlySecrets};
use rove_types::{Album, AlbumRef, Artist, AudioFormat, Item, ItemKey, ItemKind, SourceId, Track};

const PAGE: u32 = 200;
const TRACKS_PER_ALBUM: u32 = 12;
const ALBUMS_PER_ARTIST: u32 = 5;
const SAMPLES: u32 = 300;

struct Folder(PathBuf);

impl Paths for Folder {
    fn data(&self) -> &std::path::Path {
        &self.0
    }
    fn cache(&self) -> &std::path::Path {
        &self.0
    }
    fn downloads(&self) -> &std::path::Path {
        &self.0
    }
    fn logs(&self) -> &std::path::Path {
        &self.0
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let rows: u32 = match arguments.next() {
        Some(text) => text.parse()?,
        None => 50_000,
    };
    let temporary = tempfile::tempdir()?;
    let folder = match arguments.next() {
        Some(path) => std::path::absolute(path)?,
        None => temporary.path().to_owned(),
    };
    if folder.join("rove.db").exists() {
        return Err("the directory already holds a library".into());
    }
    seed(&folder, rows)?;

    let path = folder.to_str().ok_or("the path is not UTF-8")?.to_owned();
    let paths = AppPaths {
        data: path.clone(),
        cache: path.clone(),
        downloads: path.clone(),
        logs: path,
    };
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        let core = RoveCore::open(paths, None, None).await?;
        let title = TrackOrder::Title;
        measure(&core, "tracks by title", ViewKind::Tracks { order: title }).await?;
        let added = TrackOrder::RecentlyAdded;
        measure(&core, "tracks by date", ViewKind::Tracks { order: added }).await?;
        let artist = AlbumOrder::Artist;
        measure(
            &core,
            "albums by artist",
            ViewKind::Albums { order: artist },
        )
        .await?;
        measure(&core, "artists", ViewKind::Artists).await?;
        core.shutdown().await?;
        Ok(())
    })
}

fn seed(folder: &std::path::Path, rows: u32) -> Result<(), Box<dyn Error>> {
    let started = Instant::now();
    let rove = Rove::open(Platform {
        paths: Arc::new(Folder(folder.to_owned())),
        secrets: Arc::new(SessionOnlySecrets::new()),
        secret_fallback: None,
        clock: Arc::new(SystemClock::default()),
    })?;
    let source = rove.add_source(NewSource {
        kind: "benchmark".to_owned(),
        name: "Benchmark".to_owned(),
        config_json: "{}".to_owned(),
        credential: None,
    })?;
    let mut items = Vec::new();
    for number in 0..rows {
        add_items(&mut items, &source, number);
        if items.len() >= 1000 {
            rove.store_items(&source, std::mem::take(&mut items))?;
        }
    }
    rove.store_items(&source, items)?;
    rove.close()?;
    println!("seeded {rows} tracks in {:.1?}", started.elapsed());
    Ok(())
}

/// Adds a track, and before it the album and artist that start with it.
fn add_items(items: &mut Vec<Item>, source: &SourceId, number: u32) {
    let key = |kind, id: u32| ItemKey::new(source.clone(), kind, format!("{id:08x}"));
    let album = number / TRACKS_PER_ALBUM;
    let artist = album / ALBUMS_PER_ARTIST;
    let artist_name = format!("The Example Artist {artist}");
    let album_key = key(ItemKind::Album, album);
    // Scattered, so that the order by title is not the order of insertion.
    let album_title = format!("{:03} Album {album}", album.wrapping_mul(7919) % 1000);
    if number.is_multiple_of(TRACKS_PER_ALBUM) {
        if album.is_multiple_of(ALBUMS_PER_ARTIST) {
            let artist = Artist::new(key(ItemKind::Artist, artist), &artist_name);
            items.push(Item::Artist(Box::new(artist)));
        }
        let mut new = Album::new(album_key.clone(), &album_title, &artist_name);
        new.year = Some(1970 + (album % 50) as i32);
        items.push(Item::Album(Box::new(new)));
    }
    let title = format!(
        "{:04} A song title of usual length {number}",
        number.wrapping_mul(7919) % 10_000
    );
    let track = Track::new(key(ItemKind::Track, number), title, artist_name);
    items.push(Item::Track(Box::new(Track {
        album: Some(AlbumRef {
            key: album_key,
            title: album_title,
        }),
        number: Some(number % TRACKS_PER_ALBUM + 1),
        duration_ms: 180_000 + u64::from(number % 120) * 1000,
        added_ms: Some(1_700_000_000_000 + i64::from(number)),
        format: AudioFormat {
            codec: Some("flac".to_owned()),
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            ..AudioFormat::default()
        },
        ..track
    })));
}

async fn measure(core: &RoveCore, name: &str, kind: ViewKind) -> Result<(), Box<dyn Error>> {
    let view = core.open_view(kind).await?;
    let last = view.total.saturating_sub(PAGE);
    let mut calls = Vec::new();
    let mut lowering = Vec::new();
    let mut bytes = 0;
    for sample in 0..SAMPLES {
        // From the first page to the last in even steps.
        let offset = (u64::from(last) * u64::from(sample) / u64::from(SAMPLES - 1)) as u32;
        let started = Instant::now();
        let answer = core.page(view.id, view.version, offset, PAGE).await?;
        calls.push(started.elapsed());
        // What UniFFI does next: write the answer into the buffer that the other language reads.
        let started = Instant::now();
        let buffer =
            <PageAnswer as uniffi::Lower<rove_ffi::UniFfiTag>>::lower_into_rust_buffer(answer);
        lowering.push(started.elapsed());
        bytes = buffer.len();
        buffer.destroy();
    }
    core.close_view(view.id);
    println!(
        "{name}: {} rows, {PAGE} per page, {bytes} bytes in the last page",
        view.total
    );
    println!("  call      {}", summary(calls));
    println!("  serialise {}", summary(lowering));
    Ok(())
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
