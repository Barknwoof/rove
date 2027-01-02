# Rove project status

Updated 2027-01-02. **Current phase: 3, Navidrome and OpenSubsonic.** Phases 0 and 1 are complete apart from the open test
below. Phase 2 is complete apart from spike S4 and the tests on real hardware.

## Active agents
Cap: three implementing at once. See MODULE_OWNERSHIP.md.

| Wave | Agents | State |
|---|---|---|
| 1 | 1 Architect, 5 Platform and QA | Done: types, provider contract, database, platform traits, desktop keystore, CI |
| 2 | 1 Architect, 4 Providers, 3 UI | Done: networking, app layer, FFI, tokens, desktop and Android shells |
| 3 | 5 Platform and QA, 3 UI | Done: test kit, iOS shell, phone keystores, desktop connected to the core. S2: conditional, see spikes/S2-slint.md |

## Settled by the owner
- Go-ahead for the recommended proposal: new codebase, shared Rust core, native clients (TD-001 to TD-022).
- An App Store release stays possible: no code from Nori or Sonora and no GPL family dependency (TD-001, TD-003).
- Public repository, `AGENTS.md` as the policy for every agent.
- Test devices for every target platform are available.

## Still open for the owner
| Decision | Recommendation | Needed by |
|---|---|---|
| Rove's own licence (TD-002), skipped for now | MIT OR Apache-2.0 | Before others contribute or a public release |
| Trademark check on the name "Rove" | Check before a public release | Phase 9 |

## Phase 1 exit tests
Run on 2026-12-29 at commit 79bd78d, where all 12 CI jobs passed. Five are met, one is open.

| Exit test | State | Evidence |
|---|---|---|
| Builds and foundation tests on five targets; shells show a value from the core | Open: the desktop app has not been started on Windows | CI; the Android and iOS shell tests; screenshots of the Linux desktop app; on macOS a release build of bb5967c opened its window with 20,000 tracks (window list only, contents not checked) |
| The dependency test fails on a forbidden edge | Met | Added rove-net to rove-db on purpose: `dependency_rules` failed, then the edit was undone |
| Migration 0001 applies, rolls back, refuses a newer version | Met | `rove-db` tests |
| No canary secret in logs, errors or database | Met | `rove-app`, `rove-ffi`, `rove-net` tests |
| Keystore round trip on Windows, macOS, Linux, Android emulator | Met | CI keystore jobs and the Android 14 and Android 8 emulator steps |
| S1 and S2 answered and accepted by the owner | Met, with accessibility deferred | S1 accepted, to be measured again on real phones. S2: Slint stays for now; screen reader part deferred by the owner, untested (Orca reports wrong list sizes, NVDA and VoiceOver not run) |

## Phase 3 so far
Started on 2027-01-02. To try it: `cargo run --release -p rove-desktop`, then Servers.

| Part | State |
|---|---|
| `rove-subsonic`: sign-in by password or API key, extensions, reading the library, artwork, streams | Done. Passes the contract suite against a small server in the tests, and against a real Navidrome 0.66.0 each night and when the crate changes (`tools/navidrome/test.sh`) |
| `rove-library`: sync into the database. `rove-app`: adding a server, keeping its login in the secret store | Done, tested against a provider and a small server in the tests. A run that is cut off goes on where it was |
| Playing the stored files of a server | Done, tested against a virtual device and small servers in the tests. Tracks join without a gap, a seek fetches only what is missing, and a break in the network holds the place. If the server cannot be reached at all, playback pauses there instead of skipping on |
| Desktop: the Servers screen adds, reads and removes servers. Each is asked for news at every start | Done, tested. Seen in a Linux window on a virtual display with a real Navidrome 0.66.0 |
| `rove-subsonic`: search, favourites, ratings, play reports | Done. Passes the contract suite like the rest. So far only favourites are used |
| Favourites: stored at once, and told to the server when it can be reached, also after a restart. Desktop: a heart on each song and in the player bar, and the Favourites list | Done for songs, tested. Albums and artists can be favourites in the core, but have no button |
| Desktop: Search finds artists, albums and songs while typing, also those of a server that is away | Done, tested. It looks in the local copy, not on the server |
| Covers from a server, in the lists and the player bar. Up to 256 MB stay in the cache folder, for 30 days at most | Done, tested. Covers inside local files are not shown yet |
| Playlists from a server: shown and played in the desktop app, and read again only when they changed | Done, tested, also with a real Navidrome |
| Changing playlists: adding songs (plus or P key), taking them out (cross or Delete key), making, renaming and deleting. The server is told first, so it has to be reachable | Done, tested, also with a real Navidrome. The order of songs cannot be changed yet |
| Play counts on a server: half a song or four minutes count, a play waits while the server is away, and it can be turned off | Done, tested, also with a real Navidrome |
| Showing "now playing" on a server | The server part is done. The app does not use it yet |
| Opening an album or an artist in the desktop app | Done, tested, also with a real Navidrome |
| Lyrics from a server: they follow the song, and a click on a line goes there | Done, tested, also with a real Navidrome. They are not kept for offline, and only servers with the `songLyrics` extension are asked. Lyrics in local files and from LRCLIB are not shown yet |
| Server queue | Not started |
| Downloads, offline, stream cache | Started. The core keeps songs, albums and playlists of a server as files (the originals, one at a time), goes on after a break, and plays them without the server. No buttons for it yet. Stream cache and playlist edits made offline: not started |

Known gaps of `rove-subsonic`:
- The API has no list of changes, so every read of the library is a full one. 3,000 tracks took 0.3 s on one machine.
  A start reads nothing if the server has not scanned its folders since the last read, which is at most a day old.
  Until then, stars, ratings and play counts from other apps do not show up, unless "Read again" is pressed. Servers that
  do not report `lastScan`, which is an addition of Navidrome, are read in full at every start.
- A server that refuses the salted sign-in (error 41, for example with LDAP) is reported as unsupported. Rove does not
  fall back to sending the password itself.
- Up to 32 MB of a track are read ahead and kept in memory, for two tracks at most. Nothing is kept on disk yet. Going
  back further than 4 MB fetches again, and after a seek the next track is fetched anew.
- Formats that Rove cannot decode are passed over. Asking the server to convert them is not built yet.
- Plain Subsonic servers are only tested with the server in the tests, not with a real one. API keys likewise.

## Phase 4 so far
Started on 2027-01-02, beside the end of phase 3, by the owner's wish to work in parallel.

| Part | State |
|---|---|
| Desktop: player bar with icons, mute, and the signal path as a tooltip; sidebar of icons in a narrow window | Done, tested. Seen in a Linux window at 720, 1120 and 1400 px, light and dark |
| Desktop: Home with shelves of new albums, favourites and playlists | Done, tested with a server in the tests, and seen with a real Navidrome |
| The other screens | Not started |

## Phase 2 so far
Started on 2026-12-29. Screen reader checks do not hold it up (owner's decision).

| Part | State |
|---|---|
| FLAC decoding and seeking, spike S3 (FLAC half) | Merged |
| Gapless joins, play queue with repeat and shuffle | Done, tested |
| Playback engine and desktop output (shared mode, default device) | Done, tested against a virtual device; on Linux the output was captured from an ALSA file device and matches the file. **Not heard on real hardware** |
| Resampling when the device refuses a rate or the next track has another, dither to 16 bits, volume | Done, tested on a virtual device |
| Opus (libopus, spike S3) | Done, tested on a half-second sample. Building now needs CMake |
| MP3, AAC-LC, ALAC, WAV and Vorbis | Done, tested on half-second samples. Known gap: the silence an AAC encoder adds is not cut, so AAC albums do not join without a gap |
| Reading a music folder (music files and their tags) | Done, tested on small sample files. Read again at each start of the desktop app |
| Queue and place in the track kept between runs, paused on return | Done, tested against a virtual device |
| Desktop: add a folder, play from Songs or Albums, playback bar with seek and volume | Done, tested against a virtual device; seen once in a Linux window on a virtual display. The folder dialog itself has not been opened |
| Choosing the sound device; signal path under the playback bar | Done, tested against a virtual device. Shared mode only. Switching between real devices is **untested** |
| Repeat and shuffle buttons, kept between runs | Done, tested against a virtual device |
| Everything stored when macOS ends the program (Quit in the menu or the Dock) | Done, to be checked on a Mac |
| Mark on the song that is playing; sliders in the accent colour | Done, tested |
| Title bar in the chosen theme | macOS only, to be checked on a Mac; untested elsewhere |
| *Keep stream* or *Match track* when the sample rate changes, in the settings | Done, tested against a virtual device. A rate the device says it does not take is still resampled, without a gap. The end of a track is now played out before the device is closed. The length of the gap on real devices is **untested** |
| Watching music folders for changes (desktop) | Done, tested on Linux. The whole folder is read again after a change. macOS and Windows are left to CI |
| Listening history: each track heard is stored as a play when it ends | Done, tested against a virtual device. Nothing shows the history yet (Phase 5). The gaps are below |
| Trying it | `cargo run --release -p rove-desktop`, then Add a music folder. Or `cargo run --release -p rove-desktop --example play -- one.flac two.flac` for the engine alone |

Not done: spike S4 (it needs a phone, see spikes/S4).

### A 20,000-file library
Measured on 2026-12-30 in a 4-core Linux cloud container, release build without LTO, on small generated FLAC files that
were already in the system's file cache. A real disk and real files will be slower.

| Measure | Result | Target |
|---|---|---|
| First reading of the folder | 2.0 s | none set |
| Reading it again, nothing changed | 4.1 s, in the background at each start | none set |
| Page of 200 songs, 95th percentile, in the core | 15.5 ms. **Over** | 10 ms |
| Click a song to the device being opened | 57 ms (1.3 s before the song list was read in one query) | 150 ms to sound |
| Bringing back a queue of 20,000 | 125 ms | part of the 1.5 s launch |

Not measured with this library: scrolling frame times and memory.

### Listening history
`rove-engine` counts the sound the device took, `rove-intel` judges it by ARCHITECTURE.md section 9 and stores the play.
The setting `history.record_plays` turns it off; no screen shows that setting yet. Known gaps:
- A track is stored when it ends. If the program crashes, that one track is missing.
- A track left half heard at closing and finished after the next start is two partial plays.
- Going back to the start of a track continues the same play, so hearing it again that way counts once.
- Choosing the song that is already playing from a list again counts as a skip if little of it was heard.
- Pauses within one track add up: together half an hour of them starts a new session with the next track.
- A file that is moved or renamed gets a new identity, so its earlier plays no longer count for it. Matching by title is
  the job of `rove-library`, which only syncs so far.

### Untested
The owner said on 2026-12-29 to skip their own testing. These are **untested, not passed**: playback heard on real
hardware (any system), the desktop app started on Windows, the folder dialog on any system, and screen readers.
