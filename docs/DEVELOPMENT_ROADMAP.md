# Rove development roadmap

Status: **Accepted 2026-12-29**. The ten phases and their order are the owner's and are not changed. Decision numbers (TD) refer to TECHNICAL_DECISIONS.md. Complexity is relative: S, M, L, XL. There are no calendar estimates.

## Rules for every phase
- At most **three agents implement at once**. The wave tables show who. Reviewing does not count as implementing.
- A phase ends when every exit test passes on the main branch, handoff reports are filed, PROJECT_STATUS.md is current, and the owner accepts it. The next phase does not start before that.
- Always required: CI green, no file above the size limit, no new `cargo-deny` finding, no secret in logs, documentation changed with the code.
- **Spikes** are throwaway work inside a phase, with one question, a fixed scope and a written answer. Spike code is not merged. If the question is still open at the end of its scope, that is the answer.

| Agent | Role |
|---|---|
| 1 | Architect and analyst |
| 2 | Audio |
| 3 | UI and UX |
| 4 | Providers and intelligence |
| 5 | Platform and QA |

| Spike | Phase | Question | Agent |
|---|---|---|---|
| S1 | 1 | Is stock UniFFI fast enough for 200-row pages and events, in Kotlin and Swift? | 5 |
| S2 | 1 | Does stock Slint work with NVDA, VoiceOver and Orca, and scroll 20,000 rows smoothly? | 3 |
| S3 | 2 | Does stock Symphonia decode every FLAC shape exactly, 32-bit stereo included, and does `opus-rs` pass the official vectors? | 2 |
| S4 | 2 | On Android, how do `AudioTrack` and AAudio compare in dropouts, screen-off battery use and route changes? | 2 |
| S5 | 2 | Which files from Nori or Sonora are worth importing, compared with writing them? Report only, no import. | 2 |
| S6 | 3 | On a real iPhone, does a sideloaded build keep playing in the background and keep its Keychain entry? | 5 |
| S7 | 5 | Do local similarity picks look right on the owner's real library? | 4 |

S1, S4 and S6 bring phone evidence forward. They do not start the Android or iOS product work early.

## Phase 0: Repository intelligence. Complexity S
**Why S:** reading and writing only. **Depends on:** nothing.
**Deliverables:** the three research files and the six proposal documents.
**Exit tests:** the owner has answered the open decisions in PROJECT_STATUS.md; approved records are marked Accepted; the schema runs in SQLite.

## Phase 1: Foundation. Complexity L
**Why L:** little visible result, but every interface and five build targets are set here.
**Depends on:** owner approval of TD-001, TD-002, TD-004, TD-006, TD-012 and TD-013.

| Agent | Tasks |
|---|---|
| 1 | Workspace, `rove-types`, `rove-provider`, `rove-db` with migration 0001, `rove-app` skeleton, `rove-ffi` skeleton, `deps.toml` |
| 5 | CI for Linux, Windows, macOS, Android and iOS builds; `cargo-deny`; `rove-platform` and keystore implementations; iOS simulator shell; `rove-testkit` with fake provider, virtual clock and dependency test; S1 |
| 4 | `rove-net`: TLS policy, retry, rate limits, redaction |
| 3 | Token file and generator, desktop and Android app shells, original direction for look and icon, S2 |

**Waves:** (1, 5) then (1, 4, 3) then (5 S1, 3 S2, 1).
**Exit tests:**
- [ ] All crates build and foundation tests pass on the five targets. Desktop and Android shells start and show a value from the core. An iOS simulator shell does the same.
- [ ] The dependency test fails when a forbidden edge is added on purpose.
- [ ] Migration 0001 applies, rolls back on an injected fault, and refuses a newer version.
- [ ] A canary secret does not appear in logs, errors or the database.
- [ ] A keystore round trip works on Windows, macOS, Linux and an Android emulator.
- [ ] S1 and S2 have written answers, and the owner has accepted them.

## Phase 2: First player. Complexity XL
**Why XL:** real-time audio, gapless joins, seeking and device changes are the hardest code in the core.
**Depends on:** Phase 1, and S3 early.

| Agent | Tasks |
|---|---|
| 2 | `rove-audio` (decode, gapless, resampling, volume, queue order with repeat and shuffle, signal path), `rove-engine`, shared output on three desktop systems, S3, S4, S5 |
| 4 | `rove-local`: scan, tags, watch. `rove-library`: identity matching and catalogue writes. `rove-intel` recorder: play facts from the first play, so Phase 5 has data |
| 3 | Desktop screens in basic form: Library, Albums, Artists, Songs, Now Playing, Queue |
| 1 | Player commands and events in `rove-app`, paging, queue persistence |
| 5 | Virtual device tests, fixture files, long-run test |

**Waves:** (2, 4, 1) then (2, 3, 5).
**Exit tests:**
- [ ] The owner's own FLAC files play on Windows, macOS and Linux.
- [ ] Decoded output matches the FLAC MD5 for 16, 24 and 32 bits, 44.1 to 192 kHz, mono, stereo and 5.1. Any exception is listed with its upstream issue.
- [ ] A continuous signal split into two FLAC files joins with zero added, lost or changed samples.
- [ ] FLAC seeks land on the exact sample. Other codecs stay within their stated tolerance.
- [ ] Four hours of playback with zero underruns and no memory growth. Unplugging a device pauses and recovers.
- [ ] Closing and reopening restores queue, track and position.
- [ ] MP3, AAC-LC, ALAC, WAV, Vorbis and Opus samples play.
- [ ] A 20,000-file library scans, lists and scrolls within budget, or the miss is recorded.
- [ ] S3, S4 and S5 are reported. The owner decides whether any import may happen.

## Phase 3: Navidrome and OpenSubsonic. Complexity XL
**Why XL:** sync, offline, pending writes and streaming recovery interact, and Android becomes a real player here.
**Depends on:** Phase 2.

| Agent | Tasks |
|---|---|
| 4 | `rove-subsonic` (auth, extension probe, multiple servers, search, artwork, lyrics, favourites, ratings, playlists, streaming), sync, downloads, offline, pending writes, server play reports |
| 2 | Ranged source, stream cache, network loss, transcode seek by extension, ReplayGain, Android `AudioTrack` sink |
| 5 | Android playback service: media session, notification, audio focus. Navidrome container tests, S6 |
| 3 | Server management, sign-in, connection states, Search on desktop. Android basic library, Now Playing and Queue |
| 1 | Offline policy in `rove-app`, review of contract changes |

**Waves:** (4, 2, 1) then (4, 5, 3) then (2, 5, 3).
**Exit tests:**
- [ ] The owner uses desktop and Android with their real Navidrome for normal listening and accepts it.
- [ ] Two servers and local files work side by side. Stopping one server does not affect the others or playback from them.
- [ ] A 20,000-track library syncs; a second sync fetches only changes or reports why it cannot.
- [ ] A 30-second network loss does not stop a buffered song, and playback resumes at the same position.
- [ ] Favourites and playlist edits made offline arrive once after reconnecting.
- [ ] A server without `getOpenSubsonicExtensions` still browses and plays.
- [ ] Wrong passwords never cause a retry storm. No credential appears in logs or files.
- [ ] Downloaded albums play in flight mode on both platforms.
- [ ] Android plays with the screen off for two hours and survives calls and headset removal.
- [ ] S6 has a written answer.

## Phase 4: UI completion. Complexity XL
**Why XL:** 19 screens on two toolkits, each with loading, empty, error and offline states.
**Depends on:** Phase 3. S2 accepted.

| Agent | Tasks |
|---|---|
| 3 | All 19 screens on desktop and Android, themes, accent colours, keyboard and touch |
| 1 | Screen models and paging for each screen, settings model |
| 2 | Crossfade, EQ, device selection and signal-path data |
| 4 | LRCLIB lyrics and artwork fallback in `rove-metadata`, basic counts for Statistics |
| 5 | Screenshot tests, accessibility checks, tray, media keys, MPRIS |

**Waves:** (3, 1, 4) then (3, 1, 2) then (3, 5).
**The 19 screens:** Home, Library, Albums, Artists, Songs, Genres, Playlists, Favorites, Recently played, Recently added, Search, Now Playing, Queue, Lyrics, Statistics, Discovery, Server management, Streaming provider management, Settings. Statistics and Discovery show simple data here and are completed in Phase 5.
**Exit tests:**
- [ ] Each screen is present on both platforms with its loading, empty, error and offline state, in light and dark.
- [ ] Desktop is usable by keyboard alone. TalkBack and the desktop screen readers complete a scripted find, play and queue task, except for gaps accepted after S2.
- [ ] Text contrast is at least 4.5 to 1 with every accent colour. Layouts hold at 200% text size.
- [ ] No display text comes from the core. No secret or private address appears in screenshots.
- [ ] The owner confirms the design is original and approves it.

## Phase 5: Local intelligence. Complexity L
**Why L:** the logic is pure and testable, but quality is a matter of judgement.
**Depends on:** play facts since Phase 2, identities since Phase 3.

| Agent | Tasks |
|---|---|
| 4 | `rove-intel`: stats, genre and category normalisation, moods from tags, rule compiler, incremental refresh, generators, similarity, explanations, S7. `rove-metadata`: MusicBrainz resolution, ListenBrainz and Last.fm delivery |
| 3 | Rule editor, Statistics, Discovery, reasons shown on picks |
| 1 | Views and events, review of the schema |
| 5 | Synthetic histories, rebuild checks |

**Waves:** (4, 1) then (4, 3, 5).
**Exit tests:**
- [ ] Most and least played, forgotten, decades, unfinished albums, similar tracks and artists, artist radio and discovery work with the network off.
- [ ] A smart playlist changes by itself after a play, a favourite, a sync and a day change.
- [ ] Rules match a slow reference implementation over generated libraries. Rollups equal a rebuild from raw plays.
- [ ] Every generated pick has a reason. A new user sees honest starting content.
- [ ] Refresh meets the budget at 100,000 tracks and 500,000 plays, or the miss is recorded for Phase 8.
- [ ] Metadata keeps its origin and can be removed. Rate limits hold in a test. Playback is unaffected when every metadata service fails.
- [ ] Scrobbles made offline arrive once, with their original times.

## Phase 6: Additional providers. Complexity M
**Why M:** one well-documented provider, if the contract is right.
**Depends on:** a stable contract after Phase 3.

| Agent | Tasks |
|---|---|
| 4 | `rove-jellyfin`, written study of Plex, optional playlist import by link |
| 1 | Contract corrections found by the second provider |
| 3 | Streaming provider management with honest limits |
| 5 | Contract suite against a Jellyfin container |

**Waves:** (4, 1, 5) then (4, 3).
**Exit tests:**
- [ ] Jellyfin passes the same contract suite as OpenSubsonic, and `rove-engine` and `rove-intel` needed no change.
- [ ] Making a provider panic, hang or return garbage leaves Navidrome and local playback working.
- [ ] No provider uses an unofficial client identity or bypasses protection.

## Phase 7: Platform expansion. Complexity XL
**Why XL:** a whole iOS client, plus device-specific output work. Android and desktop must pass their tests first.
**Depends on:** Phases 4 and 5. S6 result.

| Agent | Tasks |
|---|---|
| 5 | Android Auto, battery work, Flatpak, AppImage, deb and rpm trials, iOS session, background audio, Keychain, IPA build |
| 2 | WASAPI exclusive, hog mode, ALSA `hw`, Android 14 USB bit-perfect, iOS render path |
| 3 | SwiftUI client, tablet and wide layouts |
| 1 | Swift side of the FFI, import reviews |

**Waves:** (2, 5, 3) for Android and desktop, then (3, 5, 1) for iOS, with 2 replacing 1 for the render path.
**Exit tests:**
- [ ] Android and desktop pass the full Phase 3 and 4 tests again, **before** iOS screens beyond the player begin.
- [ ] Exclusive output works on one real device each for Windows, macOS, Linux and Android. The bit-perfect label appears only when confirmed, checked with a digital loopback where hardware allows.
- [ ] Android Auto browses and plays in Google's desktop head unit.
- [ ] MPRIS, media keys and the tray work on GNOME and KDE, and the native equivalents on Windows and macOS.
- [ ] iOS plays from Navidrome in the background for two hours on a real iPhone, and handles a call and a route change.
- [ ] A written result says whether each Linux format is supported in v1.

## Phase 8: Optimisation. Complexity M
**Why M:** bounded by measurement. Grows to L if a budget misses because of design.
**Depends on:** Phase 7, and measurements collected since Phase 2.

| Agent | Tasks |
|---|---|
| 5 | Benchmark suite on reference devices, before and after reports |
| 2 | Decode, buffer and battery work |
| 4 | Sync, search and rule queries |
| 3 | Scrolling, start time, artwork memory |

**Waves:** (5, 2, 4) then (5, 3).
**Exit tests:**
- [ ] Every budget in ARCHITECTURE.md section 12 is met, or the owner accepts the measured value.
- [ ] Each optimisation has a before and after number. Ones without a gain are removed.
- [ ] No audio or contract test was weakened.

## Phase 9: Release. Complexity L
**Why L:** five packaging systems, signing, updates and legal duties.
**Depends on:** all earlier phases, and the lawyer's answers from LICENSING.md section 8.

| Agent | Tasks |
|---|---|
| 5 | Signed APK, Windows installer, macOS app, Linux packages accepted in Phase 7, unsigned IPA, checksums, reproducible steps |
| 1 | Licence notices, source offer, release checklist, security policy |
| 3 | Store and site images, first-run experience, help text |

**Waves:** (5, 1, 3).
**Exit tests:**
- [ ] Each package installs, runs, updates and uninstalls on a clean system. The IPA installs through a sideloading tool.
- [ ] A user database from every earlier test release migrates with no lost plays or playlists.
- [ ] The third-party notice matches the shipped dependencies, and the source of the exact version is public.
- [ ] No open defect that loses data, leaks a secret or stops playback.

## Risk register
Ranked by likelihood and impact together.

| # | Risk | Likelihood | Impact | Mitigation | Earliest sign |
|---|---|---|---|---|---|
| 1 | Scope is too large: three UIs, five systems, a new engine | High | High | Priority order decides; phases cannot overlap; exclusions in ARCHITECTURE.md section 1; iOS last | Phase 1 |
| 2 | Rove ends up a weaker copy of Nori | High | High | Judge each phase against the six points in ARCHITECTURE.md section 1; the owner confirms TD-001 knowingly | Phase 0 |
| 3 | Slint fails on accessibility or large lists without a fork | Medium | High | S2; stock backend; owner decision before Phase 4 | Phase 1 |
| 4 | Audio defects on real devices that CI cannot see | High | Medium | Virtual device tests, a device checklist, few outputs at first | Phase 2 |
| 5 | No access to test hardware: iPhone, Mac, DACs, Android phones | Medium | High | Owner confirms devices now; untested features are labelled or cut | Phase 2 |
| 6 | Copied code decides the licence by accident | Medium | High | Import gate, provenance records, owner approval | Phase 2 |
| 7 | Identity matching merges different recordings | Medium | High | MBID first, duration check, recorded and undoable merges, generated tests | Phase 2 |
| 8 | Android battery use without DSP offload | Medium | Medium | S4, large buffers, budget; ExoPlayer as fallback | Phase 2 |
| 9 | iOS background audio or Keychain fails when sideloaded | Medium | Medium | S6 on a real device | Phase 3 |
| 10 | OpenSubsonic servers behave differently from the specification | High | Medium | Probe, recorded responses, real server tests, no version checks | Phase 3 |
| 11 | Agents drift apart on interfaces | Medium | Medium | One owner per shared file, dependency test, contract suite | Phase 1 |
| 12 | Recommendations feel poor with little history | High | Low | Honest starting content, count import, reasons, S7 | Phase 5 |
| 13 | A key dependency stalls or breaks | Medium | Medium | Thin wrappers, pinned versions, no forks without a record | Phase 1 |
| 14 | Signing and notarisation cost or accounts are missing | Medium | Medium | Owner decides early; unsigned builds with clear instructions | Phase 7 |
