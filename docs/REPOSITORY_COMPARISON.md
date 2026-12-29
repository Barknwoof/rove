# Repository comparison: Nori, Sonora, and the Rove brief

Read-only analysis. Revisions: nori `8825eb8`, sonora `cb1d610`, sonora-core `ad1bc91`. Paths are `repo/path:line`.
Tags: **[read]** seen in code; **[doc]** stated in the repo's own docs, not confirmed in code; **[inferred]** concluded from what was read or from an absence found by grep. Untagged claims with a path are read. Nothing was built or run. Sonora's iOS and Android app repositories were not cloned.

## 0. Headline

Nori already covers most of the Rove brief, on the same platforms (its iOS app has never run on a real iPhone), with the same stack (Rust core, Compose, Slint, SwiftUI). That includes the piece planned as Rove's differentiator: rule-based smart playlists **are** evaluated on the device, over a local SQLite index plus local play history (`nori/crates/library/src/smart.rs:1`, `:38-42`, `:638`). Local stats, "forgotten favourites", daily and weekly mixes and a taste model are also there.

What Rove could honestly claim that neither project does:
1. A metadata enrichment pipeline (MusicBrainz, Cover Art Archive, AcoustID). Neither has one.
2. Secrets in the OS keystore. Neither does this for account credentials.
3. Richer intelligence: album-level rules, never-completed albums, generated decade mixes, explained picks, audio similarity.
4. Exclusive output on desktop combined with an OpenSubsonic library. Sonora has exclusive output; Nori does not.
5. OpenSubsonic negotiated by advertised extensions, plus index-based queue sync.

Rove should be scoped around those, not around "local smart playlists" alone.

## 1. Snapshot

| | Nori | Sonora (desktop + core) |
|---|---|---|
| First commit | 2026-09-17 (about 3.5 months old) | 2026-08-03 (about 5 months old) |
| Commits | 2551 | 4384 desktop; 1341 core |
| Concentration | filipton 78%, top two 96% | top two 75% desktop, 70% core |
| Rust size | 509k lines under `crates/`, plus 190k vendored | 185k desktop + 182k core |
| Other code | Kotlin 65k, Swift 26k, Slint 23k, Svelte/TS 29k | None here (phone apps are separate repos) |
| Release | v1.0.0 on 2026-11-23, latest stable v1.3.7, HEAD 1.4.0-beta.3 | v0.55.2, still 0.x |
| Cadence | 79 tags including nightly | 82 tags including nightly |
| `#[test]` count | about 5,555 | about 1,590 (including tokio and gpui tests) |

Notes:
- The clones may be history-trimmed or squashed, so contributor share is a git-author count only.
- Release cadence is very fast (Nori shipped 1.3.1 to 1.3.7 within two weeks). Any code Rove adapts will drift quickly.
- Nori iPhone maturity is low: "Nothing has run on an iPhone yet" (`nori/docs/developers/iphone.md`, Requirements) [doc]. iOS is therefore an open field.

## 2. Architecture

### Nori
Layers: client → `host` (session) → `core` (per-profile `Core` + `Client`) → domain crates → `engine` (I/O, demux, cache, ring) → `player` (decode, DSP, transitions, queue order, no I/O). Crate map: `nori/crates/README.md`.
- `player` does no I/O and runs against a virtual clock, so the whole pipeline is testable offline. **This is the best structural idea to take.**
- `host::Session` owns one open profile. Desktop, terminal, iPhone and web use it. Android bypasses it and drives core and engine directly, with a media3 service [doc]. The result is two orchestration paths to maintain.
- `Provider` is one wide trait with defaults (`nori/crates/core/src/providers/mod.rs:43`). Built-in providers: Subsonic, Local, Plugin, Hosted (LAN jam), Group (`nori/docs/developers/providers.md`).
- Plugins are WebAssembly components run by Wasmtime, defined in `nori/wit/plugin.wit`. YouTube Music and SoundCloud are plugins in a separate repo.

**FFI, three kinds:**
| Client | Boundary | Why |
|---|---|---|
| Android | UniFFI records and calls over a *forked* JNI generator and runtime (`nori/vendor/uniffi_bindgen`, `nori/crates/uniffi-jni-runtime`), plus about 145 hand-written `external fun` for hot paths | Direct buffers, cancellation and object-lifetime patches (`nori/Cargo.toml`, workspace dependency comment) |
| iPhone | Hand-written C ABI, JSON for page data (`nori/iphone/App/nori_ios.h`, `nori_iphone.h`, about 250 `nori_ios_*` names) | Stated reason: `crates/ios` already covered paging, sync and render callbacks with tests, and this tree's UniFFI generator is patched for Kotlin over JNI (`iphone.md`, Decision 1) |
| Desktop, CLI | Plain Rust | |
| Web | wasm-bindgen worker + AudioWorklet | |

The C ABI is a consequence of Nori's fork, not a verdict on UniFFI for Swift. Sonora uses stock UniFFI 0.33 for both Swift and Kotlin from one crate (`sonora-core/crates/mobile/src/lib.rs`, `crate-type = ["staticlib","cdylib"]`). **For Rove: stock UniFFI for both, plus one small C callback for audio render** [recommendation].

**Threading [doc]:** one engine thread, one `nori-load` thread per loading song, one DB writer thread (`nori/crates/db/src/background.rs`), one executor thread per async executor, and the device callback, which only pulls from a lock-free ring (`nori/crates/engine/src/output.rs:1-5`). Steady playback is allocation-free and tested as such. Decoding runs in bursts of about 10 s to save battery.

**UI boundary:** the core returns data and enums, never display strings. Page layouts, menus and the settings pages are described in Rust, so all clients draw the same structure.

### Sonora
Layers: `sonora` → `views` → `state` → sonora-core. The core splits into `logic` (rules), `archive` (disk), `music` (traits), `sound`, `engine`, one crate per provider, and `mobile` (`sonora-core/AGENTS.md`).
- Dependency direction is documented as strict, and a provider may never depend on another provider.
- Async is tokio throughout. Blocking SQLite is called off the main thread by convention.
- Small mandatory trait surface plus typed optional features (section 5). Cleaner than Nori's wide trait.
- Desktop UI is GPUI, not Slint, so no desktop UI code carries over to Rove.

## 3. Audio

| Topic | Nori | Sonora |
|---|---|---|
| FLAC, MP3, AAC-LC, ALAC, Vorbis | Symphonia 0.6.1, vendored and patched (`nori/crates/player/src/decode.rs:1`) | Symphonia 0.6.1 fork through a rodio fork |
| Opus | `opus-rs` (pure Rust port), vendored. Mono and stereo only | libopus adapter wrapper (`sonora-core/crates/sound/src/opus.rs`) |
| HE-AAC | Not in Rust; platform decoder (Android MediaCodec). Other platforms not verified | `rusty_aac`, pinned exactly |
| WAV, AIFF | Yes, PCM path (`nori/crates/engine/src/demux.rs:1353`) | PCM decoder (`sound/src/decode.rs:17`); scanner accepts WAV and AIFF, AIFF playback not verified |
| DSD, APE, WavPack, WMA | No (grep) [inferred] | Local scanner accepts `.ape` and `.wv` (`local/src/scan.rs:34`), but neither is among the codecs named in `sound/src/decode.rs:17`; playback not verified. No DSD |
| Gapless | Yes, encoder delay and padding, also across offload | Yes, preload and join in the engine |
| Crossfade | 0 to 12 s, keeps albums gapless (`nori/crates/settings/src/settings.rs:909`), plus AutoMix with beat matching | None between tracks [inferred: only DSP-internal crossfades found] |
| ReplayGain | RG 1/2, R128 tags, server fallback gain, measured loudness, limiter behind boosts (`nori/crates/player/src/gain.rs:1`) | RG and provider loudness converted to LUFS (`sonora-core/crates/engine/src/lib.rs:44`) |
| EQ | Graphic 5/10/15/31 with solved gains, parametric, AutoEQ, per-output profiles | Parametric f64 SVF, Equalizer APO import, limiter, per-output profiles |
| Other DSP | Compressor, crossfeed, virtualizer, speed and pitch, silence skip | Spectrum, level meter, signal path display |
| Resampler | Own polyphase Kaiser sinc, at least 100 dB stopband (`nori/crates/player/src/automix/resample.rs:1`) | `ardftsrc` "good" preset (`sonora-core/crates/sound/src/sink.rs:391`) |
| Seek in stream | Range requests; transcodes seek by `timeOffset`, Navidrome only | Second ranged download at the target for FLAC, Ogg, MP3 (`sonora-core/crates/subsonic/src/playback.rs:8`) |

**Vendored forks and why (Nori).** Seven Symphonia crates and opus-rs carry speed and allocation changes documented as bit-for-bit identical (`nori/vendor/*/NORI.md`). Real behaviour fixes: 88.2 and 96 kHz AAC in MP4, and an Ogg seek that never ended with several streams. Also forked: Slint core and Skia renderer (scrolling, partial repaint), mdns-sd (battery), uniffi_bindgen (build time).
**Sonora forks:** Symphonia (fix for the 33-bit side channel of 32-bit stereo FLAC), rodio (Symphonia 0.6, seek fixes), cpal (PulseAudio naming, AVFoundation output), pulseaudio, GPUI, opensubsonic (`sonora/Cargo.toml`, `[patch.crates-io]`).
For Rove: start on unmodified Symphonia and test 32-bit stereo FLAC early.

**Output and bit-perfect, verified per platform:**
| Platform | Nori | Sonora |
|---|---|---|
| Android | AudioTrack; compressed offload to the DSP. **True bit-perfect to USB DACs on Android 14+** through `MIXER_BEHAVIOR_BIT_PERFECT` (`nori/android/core/.../playback/BitPerfect.kt:247`, `:257`), with a reason shown when it cannot (`nori/crates/player/src/dac.rs:14`) | App repo not cloned; core plays through cpal [inferred] |
| Windows | WASAPI **shared** only, through cpal (`nori/crates/output-cpal/src/lib.rs:313-321`). No exclusive mode | **WASAPI exclusive** (`sonora-core/crates/sound/src/output/output_wasapi.rs:1`, `:19`), shared fallback with a reason |
| macOS | CoreAudio shared; asks for the stream's rate | **Hog mode** (`output_hog.rs:1`), optional per-track rate |
| Linux | PipeWire or Pulse through ALSA plugins (`output-cpal/src/sink.rs:1`). No exclusive option found | Pulse or PipeWire, or a direct ALSA `hw` device (`output_alsa.rs`) |
| iOS | AURemoteIO, Float32. Docs say bit-perfect cannot be guaranteed | Not verified |

Caveat on "bit-perfect" for Sonora: its chain works in f32, and its own signal-path model says so when a track carries more bits than that (`sonora-core/crates/logic/src/signal.rs:37`). That honest model of every change made to the samples is worth reimplementing.

Hi-res: Nori opens at the song's own rate where the device allows, resamples otherwise, and offers a rate cap of 48, 96 or 192 kHz (`settings.rs:464`). In bit-perfect mode all processing and transitions switch off (`player/src/policy.rs`).

**Network loss.** Nori: burst loader with a high-water mark, 3 retries with doubling waits (`nori/crates/engine/src/source.rs:841`, `:2182`), stall and read timeouts, whole-song stream cache, and an "offline bridge" that plays downloads until the server returns and then resumes the parked queue (`nori/crates/queue/src/bridge.rs:1`). Sonora: ranged downloads that resume from the first missing byte with growing waits (`sonora-core/crates/sound/src/ranged.rs:5`).

## 4. Database and caching

**Nori** (`nori/crates/db/src/lib.rs:38-82`, `items.rs:18-45`): one `nori.db` for all profiles, WAL, 8 KiB pages.
- `items`: single wide table for songs, albums and artists keyed `(server, kind, id)`, with partial indexes per sort. Has a `music_brainz_id`, `bpm`, `moods`, `genres` and `release_types`, but no label, composer or credits columns.
- `fts`: FTS5, contentless with delete support, diacritics removed, prefix 2 and 3 (`lib.rs:48`), plus a typo-tolerant second pass.
- `plays` (one row per listen: heard ms, duration, completed, skipped, local hour and day), `song_stats` (roll-up with a decayed taste score), `server_plays`.
- `smart_playlists` (JSON rules), `pending` (queued writes), `scrobbles_waiting`, `downloads`, `local_files`, `track_analysis`, `kv`, `cache`.
- Migrations: no `user_version` found; `CREATE IF NOT EXISTS` plus column checks and drop or rebuild steps (`lib.rs:388`, `upgrade.rs`). Workable but hard to audit.
- Corruption handling is unusually thorough: page-level salvage and rebuild (`repair.rs`, `salvage.rs`).
- Limitation: a play row stores the song id only. If a server changes ids, history detaches from metadata [inferred; local files are handled through fingerprints].
- Audio cache: whole songs with a size limit, unused-this-run first, then LRU (`engine/src/store.rs:1`); media3's cache on Android. Artwork: disk and memory tiers with a decode-to-size step (`crates/covers`).

**Sonora** (`sonora-core/crates/storage/src/lib.rs:22`, `cache.rs:9`): `state.sqlite` (plays, favourites, playlists, downloads, scrobble backlog) and `cache.sqlite` (JSON snapshots, local file rows, lyrics).
- **No normalised catalogue and no FTS.** Libraries are JSON snapshots ranked in memory. No `user_version` either. Not a base for local intelligence.
- `plays` denormalises name, artists, album and cover, so history survives a server id change. It has **no heard duration, completion or skip**.
- "Vault": kept tracks sealed with ChaCha20-Poly1305; Subsonic downloads are plain files instead (`sonora-core/crates/music/src/vault.rs:1-40`).

For Rove: Nori's play facts plus Sonora's denormalised identity, plus MBIDs, in a versioned schema.

## 5. Provider abstraction

- **Nori:** `Provider` with about 40 methods, mostly defaulted; reads are a `Read` enum answered with `Raw` or `Page`. Capabilities show up as booleans and a `ProfileRules` record. Groups merge several sources into one library and route each write to the item's source, and can play a local copy of a server song.
- **Sonora:** `MusicProvider` (accounts, sign-in) + `MusicApi` (reads and writes) + `PlaybackFactory`/`Player` (`sonora-core/crates/music/src/lib.rs:204`, `:1016`, `:1150`, `:1498`) + about 30 optional traits in a typed `Features` registry (`features.rs:29`), for example `SmartPlaylists`, `Radio`, `RadioStations`, `TagEditing`. The engine needs only `Fetch` (`engine/src/lib.rs:79`).
- For Rove: Sonora's feature registry shape, with Nori's source-qualified item keys and groups.

**OpenSubsonic coverage:**
| | Nori | Sonora |
|---|---|---|
| Auth | Token+salt, legacy `p=enc:`, **API key** (`nori/crates/net/src/api.rs:44-51`); also custom headers, client certificates, SOCKS5, LAN/WAN address pair | User and password with token only (`sonora-core/crates/subsonic/src/lib.rs`, `sign_in_options`) |
| Salt | Derived from address and user, so fixed per account (`api.rs:77`). Stable cache keys, but the token in URLs is replayable | Stored signature for cover URLs |
| Extension detection | **None in use.** `getOpenSubsonicExtensions` appears only in endpoint tables and a test. Behaviour keys off server type | Yes, asked once per client (`client.rs:855`); uses `formPost` and `playbackReport`; Navidrome features keyed on version |
| Range seek | Yes | Yes |
| Transcode offset | `timeOffset`, only when the server is Navidrome (`nori/crates/core/src/lib.rs:346`) | No use found |
| `getLyricsBySongId` | Yes, `enhanced=true` (`providers/subsonic/reads.rs:41`) | Yes |
| Play queue | `savePlayQueue` and `getPlayQueue`, by song id | No use found |
| `indexBasedQueue` | **No** | **No** |
| Similar and top songs | getSimilarSongs, getSimilarSongs2, getArtistInfo2, getTopSongs | Similar and top songs; no `getArtistInfo` use found |
| `sonicSimilarity`, `getTranscodeDecision` | No | No |
| Library sync | Full index through `search3`, incremental on Navidrome, hourly change check | Snapshot lists |
| Playlists, shares, radio, ratings | All; also folders, scan status, Navidrome play history | Playlists, shares, radio, server smart playlists |

Nori also handles Navidrome's login rate limit across parallel requests (`providers/subsonic/lockout.rs`). Rove will need the same.

## 6. Credential storage

| | Server and account secrets | Verdict |
|---|---|---|
| Nori, all platforms | Password, API key, client certificate password, scrobbler tokens: JSON in the `settings` table of `nori.db` (`nori/crates/settings/src/settings.rs:1822`, `settings_store.rs:155`) | **Plaintext SQLite.** No Android Keystore, iOS Keychain or keyring use found by grep. Android excludes the file from cloud backup and device transfer (`data_extraction_rules.xml`). No restrictive mode set on the desktop DB found [inferred] |
| Sonora desktop | `credentials.json` per account under the data directory (`sonora-core/crates/music/src/credentials.rs:8`, `:95`; Subsonic password field in `subsonic/src/auth.rs:11`) | **Plaintext JSON**, owner-only on Unix, atomic write |
| Sonora download vault key | OS keychain through GPUI, else a 0600 key file (`sonora/crates/state/src/vault.rs:3`) | Good, but it protects downloads, not accounts |
| Sonora phones | Same credential module; vault key in a 0600 file in the app folder (`sonora-core/crates/mobile/src/downloads.rs:685`) | No Keychain or Keystore in the core |

Nori's exported backups are encrypted (argon2, chacha20poly1305) and its device sync is end-to-end sealed [doc]. At-rest secrets are a real gap in both.

## 7. UI and design system

**Nori information architecture.** Home (Recent, Newest, Top songs, New releases, Playlists, Random, Starred, Frequent, plus "For you" mixes), Library (Albums, Favourites, Artists, Songs, Playlists with Smart inside, Genres, Decades, Folders, Radio, History, Downloads: `settings.rs:566`), Search, Settings (`settings_pages.rs:53`). Detail pages, full player with lyrics, devices and queue panels, equalizer, stats, jams, pairing, plugins.
**Design language "Nori Seasons"** (`nori/docs/developers/design.md`): paper-like surfaces, five colour roles (page, surface, ink, accent, on), four seasons, four appearance modes, Literata titles with Inter body, hairlines instead of shadows, floating nav and player pills, a square 好 seal for favourite. Tokens are per client (`Theme.kt`, `Design.kt`, `app.slint`, `app.css`); season colours are shared in `crates/look/src/theme.rs`. Rove should take principles (roles, alignment rules, "nothing moves under you") and none of the marks: the seal, seasons, kanji and name are Nori's identity.
**Component organisation:** Compose screens are split sensibly. Desktop is not: `app.slint` is 23,217 lines and `desktop/src/app.rs` 23,277.
**Sonora:** GPUI crates `ui` (tokens via `cx.theme()` and `theme.metrics`, a width ladder) and `views` (screens, shells, chrome). Familiar streaming-app layout, four icon packs, themes. Better modularised than Nori's desktop.

## 8. Intelligence: server or local?

| Feature | Nori | Sonora |
|---|---|---|
| Rule playlists | **Local.** Nested all/any to 8 levels, 22 fields, 13 operators, sort, seeded random, count and duration limits, compiled to SQL over `items` + `song_stats` (`smart.rs:73-120`, `:638`) | **Server only.** Navidrome 0.64+ evaluates (`sonora-core/crates/music/src/smart.rs:1`, `subsonic/src/client.rs:74`) |
| Presets | Most played, recently played, recently added, never played, top rated, **forgotten favourites** (starred, not heard for 180 days), long tracks (`smart.rs:704-722`) | None |
| Listening history | **Local**: heard time, skip under 30 s and 30%, complete at 90% (`history.rs:1-9`). Optional import of Navidrome's dated plays | Local list of plays, merged with provider history |
| Stats | **Local** (or server history): plays, skips, time, top songs/artists/albums/genres, by hour and weekday, streaks; week, month, year, all time (`model.rs:1247`, `browse.rs:1476`) | None found |
| Taste model | **Local**, 30-day half-life, stars and ratings added (`history.rs`) | None |
| Mixes | **Local** draw: Quick picks, Listen again, Rewind (3+ plays, silent 90 days), Top, Discover (`mixes.rs:336-365`, `board.rs:66`) | Home shelves; "Quick picks" is recent items plus provider picks or a library mix |
| Discover | Local draw; neighbour artists learned weekly **from the server and ListenBrainz** (`core/src/discover.rs:1`) | Provider home and new releases |
| Song and artist radio, autoplay | **Hybrid.** Asks server similarity and ListenBrainz Labs, then draws from the index; falls back to same genre, artist and decade (`core/src/similar.rs:1-30`, `mixes.rs:576`) | **Provider only** (`logic/src/station.rs:1`), with a blend of several seeds |
| Decades | Browsing by decade, local. **No generated decade mix**; a rule on `year` gives one by hand | Not found |
| Never-completed albums | **Not present.** Only per-song `completed` exists | Not present, and its data cannot support it |
| Audio similarity | None. AutoMix analysis stores bpm, key and loudness per song but nothing uses it for recommendations [inferred] | None |

Limits of Nori's rules, and so Rove's openings:
- Songs only. No album or artist rules, no "in playlist X", no set operations.
- Not exposed as rules although stored: `bpm`, moods, comment, grouping, compilation, release type, original release date, MBID.
- Not stored, so impossible: label, composer, country, artist type, tags from outside the server, play counts within a window.
- History is per device: plays are kept locally, and no play-history merge was found in `crates/sync` [inferred].
- Provider and plugin tracks are never recorded in history or the index (`history.rs:9`).
- No explanation of why a song was picked. No weekly archive of past mixes found.

## 9. Metadata services

| Service | Nori | Sonora |
|---|---|---|
| MusicBrainz | No client. Uses MBIDs already in tags, and links out | Search used only to add MBIDs to scrobbles, 1 request per second (`scrobble/src/musicbrainz.rs:16`) |
| ListenBrainz | Scrobble; Labs similarity (on by default, `settings.rs:934`) | Scrobble |
| Last.fm, Libre.fm | Scrobble; user supplies an API key (`core/src/scrobblers.rs`) | Scrobble |
| Maloja, teal.fm | Maloja through a ListenBrainz URL | Both |
| Cover Art Archive | No | Only to find a public cover for Discord presence (`artwork/src/lib.rs:25`) |
| AcoustID, Chromaprint | No. Its local fingerprint tracks moved files only | No |
| Lyrics | Server, LRCLIB, Unison, NetEase, KuGou, Binimum, BetterLyrics, PaxSenix, LyricsPlus, YouTube Music; on-device word alignment | Provider, LRCLIB, Unison, lrc.red, NetEase, Kugou, Genius; romanisation |
| Tag editing | None found | Yes, local files |

Several lyrics sources are unofficial endpoints. LRCLIB is the clean default.

## 10. Tests, CI, packaging

- **Nori:** virtual-clock pipeline tests, no-allocation tests, performance tests, emulator end-to-end scripts, CI selecting affected crates. Ships APK per ABI, F-Droid recipe, Windows installer and zip, dmg, deb, AppImage, Flatpak, tarball, Nix, Docker web image. No rpm, AUR or Snap found in the repo.
- **IPA:** `tools/iphone.sh ipa` builds an ad hoc signed `.ipa`, including on **Linux in Docker**, plus an AltStore source (`nori/tools/iphone.sh:5-8`, `:21`). Strong reference for Rove's iOS pipeline. App Store distribution is not attempted.
- **Sonora:** unit tests, accessibility tree tests (`sonora/crates/ui/tests/a11y_tree.rs`), x86-64 and ARM64 for three systems, notarised dmg, Homebrew, WinGet, AUR, Flatpak, Snap, AppImage, Nix. Core publishes prebuilt mobile binaries by commit (`mobile.yml`).

## 11. Feature matrix

Classification uses exactly the five labels asked for. "Reuse directly" is limited to third-party permissive or MPL components, since both repos are copyleft; see LICENSE_FACTS.md. Classification of copyleft code as "Adapt" assumes Rove picks a compatible licence.

| Feature | Nori | Sonora | Gap for Rove | Classification | Note |
|---|---|---|---|---|---|
| FLAC, MP3, AAC-LC, ALAC, Vorbis, PCM | Yes | Yes | None | Reuse directly where legally permissible | Upstream Symphonia, MPL-2.0 |
| Opus | Yes | Yes | None | Reuse directly where legally permissible | opus-rs (BSD) or libopus |
| HE-AAC | Platform decoder | rusty_aac | Desktop and iOS choice | Investigate further | Prefer platform decoders |
| DSD, APE, WavPack | No | Not DSD; others not verified | Open in both | Not required | FLAC is the priority |
| Gapless | Yes | Yes | None | Reimplement independently | Test against virtual output |
| Crossfade | Yes, plus AutoMix | No | Simple crossfade only | Reimplement independently | AutoMix is out of scope |
| Queue (undo, sources, persistence) | Yes | Yes | None | Adapt with attribution | Nori: identify entries by index, not id |
| EQ | Graphic, parametric, AutoEQ | Parametric, APO import | None | Reimplement independently | Standard filter maths |
| Output device selection | Yes, per-output profiles | Yes | None | Adapt with attribution | |
| Exclusive or bit-perfect | Android 14+ USB only | Windows, macOS, Linux | All four in one app | Adapt with attribution | Sonora `output_*` and Nori `dac.rs` as models |
| Subsonic and OpenSubsonic | Broad | Good | Extension negotiation, index queue | Reimplement independently | Main provider, own the contract |
| Multi-server | Profiles and merged groups | Several accounts | None | Adapt with attribution | Source-qualified keys from day one |
| Downloads and offline | Yes | Yes | None | Reimplement independently | |
| Smart playlists | Local | Server | Album rules, richer fields | Reimplement independently | Not unique; extend it |
| Stats | Local | No | Windowed trends, merge across devices | Reimplement independently | |
| Forgotten tracks | Yes (preset and Rewind) | No | Explanations, tuning | Reimplement independently | |
| Decade mixes | Browse only | No | Generated mixes | Reimplement independently | True gap |
| Never-completed albums | No | No | Whole feature | Reimplement independently | True gap; needs album completion facts |
| Similar artist | Server + ListenBrainz | Provider | Offline similarity | Investigate further | Labs API is experimental |
| Metadata enrichment | No | No | Whole feature | Reimplement independently | Largest gap |
| Scrobbling | LB, Last.fm, Libre.fm | Five services | None | Reimplement independently | Persist an offline queue |
| Lyrics | Excellent | Excellent | None | Reimplement independently | Server + LRCLIB first |
| Spotify | Playlist import only | Playback | Playback | Not required | Import is Investigate later |
| Apple Music | No | Proof of concept | Playback | Not required | Needs a CDM on desktop |
| YouTube Music | Plugin, separate repo | Yes | Playback | Not required | Unofficial API |
| Deezer | No | Yes | Playback | Not required | Client-side decryption |
| JioSaavn | No | No | Everything | Not required | No official public API known; not verified |
| Tidal | No | Yes | Playback | Not required | Client identities of official apps |
| SoundCloud | Plugin, separate repo | Yes | Playback | Not required | Web client identity |
| Jellyfin | No | Yes | Provider | Reimplement independently | Second provider after Subsonic; official API |
| Plex | No | Yes | Provider | Investigate further | |
| Android Auto | Yes, plus Automotive | App repo not seen | None | Adapt with attribution | media3 `MediaLibraryService` |
| Tray | Yes | Yes | None | Reimplement independently | |
| MPRIS | Yes (zbus) | Yes (`mpris-server`) | None | Reuse directly where legally permissible | Use the crate |
| Media keys, SMTC, Now Playing | Yes | Yes (`souvlaki`) | None | Reuse directly where legally permissible | Use the crate |
| Auto-update | GitHub check, verified packages | Self-update | None | Reimplement independently | Off in store and distro builds |
| .deb | Yes | Not found | None | Adapt with attribution | |
| .rpm | Not found | Not found | Open in both | Reimplement independently | |
| AppImage | Yes | Yes | None | Adapt with attribution | |
| Flatpak | Yes | Yes | None | Adapt with attribution | |
| Snap | Not found | Yes | Low value | Not required | |
| AUR | Not found | Yes | Cheap | Adapt with attribution | |
| Nix | Yes | Yes | Optional | Not required | |
| iOS background audio | Built, simulator only | App repo not seen | Proof on a real device | Adapt with attribution | First iOS spike |
| Accessibility | Labels exist; weak on desktop | Enforced and tested | Desktop Slint | Reimplement independently | See risks |
| i18n | 5 languages | 21 languages | None | Reimplement independently | Core returns enums, clients word them |

## 12. Genuine gaps neither fills, ranked

1. **Metadata enrichment**: resolve tracks to MusicBrainz, fill labels, credits, original dates, release groups and artwork, keep provenance per field, stay reversible. AcoustID for untagged local files.
2. **Album-level listening intelligence**: never-completed albums, album rules, resume an album, rules that count plays within a time window.
3. **Secrets in the platform keystore** on every platform.
4. **Unified exclusive output**: Android bit-perfect plus Windows, macOS and Linux exclusive, with an honest signal path.
5. **Extension-driven OpenSubsonic client**: `indexBasedQueue`, `transcodeOffset`, newer extensions such as `sonicSimilarity` when the server offers them.
6. **History that follows the listener**: merge plays across devices and survive server id changes through MBIDs.
7. **Explained and archived mixes**, including decade and era mixes.
8. **An iOS client proven on hardware.**
9. **Offline similarity** from local features. Valuable but costly; do it last.

## 13. Weaknesses and risks to avoid

**Nori**
- Scope: jams, E2E sync, plugins, AutoMix networks, DLNA and Chromecast, a payments service. A small team cannot follow this. Rove should cut hard.
- Monolith files (`app.slint`, `app.rs`, `remote.rs` near 10k lines).
- About 190k lines of vendored forks. The Slint, Symphonia and UniFFI forks each need rebasing on every upgrade.
- Three FFI styles, and headers "in sync by hand" (`iphone.md`).
- Plaintext secrets. Fixed salt. Server behaviour keyed to a server name.
- No schema version number.
- Desktop screen readers: `accessible-*` properties exist in `app.slint`, but the custom winit platform (`desktop/src/compositor.rs`) shows no AccessKit wiring in Nori's own crates, so they probably never reach a screen reader [inferred, not tested].

**Sonora**
- Core value rests on unofficial streaming integrations that break without notice and carry legal exposure.
- No local catalogue, no FTS, no completion facts.
- Six or more git-pinned forks, and the patch table must be copied by hand between two repos (`sonora/Cargo.toml` comment).
- Third-party module download and a CDM host process in the trust boundary.
- 0.x with frequent internal change.

**Both**
- Bus factor of about two. Treat both as references, not dependencies.
- Copyleft: any adapted code decides Rove's licence, including on iOS. See LICENSE_FACTS.md.

**Reuse caveats found during the architecture review**
- Nori's `player` crate is about 83k lines with tests, and its `engine.rs` imports the AutoMix analyser, mixer and resampler directly. Its structure is a good model, but it is not a crate Rove could adopt whole.
- Sonora's WASAPI exclusive output reads from a `rodio` mixer and opens stereo only, so adapting it means replacing its source and adding other channel layouts.

## 14. Not verified

- Contents of `nori-plugins`, `sonora-ios`, `sonora-android`, `spotiffi`, `ytmusic-rs` (not cloned).
- Any runtime behaviour, audio quality, performance or accessibility claim. No code was run.
- Nori HE-AAC on desktop and iPhone; Sonora AIFF; Sonora audio backend on phones.
- Whether desktop database files in Nori inherit safe permissions from their folder.
- Server-side behaviour (Navidrome versions, extension support) is as the repos state it.
