# Rove technical decisions

This file serves as Rove's DECISIONS.md. The owner gave the go-ahead on 2026-12-29 and required that Rove stays ready for an App Store release, which settled TD-001 and TD-003. The licence itself (TD-002) is undecided. Later changes add a new record that names the one it replaces. Version numbers were read from the crates.io index on 2026-12-29. Statements about how well something will work are expectations until a spike or test confirms them.

## TD-001 Strategy: fork, new code with imports, or permissive new code
**Context.** Nori covers most of the brief on the same stack, including device-side smart playlists. It has about 509k lines under `crates/`, 190k vendored lines and very fast releases.

| | A. Fork Nori, trim, extend | B. New AGPL code, selected imports | C. New code, ideas only |
|---|---|---|---|
| Licence result | AGPL-3.0-or-later, fixed on day one | AGPL-3.0-or-later; fixed at first import | Owner's choice; GPLv3 for a desktop binary with GPL Slint |
| Time to a usable player | Shortest by far: one exists | Longer: Phases 1 to 3 | Same as B until Phase 7, then longer for exclusive output |
| Inherited | Forks of Slint, Symphonia and UniFFI; two 23k-line UI files; three FFI styles; plaintext secrets; no schema version; excluded features woven in | Only files that pass the import gate | Nothing |
| Upstream drift | Constant. Trimming makes each merge harder, so upstream fixes stop being cheap | Small, per adapted file | None |
| Control of differentiators | Possible, but identity-based history and provenance change its central tables | Full | Full |
| Original UI | Desktop and theme layers must be replaced anyway | Yes | Yes |
| App Store | Conflict | Conflict after an import | Kept open |
| Irreversible part | Licence, inherited schema and structure | Licence, from the first import or outside contribution | Nothing important |

**Test of the lean towards B.** B is right, but one reason given for it is weaker than it looked:
- Nori's `player` crate does no I/O, yet it is not a small module. It is about 83,000 lines with tests; `automix/` alone is about 55,000. The transition engine (`player/src/engine.rs`) imports the AutoMix analyser, mixer and resampler directly, and the default build pulls in the beat model and time stretcher. Adapting the crate whole would import the scope Rove wants to avoid. Taking its *structure* costs nothing. Files with little or no AutoMix coupling, such as `gain.rs`, `policy.rs`, `dac.rs` and `playlist.rs`, are the realistic candidates.
- Sonora's exclusive outputs are the better case: WASAPI 689 lines, hog mode 363, ALSA 174. They still need work. The WASAPI file pulls from a `rodio` mixer, opens in stereo only and works from floating-point samples, so Rove would replace its source and add an integer path.
- So the code saved by imports is modest, perhaps a few thousand lines of hard-won device handling [inferred]. The rest of B's value is freedom to study both projects closely with no clean-room burden.

**When another answer is better.** If the owner mainly wants a good player soon, use Nori or contribute the missing features to it: that is less work than any option here. If App Store release or a closed product may ever matter, choose C. If neither applies, choose B.
**Decision.** C. The owner requires App Store readiness, and B would close it at the first import. Ideas and published facts only, under the independence rules in LICENSING.md section 3. The analysis above is kept as the reason B was considered.
**Consequences.** Everything is written by us, including exclusive audio output. Clean schema and boundaries. **Reversibility.** High. **Status.** Accepted 2026-12-29.

## TD-002 Licence of Rove
- **Context.** Follows from TD-001. App Store distribution must stay possible.
- **Options.** MIT OR Apache-2.0; MPL-2.0; AGPL-3.0-or-later.
- **Decision.** Undecided. The owner skipped licensing for now, because Rove is a personal test project. No licence file is added. Suggested later: MIT OR Apache-2.0. Slint is used under its Royalty-free License 2.0, not the GPL.
- **Consequences.** Every option stays open, the App Store included. Others get no rights to the code yet. The About screen must show Slint's attribution. GPL family dependencies are denied.
- **Reversibility.** High while the owner holds all the code. **Status.** Deferred by the owner 2026-12-29.

## TD-003 No code from Nori or Sonora
- **Context.** One pasted copyleft file would close the App Store.
- **Options.** Free adaptation; gate per file; none.
- **Decision.** None. Implementing agents do not open either code base. Spike S5 is dropped.
- **Consequences.** More to write, mainly in Phase 7 audio output. A clean licence record.
- **Reversibility.** The rule can be relaxed; an import cannot be undone cheaply. **Status.** Accepted 2026-12-29.

## TD-004 UI toolkits
- **Context.** The owner prefers Compose, Slint and SwiftUI. Three UIs mean every screen is built up to three times.
- **Options.** The preferred set; Compose Multiplatform for all; Flutter or a web view for all; GPUI or egui on desktop.
- **Proposal.** Keep the preferred set. Compose for Android, SwiftUI for iOS, stock Slint 1.19.1 for desktop. Screen models come from Rust, and shared tokens are generated from `design/tokens.json`.
- **Consequences.** Best platform fit and accessibility on phones. Highest UI cost. Slint has a smaller widget set; no fork is allowed.
- **Reversibility.** Medium. The core does not know the toolkit; desktop could move at the cost of its UI layer. **Status.** Accepted 2026-12-29, desktop subject to S2.

## TD-005 Accessibility risk of Slint
- **Context.** Stock Slint enables an `accessibility` feature by default. Nori's desktop uses its own window platform and no screen-reader wiring was found in its crates. Real behaviour of long, virtualised lists with a screen reader is unknown.
- **Options.** Accept; test early; choose another toolkit now.
- **Proposal.** Spike S2 in Phase 1: a 20,000-row list, a menu and a slider, tested with NVDA, VoiceOver and Orca, by keyboard, at 200% scale. Keep Slint's standard window backend.
- **Pass.** Rows, roles and focus are announced on all three systems and no fork is needed. **Fail.** The owner chooses: ship with a stated gap, or reopen TD-004.
- **Consequences.** A bad answer arrives while it is cheap. **Reversibility.** High in Phase 1, low after Phase 4. **Status.** Accepted 2026-12-29.

## TD-006 FFI
- **Context.** Nori's C boundary for iPhone results from its own UniFFI fork. Sonora uses stock UniFFI 0.33 for Swift and Kotlin.
- **Options.** Stock UniFFI 0.33.0; Diplomat; hand-written C and JNI everywhere.
- **Proposal.** Stock UniFFI, proc-macro style, plus one C render function for audio. Spike S1 in Phase 1 measures call cost, a 200-row page and event delivery.
- **Consequences.** Stock UniFFI's Kotlin output is understood to use JNA, which is slower than JNI; S1 confirms the cost. The API must be chunky either way. Move only measured hot paths to hand-written JNI.
- **Reversibility.** Medium: `rove-ffi` is thin and `rove-app` does not know about it. **Status.** Accepted 2026-12-29.

## TD-007 Decoding
- **Context.** Symphonia 0.6.1 covers FLAC, MP3, AAC-LC, ALAC, Vorbis and WAV. Both projects patch it. Sonora fixed 32-bit stereo FLAC; Nori fixed an Ogg seek and high-rate AAC. Its other changes are speed only.
- **Options.** Stock Symphonia; a fork; FFmpeg; platform decoders.
- **Proposal.** Stock Symphonia, bugs reported upstream. Opus through `opus-rs` 0.1.42 if it passes the official test vectors, otherwise libopus. HE-AAC later through platform decoders. FFmpeg is rejected for size, attack surface and packaging.
- **Outcome (2026-12-30).** `opus-rs` 0.1.42 failed one official vector, so libopus is used. See spikes/S3.
- **Consequences.** A known FLAC gap may exist for 32-bit stereo until fixed upstream; S3 checks it in Phase 2.
- **Reversibility.** High: one decoder trait in `rove-audio`. **Status.** Accepted 2026-12-29.

## TD-008 Desktop output
- **Context.** cpal 0.18.2 has no exclusive WASAPI in its changelog. Exclusive output is a differentiator but not a first-release priority.
- **Options.** cpal only; own backends for everything; cpal for shared plus small exclusive backends.
- **Proposal.** The third. Shared in Phase 2; WASAPI exclusive, hog mode and ALSA `hw` in Phase 7, written from the operating system documentation. The output trait and signal path exist from Phase 2.
- **Consequences.** cpal's current README lists macOS 14.2 as its minimum for CoreAudio, which would become Rove's minimum. Hardware is needed to test.
- **Reversibility.** High. **Status.** Accepted 2026-12-29.

## TD-009 Phone audio path
- **Context.** Android needs a media3 service, long battery life and later USB bit-perfect output. iOS needs correct session handling.
- **Options for Android.** ExoPlayer plays everything; Rust through AAudio (cpal); Rust decodes and Kotlin feeds `AudioTrack`.
- **Proposal.** Android: Rust engine, `AudioTrack` sink, media3 for session only. iOS: RemoteIO unit calling Rust, Swift owning the session. S4 (Phase 2) and S6 (Phase 3) test them on devices.
- **Consequences.** One engine everywhere and equal behaviour. No DSP offload in v1, so battery use may exceed a native player. ExoPlayer remains the fallback if S4 fails, at the cost of two engines.
- **Reversibility.** Medium. **Status.** Accepted 2026-12-29.

## TD-010 Async runtime
- **Options.** Tokio; smol; threads only.
- **Proposal.** One Tokio 1.x runtime owned by `rove-app` for network and jobs. The engine uses plain threads. `rove-audio`, `rove-intel` and `rove-types` contain no async code. SQLite runs on its own threads.
- **Consequences.** Works with UniFFI async and reqwest. Loader threads need a small bridge.
- **Reversibility.** Low for network crates, high elsewhere. **Status.** Accepted 2026-12-29.

## TD-011 HTTP and TLS
- **Options.** reqwest 0.13.5 with rustls; ureq 3.6.1; the platform's own HTTP stack.
- **Proposal.** reqwest with rustls and the platform certificate verifier, so user-installed authorities work. Self-signed servers are pinned by confirmed fingerprint. Client certificates are a later option.
- **Consequences.** The verifier needs a one-time Android start-up call. `ring` was chosen over aws-lc in Phase 1, because it keeps a second C library off the phones. rustls has marked its `ring` provider as deprecated since 0.23.48, so this needs another look before the first release.
- **Reversibility.** High: only `rove-net` sees it. **Status.** Accepted 2026-12-29.

## TD-012 Database
- **Options.** rusqlite 0.44.0 with bundled SQLite; sqlx; SeaORM; a key-value store.
- **Proposal.** rusqlite, bundled SQLite with FTS5, WAL, one writer thread, reader pool, STRICT tables, numbered SQL migrations with `user_version`. The migration runner is a small module of our own, because `rusqlite_migration` 2.9.0 still requires rusqlite 0.43.
- **Consequences.** Same SQLite on every platform. Playback never waits for a write.
- **Reversibility.** Low after release, since user data lives in it. **Status.** Accepted 2026-12-29.

## TD-013 Identity and listening history
- **Context.** Nori's plays store only a server song id. Sonora's plays lack heard time.
- **Options.** Server id only; denormalised text only; separate identity with denormalised copy.
- **Proposal.** The third. Plays point to a Rove identity and keep title, artist, album and MBID.
- **Consequences.** History survives a server change and can later merge across devices. Matching can be wrong, so merges are recorded and undoable.
- **Reversibility.** Low; it must be right before Phase 2 records the first real plays. **Status.** Accepted 2026-12-29.

## TD-014 Secrets
- **Context.** Both references store account passwords in plaintext.
- **Options.** `keyring` everywhere; platform code on phones and `keyring` on desktop; encrypted file with a key beside it.
- **Proposal.** `keyring` 4.2.0, the current stable line, on desktop. The 5.0.0 alphas are not used. Kotlin and Swift implement the `SecretStore` trait on phones. An encrypted file with its key beside it is rejected as false comfort.
- **Consequences.** Small native code on two platforms, tested on devices.
- **Reversibility.** High. **Status.** Accepted 2026-12-29.

## TD-015 Fallback when no keystore exists
- **Context.** Mostly minimal Linux desktops without a Secret Service.
- **Options.** Plaintext with file permissions; refuse to work; session only; passphrase-sealed file.
- **Proposal.** Session only by default. The user may choose a file sealed by a passphrase. Never plaintext and never silent.
- **Consequences.** Some Linux users type a passphrase at start.
- **Reversibility.** High. **Status.** Accepted 2026-12-29.

## TD-016 Provider contract
- **Options.** One wide trait with defaults (Nori); small core traits with typed optional features (Sonora's idea); a plugin protocol.
- **Proposal.** The second, with source-qualified keys, a stream or handoff playback kind, and one error taxonomy. Sketch in ARCHITECTURE.md section 5.
- **Consequences.** Missing features are visible at compile time. Changes to the contract touch every provider, so Agent 1 owns it. A second provider in Phase 6 is its real test.
- **Reversibility.** Medium. **Status.** Accepted 2026-12-29.

## TD-017 Streaming services are out of v1
- **Context.** PROVIDER_FEASIBILITY.md found no service that offers playback through Rove's own engine under official terms.
- **Options.** Official handoff only; unofficial APIs; none in v1.
- **Proposal.** None in v1. Phase 6 adds Jellyfin, investigates Plex, and may add links or playlist import. No DRM bypass and no borrowed client identity, ever. The Streaming provider management screen lists only what exists and states limits plainly.
- **Consequences.** The screen looks sparse in v1. Handoff stays an interface with a test double until something uses it.
- **Reversibility.** High. **Status.** Accepted 2026-12-29.

## TD-018 No plugins
- **Options.** WebAssembly plugins; script plugins; none.
- **Proposal.** None. Providers are crates in the repository.
- **Consequences.** Smaller attack surface, smaller binaries, no public API to keep stable. Third parties must send changes instead.
- **Reversibility.** High: the contract could be exposed later. **Status.** Accepted 2026-12-29.

## TD-019 Metadata defaults
- **Options.** All off; MusicBrainz, Cover Art Archive and LRCLIB on; everything on.
- **Proposal.** Ask once during setup, with those three preselected and a plain statement of what is sent. ListenBrainz and Last.fm start when connected. AcoustID is not in v1.
- **Consequences.** Better artwork and dates for most users; those who decline lose no playback function.
- **Reversibility.** High. **Status.** Accepted 2026-12-29.

## TD-020 Repository layout
- **Options.** One repository; core and apps apart; one per client.
- **Proposal.** One repository with one Cargo workspace. Android and iOS projects live under `apps/`. Sixteen core crates, with edges checked in CI.
- **Consequences.** An interface change and its users land together. CI must select jobs by path.
- **Reversibility.** Medium. **Status.** Accepted 2026-12-29.

## TD-021 Rust version
- **Context.** Slint 1.19.1 requires Rust 1.95; rusqlite 0.44.0 requires 1.89.
- **Options.** Latest stable only; a fixed MSRV with a pinned toolchain; support for old distribution compilers.
- **Proposal.** Edition 2024, MSRV 1.95, and a pinned toolchain that is raised on purpose. The pin starts at the stable version current when Phase 1 starts. MSRV may rise in any minor release.
- **Consequences.** Distributions with old compilers need a newer toolchain.
- **Reversibility.** High. **Status.** Accepted 2026-12-29.

## TD-022 Build system
- **Options.** Cargo, Gradle and Xcode with a thin runner; Bazel (Nori has files for it); Nix.
- **Proposal.** Cargo, Gradle and XcodeGen, driven by a `justfile`, with GitHub Actions on Linux, Windows and macOS. Windows and macOS packages build on their own systems.
- **Consequences.** Familiar tools. macOS runners are the slow and costly part, so iOS jobs run by path and nightly.
- **Reversibility.** High. **Status.** Accepted 2026-12-29.

## TD-023 Corrections to the provider contract and schema sketches
- **Context.** Building the sketches in ARCHITECTURE.md sections 5 and 8 showed gaps.
- **Decision.** `ErrorKind` lives in `rove-types`. Error detail is `Redacted`, not text. Artwork is fetched by its own reference. A stream starts at a byte or at a time, never both, and reports where it really started. A change batch says whether it is full or incremental. `identity` keeps a reference duration, and `playlist_item` has an index on its track. Pragmas are set in Rust, because `foreign_keys` has no effect inside a transaction.
- **Consequences.** Sections 5 and 8 match the code.
- **Reversibility.** High until the first release. **Status.** Accepted 2026-12-29 by Agent 1.

## TD-024 Explicit cancellation across the FFI
- **Context.** UniFFI's manual says it does not support cancellation, and its 0.33.0 Swift template polls until the future is ready.
- **Options.** Rely on dropped tasks; an explicit cancel method; no cancellation.
- **Decision.** Explicit. Long operations take an operation id, and `cancel(op)` ends them. Clients call it from Swift's `withTaskCancellationHandler` and from Kotlin's coroutine cancellation, so both behave the same.
- **Consequences.** A little more client code. Behaviour does not depend on the generator.
- **Reversibility.** High. **Status.** Accepted 2026-12-29 by Agent 1.
