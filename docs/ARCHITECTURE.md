# Rove architecture

Status: **Accepted 2026-12-29**, changed only through a decision record. Choices and their alternatives are in TECHNICAL_DECISIONS.md (TD numbers below). Facts about Nori and Sonora come from REPOSITORY_COMPARISON.md unless a path is given. **[inferred]** marks a conclusion that was not tested. No code has been written or measured.

## 1. Goals and non-goals
**Goals, in the owner's order:** FLAC playback that is correct; Navidrome; OpenSubsonic in general; an original UI; smart playlists; history and scrobbling; performance; stable Android and desktop. One Rust core holds all music logic. Clients render, take input and integrate with the OS.

**What Rove should be better at** (Nori already evaluates smart playlists on the device, so that alone is not a differentiator):
1. Album-level listening intelligence: never-completed albums, album rules, time-window play counts, explained picks.
2. History that survives a server change, because plays keep their own identity.
3. Metadata enrichment with recorded provenance per field.
4. Secrets in the OS keystore on every platform.
5. OpenSubsonic negotiated by advertised extensions, never by server name or version.
6. Exclusive desktop output together with an OpenSubsonic library, and an honest signal-path report.

**Non-goals for v1:** streaming services, plugins, listening parties, DLNA or Chromecast, automatic beat-matched mixing, DSD, a web client, a Rove server, tag writing.

**Constraint:** every choice keeps an Apple App Store release possible: no copied or copyleft code, public APIs only (LICENSING.md).

## 2. Layers and the dependency rule
```mermaid
flowchart TD
  AND[apps/android: Compose] & IOS[apps/ios: SwiftUI] --> FFI[rove-ffi]
  FFI & DESK[apps/desktop: Slint] --> APP[rove-app]
  DESK --> OUT[rove-output]
  APP --> ENG[rove-engine] & LIB[rove-library] & INT[rove-intel] & META[rove-metadata] & SUB[rove-subsonic] & LOC[rove-local]
  ENG --> AUD[rove-audio] & PROV[rove-provider]
  OUT --> AUD
  LIB --> PROV & DB[rove-db] & PLAT[rove-platform]
  INT --> DB
  META --> DB & NET[rove-net]
  SUB --> PROV & NET
  LOC --> PROV
  AUD & PROV & DB & NET & PLAT --> T[rove-types]
```

The diagram shows the main edges. Section 3 is the full list.

**The rule:** a crate may depend only on the internal crates listed for it in section 3. The list also lives in `docs/architecture/deps.toml`. A test in `rove-testkit` compares it with `cargo metadata` and fails CI on any extra edge. This makes the owner's rules mechanical:

| Owner's rule | How the graph enforces it |
|---|---|
| Engine does not depend on UI | `rove-engine` sees only types, audio and the provider contract |
| Database does not depend on a provider | `rove-db` sees only types |
| Recommendations do not depend on Navidrome | `rove-intel` sees only types and the database |
| Providers are isolated | No provider crate may name another; only `rove-app` constructs them |
| Metadata is optional for playback | Neither `rove-engine` nor `rove-library` can see `rove-metadata` |

## 3. Crates
Sixteen, plus the desktop binary. A seventeenth, `rove-jellyfin`, arrives in Phase 6.

| Crate | Responsibility | Allowed internal dependencies | Owner |
|---|---|---|---|
| `rove-types` | Ids, `ItemKey`, domain records, `RoveError`, `Secret`, `Redacted`, config records | none | Agent 1 |
| `rove-platform` | Traits only: secret store, connectivity, power, media session, paths, clock | types | Agent 5 |
| `rove-provider` | Provider contract, feature traits, `ByteStream` | types | Agent 1 |
| `rove-db` | Migrations, writer thread, readers, repositories, FTS | types | Agent 1 |
| `rove-net` | HTTP client, TLS policy, retry, rate limits, redaction | types | Agent 4 |
| `rove-audio` | No I/O: decode, gapless joins, resampling, gain, EQ, queue order, signal path, output traits | types | Agent 2 |
| `rove-output` | Desktop backends: shared (cpal), WASAPI exclusive, CoreAudio hog, ALSA `hw` | types, audio | Agent 2 |
| `rove-engine` | Threads, demux, source loading, ring buffer, stream cache, device lifecycle | types, audio, provider | Agent 2 |
| `rove-subsonic` | OpenSubsonic and Navidrome | types, provider, net | Agent 4 |
| `rove-local` | Local files: scan, watch, tags | types, provider | Agent 4 |
| `rove-library` | Sync, identity matching, search, downloads, offline, pending writes | types, provider, db, platform | Agent 4 |
| `rove-intel` | Play facts, stats, rules, generators, similarity | types, db | Agent 4 |
| `rove-metadata` | MusicBrainz, Cover Art Archive, LRCLIB, scrobble delivery | types, db, net | Agent 4 |
| `rove-app` | Session, composition, commands, events, paged views, settings | all above except output | Agent 1 |
| `rove-ffi` | UniFFI surface and the C render function | types, platform, audio, app | Agent 1 |
| `rove-testkit` | Fixtures, fake provider, mock server, virtual clock and device; never shipped | types, platform, provider, audio, net | Agent 5 |

**Why sixteen and not Nori's 48.** Each boundary above is one that CI must police, or one that splits owners. Nori's extra crates mostly serve features Rove excludes (jams, sync, plugins, casting, web, beat models) or wrap one platform. Small files inside a crate give modularity without a manifest per idea. Limits proposed: 500 lines per file as a review prompt, 800 as a CI failure, with generated code exempt. A new crate needs a decision record.

## 4. Folder structure
```text
rove/
  Cargo.toml  Cargo.lock  rust-toolchain.toml  deny.toml  justfile
  README.md  AGENTS.md  SECURITY.md  NOTICE (generated)
  .github/workflows/            ci.yml android.yml ios.yml desktop.yml release.yml
  docs/
    the six Phase 0 documents and the three research files
    architecture/deps.toml      allowed crate edges, read by CI
    handoffs/                   agent handoff reports
  crates/
    types/src/        ids.rs records.rs error.rs secret.rs config.rs
    platform/src/     secrets.rs connectivity.rs power.rs media_session.rs paths.rs
    provider/src/     contract.rs catalogue.rs playback.rs features.rs error.rs
    db/               migrations/0001_init.sql src/open.rs migrate.rs writer.rs reader.rs search.rs repo/*.rs
    net/src/          client.rs tls.rs retry.rs rate.rs redact.rs
    audio/src/        pcm.rs decode/ gapless.rs resample.rs gain.rs eq.rs queue.rs signal_path.rs output.rs clock.rs
    output/src/       shared.rs wasapi_exclusive.rs coreaudio_hog.rs alsa_hw.rs
    engine/src/       control.rs loader.rs source.rs demux.rs ring.rs cache.rs device.rs
    subsonic/src/     auth.rs client.rs wire.rs map.rs time.rs catalogue.rs cursor.rs stream.rs (features/*.rs next)
    local/src/        scan.rs watch.rs tags.rs stream.rs
    library/src/      sync.rs identity.rs search.rs downloads.rs pending.rs offline.rs
    intel/src/        record.rs stats.rs rules/ generators/ similar.rs explain.rs
    metadata/src/     schedule.rs musicbrainz.rs coverart.rs lrclib.rs resolve.rs scrobble/
    app/src/          session.rs events.rs views.rs operations.rs sources.rs credentials.rs library.rs providers.rs gate.rs
    ffi/              uniffi.toml src/core.rs records.rs rows.rs events.rs secrets.rs error.rs bin/uniffi-bindgen.rs (render_c.rs in Phase 2)
    testkit/          src/ fixtures/ tests/dependency_rules.rs
  apps/
    desktop/          src/main.rs src/screens/ src/platform/ ui/screens/ ui/components/ ui/tokens.slint
    android/          app/ (Compose UI) playback/ (media3 service, AudioTrack, Keystore) 
    ios/              Rove/Screens/ Rove/Components/ Rove/Platform/ project.yml
  design/             tokens.json, original icons and wordmark
  packaging/          windows/ macos/ appimage/ flatpak/ deb/ rpm/ ios/
  tools/              fixture generation, benchmarks, token generation
```

## 5. Provider contract
A provider must implement only a descriptor, a probe, a catalogue and one way to play. Everything else is a typed optional feature. The shape follows Sonora's feature registry idea with Nori's source-qualified keys, designed afresh.
```rust
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = Result<T, ProviderError>> + Send + 'a>>;

/// Random id made when the user adds a source. Never a URL, so moving a server keeps the library.
/// 1 to 64 ASCII letters, digits, `-` or `_`, so `kind:source:remote-id` needs no escaping.
#[derive(Clone, Debug, PartialEq, Eq, Hash)] pub struct SourceId(Arc<str>);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum ItemKind { Track, Album, Artist, Playlist, Genre }
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ItemKey { pub source: SourceId, pub kind: ItemKind, pub remote_id: Arc<str> }
/// Servers number cover art apart from albums and artists, so it has its own reference.
pub struct ArtworkRef { pub source: SourceId, pub remote_id: Arc<str> }

pub trait Provider: Send + Sync {
    fn descriptor(&self) -> &Descriptor;
    /// Asks the server what it supports. Result is stored with its age.
    fn probe(&self) -> Fut<'_, Capabilities>;
    fn catalogue(&self) -> &dyn Catalogue;
    fn playback(&self) -> Playback<'_>;
    /// Absent fields mean "not supported", so the UI can hide the control.
    fn features(&self) -> Features<'_>;
}
pub trait Catalogue: Send + Sync {
    fn changes(&self, after: Option<Cursor>, limit: u32) -> Fut<'_, ChangeBatch>;
    fn item<'a>(&'a self, key: &'a ItemKey) -> Fut<'a, Item>;
    fn artwork<'a>(&'a self, artwork: &'a ArtworkRef, max_px: Option<u32>) -> Fut<'a, Box<dyn ByteStream>>;
}
/// `Full`: items not seen in the whole run are gone. `Incremental`: only `removed` items are.
pub enum ScanKind { Full, Incremental }
pub struct ChangeBatch { pub scan: ScanKind, pub items: Vec<Item>, pub removed: Vec<ItemKey>, pub next: Cursor, pub more: bool }
pub enum Playback<'a> {
    /// Rove receives bytes. Engine, EQ, gapless and cache all apply.
    Stream(&'a dyn StreamSource),
    /// Another player owns the audio. No Rove processing, no mixed queue, no signal-path claim.
    Handoff(&'a dyn HandoffPlayer),
}
pub trait StreamSource: Send + Sync {
    fn open<'a>(&'a self, track: &'a ItemKey, request: StreamRequest) -> Fut<'a, Box<dyn ByteStream>>;
}
pub struct StreamRequest { pub start: StreamStart, pub quality: Quality }
/// A stored file can be entered at any byte, a live transcode only at a time.
pub enum StreamStart { Byte(u64), TimeMs(u64) }
pub enum Quality { Original, Transcode { codec: Arc<str>, max_kbps: u32 } }
pub trait ByteStream: Send {
    fn info(&self) -> &StreamInfo;
    fn read<'a>(&'a mut self, buf: &'a mut [u8]) -> Fut<'a, usize>;
}
/// `start` is where the body really begins, because a server may ignore the request.
pub struct StreamInfo { pub mime: Option<String>, pub total_bytes: Option<u64>, pub start: StreamStart, pub ranged: bool, pub transcoded: bool }
pub trait HandoffPlayer: Send + Sync {
    fn play<'a>(&'a self, track: &'a ItemKey) -> Fut<'a, ()>;
    fn pause(&self) -> Fut<'_, ()>;
    fn resume(&self) -> Fut<'_, ()>;
}
#[derive(Default)]
pub struct Features<'a> {
    pub search: Option<&'a dyn Search>, pub favourites: Option<&'a dyn Favourites>,
    pub ratings: Option<&'a dyn Ratings>, pub playlists: Option<&'a dyn Playlists>,
    pub lyrics: Option<&'a dyn LyricsSource>, pub play_reports: Option<&'a dyn PlayReports>,
    pub remote_queue: Option<&'a dyn RemoteQueue>, pub similarity: Option<&'a dyn Similarity>,
}
/// `Redacted` can only be made by a constructor that scrubs URLs and `name=value` pairs.
pub struct ProviderError { pub kind: ErrorKind, pub retry_after: Option<Duration>, pub detail: Redacted }
/// Lives in `rove-types`, because `rove-net` reports the same kinds.
pub enum ErrorKind {
    Offline, Timeout, Tls, AuthRejected, AuthLockedOut, NotPermitted, NotFound,
    RateLimited, Unsupported, BadResponse, ServerFault, Cancelled,
}
```

**Error behaviour.** `Offline`, `Timeout`, `ServerFault` and `RateLimited` retry with backoff and honour `retry_after`. `AuthRejected` never retries by itself, because Navidrome limits failed logins; parallel requests share one lockout gate. `Unsupported` removes the capability and refreshes the UI.

**Isolation.** Each source gets its own task group, connection limit, timeouts and circuit breaker. A panic ends that task group and marks the source unhealthy, which requires `panic = "unwind"` in release builds. Local files and downloads never pass through a remote source's gate.

**Capability detection.** The probe asks for `getOpenSubsonicExtensions` without a login, which the specification allows, then calls `ping`, and stores names and versions. This order lets the first login already travel in a form (`formPost`). First use: `apiKeyAuthentication`, `formPost`, `transcodeOffset`, `songLyrics`, `indexBasedQueue`, `playbackReport`; later `sonicSimilarity`. A server that does not answer gets the plain Subsonic behaviour.

## 6. Audio engine
### 6.1 Threads
| Thread | Work | May block |
|---|---|---|
| Control | Owns playback state, receives commands, plans joins, emits events | On its channel |
| Loader, one per open source, two at most | Drives `ByteStream`, fills a bounded read buffer and the stream cache | Yes, on network and disk |
| Decode | Demux, decode, process, push to the ring | On space or data |
| Device callback | Copies from the ring, writes silence on underrun, counts it | **Never**: no lock, allocation, log or syscall |

The ring is single producer, single consumer (`rtrb`), sized in time: about 500 ms on desktop, and up to several seconds on Android so the CPU can sleep. A seek bumps a generation number, so the callback drops stale audio without a lock. `rove-audio` runs the same pipeline against a virtual clock and device in tests, which is Nori's best structural idea and needs none of its code.

### 6.2 Sources and network loss
- Sources are read as a bounded window with range requests. A whole album is never loaded. The next track starts loading when the current one is safely buffered.
- Files under the cache limit are written to disk as they arrive, keyed by `ItemKey` and quality, not by URL.
- On a drop: keep playing buffered audio, resume from the first missing byte with growing waits, then pause in a `WaitingForNetwork` state that keeps position. A downloaded or local copy of the same identity may replace the source. Skipping is only automatic for a permanent error such as `NotFound`.
- Seeking uses byte ranges for original files, and `transcodeOffset` for transcodes only if the server advertises it. Otherwise the UI shows the limit.

### 6.3 Formats, gapless and format changes
- Unmodified upstream Symphonia for FLAC, MP3, AAC-LC, ALAC, Vorbis and WAV; `opus-rs` for Opus (TD-007). HE-AAC is reported as unsupported until a platform decoder path is approved.
- Decoded integers stay integers. If no processing is active, FLAC of up to 32 bits reaches the backend as `i32`. When volume, ReplayGain, EQ, crossfade or resampling is active, samples are processed in floating point and dithered when reduced to 16 bits.
- Gapless: trim encoder delay and padding, then append the next track's first sample straight after the last. Crossfade is off by default and never applies between consecutive tracks of one album.
- When rate or channels change: *Match track* drains and reopens the device, giving correct rate and a short gap. *Keep stream* resamples the next track and has no gap. Default: *Keep stream* in shared mode, *Match track* in exclusive mode. The signal path states which happened.

### 6.4 Output and the signal path
```rust
pub trait OutputBackend: Send {
    fn devices(&self) -> Result<Vec<DeviceInfo>, OutputError>;
    fn open(&mut self, device: &DeviceId, want: &OutputRequest, render: Box<dyn Render>)
        -> Result<Box<dyn OutputStream>, OutputError>;
}
/// Runs on the real-time thread.
pub trait Render: Send { fn render(&mut self, out: PcmMut<'_>) -> usize; }
pub enum PcmMut<'a> { F32(&'a mut [f32]), I32(&'a mut [i32]) }
pub trait OutputStream: Send {
    fn granted(&self) -> &Granted;
    fn set_running(&mut self, running: bool) -> Result<(), OutputError>;
    fn played_frames(&self) -> Option<u64>;
}
pub struct OutputRequest { pub format: PcmFormat, pub mode: OutputMode }
pub enum OutputMode { Shared, Exclusive }
/// What the device really gave us, not what we asked for.
pub struct Granted {
    pub format: PcmFormat, pub mode: OutputMode,
    pub system_untouched: Evidence, pub fallback_reason: Option<FallbackReason>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Evidence { ConfirmedByApi, Altered, Unknown }
pub enum Change { Resampled { from: u32, to: u32 }, Gain(f32), Equalised, Crossfaded, Remixed, BitsReduced { from: u8, to: u8 } }
pub struct SignalPath { pub lossless_source: bool, pub changes: Vec<Change>, pub output: Evidence }
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict { BitPerfect, LosslessAltered, LosslessOutputUnknown, Lossy }
impl SignalPath {
    pub fn verdict(&self) -> Verdict {
        match (self.lossless_source, self.changes.is_empty(), self.output) {
            (false, _, _) => Verdict::Lossy,
            (true, true, Evidence::ConfirmedByApi) => Verdict::BitPerfect,
            (true, true, Evidence::Unknown) => Verdict::LosslessOutputUnknown,
            _ => Verdict::LosslessAltered,
        }
    }
}
```

"Bit-perfect" is shown only for `Verdict::BitPerfect`. Even then it means the OS confirmed an unmixed path; what the DAC does is outside Rove's knowledge. Shared mode is never called bit-perfect.

| Platform | Default | Exclusive or bit-perfect | Phase |
|---|---|---|---|
| Windows | WASAPI shared, cpal | WASAPI exclusive, separate backend | 2; 7 |
| macOS | CoreAudio shared, cpal | Hog mode with device rate | 2; 7 |
| Linux | cpal: ALSA, or its PipeWire and PulseAudio features | ALSA `hw` device | 2; 7 |
| Android | `AudioTrack` fed by Rust | `MIXER_BEHAVIOR_BIT_PERFECT` to USB DACs, Android 14+ | 3; 7 |
| iOS | RemoteIO audio unit pulling from Rust | Not claimed | 7 |

**Android.** A media3 `MediaLibraryService` holds the session, notification, focus and Android Auto tree. Its `Player` mirrors Rust state. A Kotlin thread writes to `AudioTrack` from a direct buffer that Rust fills in large blocks. `AudioTrack` is preferred over AAudio because the bit-perfect API is written for it and large buffers let the CPU sleep [inferred; spike S4 measures both].
**iOS.** Swift owns `AVAudioSession`, interruptions, route changes and remote commands. The render block calls one C function in Rust.

## 7. FFI boundary
Stock UniFFI 0.33 generates Kotlin and Swift from one crate (TD-006). Desktop calls `rove-app` directly.

- **Crosses:** commands, records, enums, page handles, events, foreign traits for the secret store, connectivity and media session. **Does not cross:** display strings, SQL, stream URLs, per-row calls. A login crosses once on its way in, and then only between the core and the platform's secret store.
- **Chunky calls:** one call returns a full screen model or a page of up to 200 rows. Lists use a `ViewId` with a version; `page(view, version, offset, limit)` answers `Stale` with the new version if the data moved. The version comes from revision numbers that the catalogue functions of `rove-db` raise in the transaction that changes the rows, so pages of one version always fit together.
- **Events:** one ordered listener on its own thread. Events are not kept while there is no listener, so a client sets it before it reads. A library change that the rate limit holds back can arrive after later events, never before earlier ones. Library changes are merged to 10 per second at most and say *what changed*, not the data. Playback position is a timestamped snapshot that clients extrapolate, so there is no ticking.
- **Threads:** UniFFI async calls hand their work to the core's Tokio runtime and can be awaited on any executor. Opening and shutting down use a short-lived thread, because the runtime starts and ends with them. Clients never block a UI thread. UniFFI 0.33 has no general cancellation: a cancelled Swift task keeps polling until the Rust future ends. Every operation that can run long therefore takes an operation id from `new_operation()` and is stopped with an explicit `cancel(op)`, which ends it with `Cancelled` (TD-024).
- **Closing:** `shutdown()` refuses new calls, cancels operations, lets running calls finish for up to 4 seconds, stores queued writes and delivers the last events. It is not called `close`, because every Kotlin object from UniFFI already has a `close` that only releases the handle.
- **Audio callback** (Phase 2)**:** outside UniFFI, because it must not allocate.
```rust
/// Fills interleaved frames. Returns frames written; the rest is already silence.
/// # Safety
/// `renderer` came from the engine and is alive; `out` holds `frames * channels` samples.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rove_render_f32(renderer: *mut Renderer, out: *mut f32, frames: u32) -> u32 {
    if renderer.is_null() || out.is_null() { return 0; }
    unsafe { (*renderer).fill(out, frames) }
}
```

## 8. Database
One SQLite file (bundled, WAL), one writer thread with batched transactions, a small pool of readers. Migrations are numbered SQL files each applied in its own transaction, which also sets `PRAGMA user_version`. An existing file is backed up once before an upgrade, and a newer schema is refused.

**Two ideas carry the design.** Catalogue rows (`track`, `album`, `artist`) belong to one source and can be deleted. An `identity` is Rove's own notion of the same recording, release or artist across sources; plays, stats and playlists point to it and are never deleted by a sync. Identities match by MBID first, then by a normalised key plus duration for tracks. Merges are recorded in `merged_into`, so they can be undone.
```sql
CREATE TABLE setting(key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT, WITHOUT ROWID;
CREATE TABLE source(id INTEGER PRIMARY KEY, uid TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, name TEXT NOT NULL,
  config_json TEXT NOT NULL DEFAULT '{}', credential_ref TEXT, -- a keystore handle, never the secret
  enabled INTEGER NOT NULL DEFAULT 1, sort INTEGER NOT NULL DEFAULT 0) STRICT;
CREATE TABLE source_capability(source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE,
  name TEXT NOT NULL, versions TEXT NOT NULL, checked_ms INTEGER NOT NULL, PRIMARY KEY(source_id, name)) STRICT, WITHOUT ROWID;
CREATE TABLE sync_state(source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE, scope TEXT NOT NULL,
  cursor TEXT, generation INTEGER NOT NULL DEFAULT 0, finished_ms INTEGER, last_error TEXT, PRIMARY KEY(source_id, scope)) STRICT, WITHOUT ROWID;
CREATE TABLE identity(id INTEGER PRIMARY KEY, kind TEXT NOT NULL CHECK(kind IN ('track','album','artist')),
  mbid TEXT, match_key TEXT NOT NULL, duration_ms INTEGER, -- tracks only: the reference length for matching
  merged_into INTEGER REFERENCES identity(id)) STRICT;
CREATE UNIQUE INDEX identity_mbid ON identity(kind, mbid) WHERE mbid IS NOT NULL AND merged_into IS NULL;
CREATE INDEX identity_match ON identity(kind, match_key);
CREATE TABLE artwork(id INTEGER PRIMARY KEY, origin TEXT NOT NULL, origin_ref TEXT NOT NULL, sha256 TEXT,
  width INTEGER, height INTEGER, accent_rgb INTEGER, fetched_ms INTEGER, UNIQUE(origin, origin_ref)) STRICT;
CREATE TABLE artist(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE, remote_id TEXT NOT NULL,
  identity_id INTEGER NOT NULL REFERENCES identity(id), name TEXT NOT NULL, sort_name TEXT NOT NULL,
  artwork_id INTEGER REFERENCES artwork(id) ON DELETE SET NULL, starred_ms INTEGER, rating INTEGER, generation INTEGER NOT NULL,
  UNIQUE(source_id, remote_id)) STRICT;
CREATE TABLE album(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE, remote_id TEXT NOT NULL,
  identity_id INTEGER NOT NULL REFERENCES identity(id), title TEXT NOT NULL, sort_title TEXT NOT NULL, artist_text TEXT NOT NULL,
  year INTEGER, original_year INTEGER, release_type TEXT, compilation INTEGER NOT NULL DEFAULT 0, label TEXT, track_total INTEGER,
  artwork_id INTEGER REFERENCES artwork(id) ON DELETE SET NULL, added_ms INTEGER, starred_ms INTEGER, rating INTEGER,
  generation INTEGER NOT NULL, UNIQUE(source_id, remote_id)) STRICT;
CREATE TABLE track(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE, remote_id TEXT NOT NULL,
  identity_id INTEGER NOT NULL REFERENCES identity(id), album_id INTEGER REFERENCES album(id) ON DELETE SET NULL,
  title TEXT NOT NULL, sort_title TEXT NOT NULL, artist_text TEXT NOT NULL, disc INTEGER NOT NULL DEFAULT 1, number INTEGER,
  duration_ms INTEGER NOT NULL, year INTEGER, codec TEXT, bitrate INTEGER, sample_rate INTEGER, bit_depth INTEGER, channels INTEGER,
  size INTEGER, bpm INTEGER, rg_track_gain REAL, rg_track_peak REAL, rg_album_gain REAL, rg_album_peak REAL,
  path TEXT, mtime_ms INTEGER, added_ms INTEGER, starred_ms INTEGER, rating INTEGER, generation INTEGER NOT NULL,
  UNIQUE(source_id, remote_id)) STRICT;
CREATE INDEX track_album ON track(album_id, disc, number); CREATE INDEX track_identity ON track(identity_id);
CREATE INDEX track_added ON track(added_ms, id, source_id); CREATE INDEX track_sort ON track(sort_title, id, source_id);
CREATE INDEX album_identity ON album(identity_id); CREATE INDEX artist_identity ON artist(identity_id);
CREATE TABLE genre(id INTEGER PRIMARY KEY, name TEXT NOT NULL, name_key TEXT NOT NULL UNIQUE) STRICT;
CREATE TABLE track_genre(track_id INTEGER NOT NULL REFERENCES track(id) ON DELETE CASCADE, genre_id INTEGER NOT NULL REFERENCES genre(id),
  PRIMARY KEY(track_id, genre_id)) STRICT, WITHOUT ROWID;
CREATE INDEX track_genre_by ON track_genre(genre_id, track_id);
CREATE TABLE track_mood(track_id INTEGER NOT NULL REFERENCES track(id) ON DELETE CASCADE, mood TEXT NOT NULL, origin TEXT NOT NULL,
  PRIMARY KEY(track_id, mood, origin)) STRICT, WITHOUT ROWID;
CREATE TABLE track_artist(track_id INTEGER NOT NULL REFERENCES track(id) ON DELETE CASCADE, artist_id INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
  role TEXT NOT NULL, position INTEGER NOT NULL, PRIMARY KEY(track_id, role, position)) STRICT, WITHOUT ROWID;
CREATE INDEX track_artist_by ON track_artist(artist_id, track_id);
CREATE TABLE album_artist(album_id INTEGER NOT NULL REFERENCES album(id) ON DELETE CASCADE, artist_id INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
  position INTEGER NOT NULL, PRIMARY KEY(album_id, position)) STRICT, WITHOUT ROWID;
CREATE TABLE play(id INTEGER PRIMARY KEY, uid TEXT NOT NULL UNIQUE, device_uid TEXT NOT NULL, -- uid allows a later merge between devices
  track_identity INTEGER NOT NULL REFERENCES identity(id), album_identity INTEGER REFERENCES identity(id), artist_identity INTEGER REFERENCES identity(id),
  title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT, recording_mbid TEXT, source_uid TEXT, remote_id TEXT, -- kept if the library goes
  started_ms INTEGER NOT NULL, tz_offset_min INTEGER NOT NULL, heard_ms INTEGER NOT NULL CHECK(heard_ms >= 0), duration_ms INTEGER NOT NULL,
  completed INTEGER NOT NULL, skipped INTEGER NOT NULL, session_id INTEGER NOT NULL, context TEXT, origin TEXT NOT NULL DEFAULT 'rove',
  CHECK(completed IN (0,1) AND skipped IN (0,1) AND completed + skipped < 2)) STRICT;
CREATE INDEX play_time ON play(started_ms); CREATE INDEX play_track ON play(track_identity, started_ms);
CREATE INDEX play_album ON play(album_identity, session_id);
CREATE TABLE track_stat(track_identity INTEGER PRIMARY KEY REFERENCES identity(id), plays INTEGER NOT NULL, completions INTEGER NOT NULL,
  skips INTEGER NOT NULL, heard_ms INTEGER NOT NULL, first_ms INTEGER NOT NULL, last_ms INTEGER NOT NULL, taste REAL NOT NULL, taste_ms INTEGER NOT NULL) STRICT;
CREATE TABLE day_stat(day INTEGER NOT NULL, track_identity INTEGER NOT NULL REFERENCES identity(id), plays INTEGER NOT NULL, heard_ms INTEGER NOT NULL,
  PRIMARY KEY(day, track_identity)) STRICT, WITHOUT ROWID;
CREATE TABLE album_progress(album_id INTEGER PRIMARY KEY REFERENCES album(id) ON DELETE CASCADE, eligible INTEGER NOT NULL, completed INTEGER NOT NULL,
  best_session INTEGER NOT NULL, last_ms INTEGER) STRICT;
CREATE TABLE similar_edge(kind TEXT NOT NULL, from_identity INTEGER NOT NULL REFERENCES identity(id), to_identity INTEGER NOT NULL REFERENCES identity(id),
  signal TEXT NOT NULL, score REAL NOT NULL, updated_ms INTEGER NOT NULL, PRIMARY KEY(kind, from_identity, signal, to_identity)) STRICT, WITHOUT ROWID;
CREATE TABLE playlist(id INTEGER PRIMARY KEY, uid TEXT NOT NULL UNIQUE, source_id INTEGER REFERENCES source(id) ON DELETE CASCADE, remote_id TEXT,
  kind TEXT NOT NULL CHECK(kind IN ('manual','smart','generated')), name TEXT NOT NULL, updated_ms INTEGER NOT NULL,
  comment TEXT, editable INTEGER NOT NULL DEFAULT 1, remote_count INTEGER, artwork_id INTEGER REFERENCES artwork(id) ON DELETE SET NULL,
  UNIQUE(source_id, remote_id)) STRICT;
CREATE TABLE playlist_item(playlist_id INTEGER NOT NULL REFERENCES playlist(id) ON DELETE CASCADE, position INTEGER NOT NULL,
  identity_id INTEGER NOT NULL REFERENCES identity(id), track_id INTEGER REFERENCES track(id) ON DELETE SET NULL,
  title TEXT NOT NULL, artist TEXT NOT NULL, reason_json TEXT, PRIMARY KEY(playlist_id, position)) STRICT, WITHOUT ROWID;
CREATE INDEX playlist_item_track ON playlist_item(track_id); -- else removing a source checks every playlist row per track
CREATE TABLE smart_rule(playlist_id INTEGER PRIMARY KEY REFERENCES playlist(id) ON DELETE CASCADE, rule_version INTEGER NOT NULL, rule_json TEXT NOT NULL,
  depends INTEGER NOT NULL, dirty INTEGER NOT NULL DEFAULT 1, seed INTEGER NOT NULL DEFAULT 0, evaluated_ms INTEGER, next_due_ms INTEGER) STRICT;
CREATE INDEX smart_dirty ON smart_rule(dirty, next_due_ms);
CREATE TABLE queue_state(id INTEGER PRIMARY KEY CHECK(id = 1), current_entry INTEGER, position_ms INTEGER NOT NULL, repeat_mode TEXT NOT NULL,
  shuffle_seed INTEGER, updated_ms INTEGER NOT NULL) STRICT;
CREATE TABLE queue_item(entry_id INTEGER PRIMARY KEY, play_order INTEGER NOT NULL, original_order INTEGER NOT NULL, source_uid TEXT NOT NULL,
  remote_id TEXT NOT NULL, identity_id INTEGER REFERENCES identity(id), title TEXT NOT NULL, artist TEXT NOT NULL, context TEXT) STRICT;
CREATE INDEX queue_order ON queue_item(play_order);
CREATE TABLE download(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE, remote_id TEXT NOT NULL,
  quality TEXT NOT NULL, state TEXT NOT NULL CHECK(state IN ('queued','running','paused','done','failed')), path TEXT, bytes_done INTEGER NOT NULL DEFAULT 0,
  bytes_total INTEGER, sha256 TEXT, wanted_by TEXT NOT NULL, error TEXT, UNIQUE(source_id, remote_id, quality)) STRICT;
CREATE TABLE pending_write(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE, op TEXT NOT NULL,
  target TEXT NOT NULL, payload_json TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, next_try_ms INTEGER NOT NULL, UNIQUE(source_id, op, target)) STRICT;
CREATE TABLE scrobble_outbox(play_id INTEGER NOT NULL REFERENCES play(id) ON DELETE CASCADE, service TEXT NOT NULL, state TEXT NOT NULL
  CHECK(state IN ('waiting','sent','refused')), attempts INTEGER NOT NULL DEFAULT 0, next_try_ms INTEGER NOT NULL, PRIMARY KEY(play_id, service)) STRICT, WITHOUT ROWID;
CREATE TABLE fact(identity_id INTEGER NOT NULL REFERENCES identity(id), field TEXT NOT NULL, origin TEXT NOT NULL, value_json TEXT NOT NULL,
  confidence REAL NOT NULL CHECK(confidence BETWEEN 0 AND 1), fetched_ms INTEGER NOT NULL, PRIMARY KEY(identity_id, field, origin)) STRICT, WITHOUT ROWID;
CREATE TABLE lookup(service TEXT NOT NULL, request_key TEXT NOT NULL, state TEXT NOT NULL, tries INTEGER NOT NULL DEFAULT 0, next_try_ms INTEGER,
  PRIMARY KEY(service, request_key)) STRICT, WITHOUT ROWID;
CREATE TABLE lyrics(identity_id INTEGER NOT NULL REFERENCES identity(id), origin TEXT NOT NULL, synced INTEGER NOT NULL, lang TEXT NOT NULL DEFAULT '',
  body TEXT NOT NULL, fetched_ms INTEGER NOT NULL, PRIMARY KEY(identity_id, origin, lang)) STRICT, WITHOUT ROWID;
CREATE TABLE search_ref(rowid INTEGER PRIMARY KEY, kind TEXT NOT NULL, entity_id INTEGER NOT NULL, UNIQUE(kind, entity_id)) STRICT;
CREATE VIRTUAL TABLE search USING fts5(title, artist, album, content='', contentless_delete=1,
  tokenize='unicode61 remove_diacritics 2', prefix='2 3');
```

`identity.duration_ms` is the length of the first recording seen. Later tracks are compared with it, so small differences cannot add up, and a track in a playlist can be matched again after its source was removed.

Stats tables are caches: they are updated in the same transaction as the play and can be rebuilt from `play`. The queue and stored plays keep their own titles, so a removed server still shows readable history. The writer updates `search` with each catalogue batch. A second, typo-tolerant pass is a Phase 5 option.

## 9. Local intelligence
**Play facts.** `heard_ms` counts audio that reached the device, not wall time or seeks. *Completed* means at least 90% heard, or the end was reached with at least 80% heard. *Skipped* means the listener moved on under 30 s and under 30%. Otherwise the play is partial. Scrobble eligibility is separate: over 30 s long, and half or four minutes heard. Going back, stopping and faults are never skips. Pauses, seeks and a changed device stay within one play; each round of a repeated track is its own. All thresholds are named constants with tests.
```rust
pub enum Target { Track, Album, Artist }
pub struct RuleSet { pub version: u16, pub target: Target, pub root: Node, pub order: Order, pub limit: Option<Limit> }
pub enum Node { All(Vec<Node>), Any(Vec<Node>), Not(Box<Node>), Test { field: Field, op: Op, value: Value } }
pub enum Field {
    Title, Artist, AlbumTitle, Genre, Mood, Label, ReleaseType, Compilation, Year, OriginalYear, Decade, Added,
    Duration, Bpm, Codec, SampleRate, BitDepth, Starred, Rating, Source, Downloaded, InPlaylist,
    Plays { days: Option<u32> }, Skips { days: Option<u32> }, LastPlayed, FirstPlayed,
    AlbumProgress, AlbumLastPlayed, FinishedInOneSession,
}
pub enum Op { Is, IsNot, Contains, StartsWith, LessThan, MoreThan, Between, InLastDays, NotInLastDays, IsSet }
pub enum Value { Text(String), Number(f64), Range(f64, f64), Flag(bool), Ids(Vec<i64>) }
pub enum Order { Field(Field, Direction), Random { reseed_days: u32 }, Balanced { max_per_artist: u32 } }
pub enum Direction { Up, Down } pub enum Limit { Items(u32), Minutes(u32) }
/// Every generated pick carries one. Clients turn it into words.
pub enum Reason {
    Played { times: u32 }, Favourite, PlayedButQuiet { plays: u32, days_silent: u32 }, FromDecade(i32),
    UnfinishedAlbum { done: u32, of: u32 }, SharesArtist(String), SharesGenre(String), // names
    HeardTogether { sessions: u32 }, Added { days_ago: u32 }, ByLot,
}
```

- **Rules** compile to parameterised SQL only; user text is never spliced in. Limits: 5 levels, 100 nodes. An album target matches albums and then expands to their tracks in order. Fields with no data on a source are shown as unavailable instead of silently matching nothing.
- **Self-updating.** Each rule stores a bit set of what it reads (history, favourites, catalogue, playlists, time). A commit marks matching rules dirty; a debounced job re-evaluates them off the playback path. Rules that depend on time are also due at the next local midnight. Random order keeps its seed until its period ends, so a list does not reshuffle while it is being used.
- **Mixes.** `rove_intel::mixes` makes all generated playlists from one read of the library: for you, on repeat, discovery, recently added, forgotten favourites, most played, unfinished albums, random albums, and mixes per artist, genre and decade. They are `playlist` rows of kind `generated` without a source. They are made again a few seconds after the catalogue, a mark or the history changes, and on a new day; nothing happens if the revisions, the last play and the day are the same. Lots depend on the mix, the day and the song, so on one day a mix moves only where something changed. At 100,000 tracks and 500,000 plays this takes about 0.5 s on a cloud machine (`cargo run --release -p rove-intel --example mix_times -- 100000 500000`).
- **Album completion.** Eligible tracks last 30 s or more. An album counts if it has at least three. *Completed* means every eligible track has a completed play attributed to that album identity. *In one sitting* means that within one session, where a session ends after 30 idle minutes. *Never completed* means started, below 100%, and not played in the last 14 days. If `track_total` exceeds the tracks held, the album is labelled as incomplete in the library and not blamed on the listener.
- **Forgotten tracks.** At least three completed plays, or starred, or rated 4 or more; no play for 180 days; last listen was not a skip. A favourite that Rove never saw played counts if it was marked 180 days ago. Ranked by past taste, which decays with a 30-day half-life and is stored with its timestamp.
- **Decades.** Uses `original_year` before `year`, so remasters land in the right decade. A mix needs 25 tracks, blends known and unheard, and allows two tracks per artist while there are enough artists.
- **Similar and radio.** Score = weighted sum of shared credited artists, genre overlap weighted by rarity, year distance, and tracks heard in the same session. Shared manual playlists are not used yet. Server similarity, `sonicSimilarity` or ListenBrainz results are stored as `similar_edge` rows with their own signal name by other crates, so `rove-intel` treats them as optional input. Weights are fixed and documented in v1, not learned.
- **Genres and categories.** Genre names are normalised (case, separators, known aliases) into one table. Artists and albums take their categories from their tracks, weighted by count, plus MusicBrainz genres when enabled. Each user can rename or merge genres locally.
- **Mood.** Moods come from file tags and from servers that send them, stored with their origin, and can be used in rules. Rove does not guess moods from audio in v1: neither reference does it for recommendations, and a poor guess is worse than none. An audio model would need its own decision record.
- **Discovery** in v1 means unheard music in the user's own library near what they like. It does not promise music they do not own.

| Works from local data alone | Better with outside data | Needs outside data |
|---|---|---|
| History, stats, most and least played, forgotten, decades, unfinished albums, all rules, smart playlists | Similar artist and track, artist radio, original years, labels | Artists not in the library, acoustic similarity |

A new user has no history. Until about 200 plays exist, mixes lean on favourites, genres and recent additions and say so. Importing play counts from a server is offered, and marked with its own `origin`.

## 10. Metadata pipeline
1. Use MBIDs already in tags or sent by the server. No request is needed.
2. Otherwise look up the **release** (artist, title, track count, durations), not each track. At one request per second, 1,500 albums take under an hour, even with two requests each; 20,000 single lookups take over five hours.
3. Accept a match only above a confidence threshold with a clear lead over the second candidate. Otherwise store it as a suggestion for review.
4. Write each value to `fact` with origin and confidence. Display priority: user edit, file tag or server, MusicBrainz, others. Original data is never overwritten, so removing an origin undoes it.

One scheduler per service enforces limits across the whole app: MusicBrainz 1 per second with an identifying User-Agent, LRCLIB within its published rate. `lookup` stops repeat requests, including for "not found". Work runs when idle, on unmetered networks by default, and never delays playback. Each service has its own switch, and its description says what is sent.

**Scrobbling.** The server gets plays through the provider's `play_reports` feature. ListenBrainz and Last.fm get them from `scrobble_outbox`, which survives restarts. Navidrome can forward plays to the same services itself, so Rove asks which one should do it to avoid double counts. Last.fm is used only for scrobbling, because its terms restrict keeping its data.

## 11. Credentials, security and logging
| Platform | Primary store | If unavailable |
|---|---|---|
| Windows | Credential Manager through `keyring` 4.2.0 | Session only |
| macOS | Keychain through `keyring` | Session only |
| Linux | Secret Service through `keyring` | User chooses: session only, or a file sealed with a passphrase (Argon2id, XChaCha20-Poly1305) |
| Android | Key in Android Keystore, sealed blob in app storage, implemented in Kotlin | Sign in again; blob excluded from backup |
| iOS | Keychain, available after first unlock, this device only | Sign in again. Sideloaded signing may change Keychain access, so spike S6 tests it |

- The database holds only `credential_ref`, a random reference. The secret store and the database cannot share a transaction, so a reference is noted in the database before its secret is written and until it is deleted. A start with a persistent store deletes whatever an interrupted call or a locked keystore left behind. Plaintext storage is not offered as an option anywhere. Subsonic token login still needs the password on the device, because each salt needs a fresh hash. Prefer an API key where the server advertises it.
- A phone app that gives no secret store gets the session-only one, and `secret_state()` says so. Errors of a client's store carry no text. UniFFI and the client's runtime copy a login into memory that Rove cannot wipe.
- Salts are random per request. `formPost` keeps credentials out of URLs where the server advertises it. Cache keys never include a URL.
- `Secret` zeroes on drop and has no `Display`, `Serialize` or revealing `Debug`. `rove-net` is the only place that logs requests, and it logs method, host alias, path and status, without the query. A test sends canary secrets through every path and searches all logs, errors and the database file for them.
- TLS verification is on. A self-signed server needs an explicit fingerprint confirmation that is stored for that source. Plain HTTP works with a warning, since home servers often use it.
- Server data is untrusted: size limits on responses, images and tags; sanitised file names; fuzz targets for tag, lyric and response parsing.
- No keys in the repository. Optional service keys are injected at build time or entered by the user, and treated as public.
- No telemetry. Diagnostic export is manual, previewed and redacted.

## 12. Performance budgets
**Targets to validate, not claims.** Reference devices are chosen in Phase 1. Synthetic library: 100,000 tracks, 500,000 plays, unless stated.

| Measure | Target |
|---|---|
| Launch to a usable library, 95th percentile | 1.5 s desktop, 2.5 s mid-range Android |
| Search keystroke to results, 95th percentile | 50 ms |
| Page of 200 rows across FFI, 95th percentile | 10 ms |
| Press play to sound: local; LAN server | 150 ms; 500 ms |
| Smart playlist refresh, 95th percentile | 250 ms, off the UI thread |
| Device callback | No allocation or lock; no underrun in a 4-hour run |
| Scrolling a 20,000-row list | No frame over 32 ms on the reference device |
| Android screen-off FLAC battery use | Within 1.3 times a plain media3 player |
| Desktop memory while playing | 250 MB |

## 13. Test strategy
- **Audio:** decode against reference FLAC MD5 sums, including 32-bit stereo; joins checked to the sample through the virtual device; seek accuracy per codec; network faults scripted by time.
- **Contract:** one suite runs against every provider. OpenSubsonic runs against recorded, scrubbed responses in each PR and a real Navidrome container nightly.
- **Database:** every migration from every released version, with a populated file; rollups compared with a rebuild from `play`; property tests for the rule compiler.
- **Intelligence:** fixed histories with a fixed clock and exact expected results.
- **Clients:** view-model tests, screenshot tests in light, dark and large text, keyboard paths, and an accessibility-tree check.
- **Real devices:** audio routes, background playback and screen readers are checked by hand from a list, because CI cannot prove them.
