# Licence facts: Nori, Sonora, sonora-core

Facts only, no strategy and no legal advice. Revisions: nori `8825eb8`, sonora `cb1d610`, sonora-core `ad1bc91`.
"Stated" means the repo says so. "Not verified" means it was not confirmed. Upstream licence texts were not independently checked.

## 1. Repository licences

| Repo | Licence | Evidence |
|---|---|---|
| nori | AGPL-3.0-or-later | `nori/LICENSE`, `nori/Cargo.toml:9`, `nori/NOTICE` |
| sonora | GPL-3.0-or-later | `sonora/COPYING`, `sonora/Cargo.toml:9` |
| sonora-core | GPL-3.0-or-later | `sonora-core/COPYING`, `sonora-core/Cargo.toml:9`, `sonora-core/README.md:28` |

Copyright holders as stated: Nori "norifm", 2026. Sonora "Sonora Contributors", 2026.

## 2. Per-directory exceptions

| Path | Licence |
|---|---|
| `nori/crates/stretch` | MIT, port of Signalsmith Stretch (`Cargo.toml:5`, `NOTICE:41`) |
| `nori/crates/uniffi-jni-runtime` | MPL-2.0, modified copy (`Cargo.toml:7`) |
| `nori/crates/plugins/src/casters` (nori-dlna) | MIT |
| `nori/vendor/*` | Each crate's own licence (section 4) |
| `sonora/assets/icons/*`, `assets/fonts`, `assets/widevine` | Own licence files (section 5) |

- `nori/crates/plugin-sdk` uses the workspace licence, AGPL-3.0-or-later (`Cargo.toml:5`).
- The separate `norifm/nori-plugins` repo is described by Nori as taking MIT plugins. Not cloned, not verified.
- `sonora-ios` and `sonora-android` were not cloned. Their licences are not verified.

## 3. Contributor terms and branding

- **Nori:** no CLA, DCO or copyright assignment found by grep. Contributing docs name only the AGPL.
- **Sonora:** "your contributions are licensed under the same terms" (`sonora/.github/CONTRIBUTING.md:78`). No CLA found.
- With no assignment found in either, copyright appears to stay with individual contributors [inferred].
- **Trademark:** no trademark policy found in any of the three.
- Nori brand assets sit in `nori/docs/brand` with no separate licence statement found.
- Sonora states it is an unofficial client, not affiliated with the services it supports (`sonora-core/README.md:28-29`, `sonora/README.md:261`).

## 4. Third-party code

### In Nori
| Component | Licence | Form |
|---|---|---|
| Symphonia 0.6.1: core, flac, mp3, alac, vorbis, isomp4, ogg | MPL-2.0 | Vendored, modified; changes listed in each `NORI.md` |
| uniffi_bindgen 0.32.1 | MPL-2.0 | Vendored, modified |
| UniFFI, with Kotlin JNI generator | MPL-2.0 | Git-pinned |
| opus-rs | BSD-3-Clause | Vendored, modified; port of libopus |
| mdns-sd | Apache-2.0 OR MIT | Vendored, modified |
| i-slint-core, i-slint-renderer-skia 1.19.1 | GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0 | Vendored, modified |
| Slint 1.19.1 | **Nori states it relies on GPL-3.0-only** (`nori/NOTICE:74-75`) | crates.io |
| Skia; rust-skia (`skia-safe`) | BSD-3-Clause; MIT | crates.io |
| cpal, alsa | Apache-2.0 (alsa also MIT) (`NOTICE:93`) | crates.io |
| wgpu | MIT OR Apache-2.0 | crates.io |
| Wasmtime 52.0.1 | Apache-2.0 WITH LLVM-exception | crates.io |
| OpenH264 | BSD-2-Clause, built from source (`NOTICE:82`) | Used by a plugin's moving cover |
| Media3 (Sonic, silence skipping), AndroidX Palette | Apache-2.0 | Ported to Rust |
| ring; hidapi; tao; Stripe Android | Apache-2.0 AND ISC; BSD-3-Clause; Apache-2.0; MIT | Dependencies |
| webpki-roots | CDLA-Permissive-2.0 | Data |

Data in Nori: AutoEQ curves MIT (`NOTICE:116`). Unison lyrics ODbL-1.0, with lyrics belonging to their authors (`NOTICE:118`).

### In Sonora and sonora-core
Source: `sonora/docs/THIRD-PARTY.md` unless noted.
| Component | Licence | Form |
|---|---|---|
| GPUI (sonorahq fork) | Apache-2.0 | Git-pinned fork |
| Symphonia 0.6.1 (sonorahq fork) | MPL-2.0 | Git-pinned, FLAC decoder modified (lines 23-26) |
| rodio 0.22.2 (sonorahq fork) | Listed under MIT (line 476) | Git-pinned fork |
| cpal 0.18.2 (sonorahq fork) | Apache-2.0 (line 729) | Git-pinned fork |
| opensubsonic 0.7.0 | MIT (line 396) | Fork |
| spotiffi 0.1.0 (Spotify client library, librespot-like in role) | GPL-3.0-or-later (line 999) | sonorahq repo, not cloned |
| ytmusic 0.1.0 | GPL-3.0-or-later (line 1010) | Not cloned |
| kakasi 0.1.0 | **GPL-3.0-only** (line 2486-2490) | Used by `sonora-core/crates/lyrics` |
| Widevine CDM host shim | MIT, kopuz contributors (line 20) | In repo |
| Chromium CDM headers | BSD-3-Clause | In repo |
| Widevine CDM itself | Proprietary, Google | Not in the repo; found on the machine or fetched at runtime |
| Spotify "Soloist" player | Proprietary, Spotify | Not in the repo; downloaded at runtime |
| UniFFI 0.33 | MPL-2.0 | crates.io |
| rustls-platform-verifier | Not verified | Vendored in `sonora-core/vendor` |

`crates/soloist` is Sonora's own GPL code that installs, pairs and drives Spotify's player over a local socket (`sonora-core/crates/soloist/src/lib.rs:1`).

## 5. Fonts and icons

| Asset | Used by | Licence as stated |
|---|---|---|
| Inter | Both | OFL 1.1 |
| Literata, Shippori Mincho | Nori | OFL 1.1 |
| SonoraHangul (derived from Pretendard), Vazirmatn | Sonora | OFL 1.1 |
| Iconoir | Both | MIT |
| Lucide | Sonora | ISC |
| Remix Icon 4.8.0 | Sonora | Apache-2.0 |
| Solar, Linear style | Sonora | CC BY 4.0 (attribution) |
| Simple Icons brand marks | Sonora | CC0 1.0; the logos remain their owners' marks |
| ListenBrainz mark | Sonora | CC BY-SA 4.0 |

## 6. Model weights (Nori only)

Location: `nori/crates/beat-model`. No separate licence for the weights was found, so the repo licence appears to apply [inferred].

| File | Purpose | Stated provenance |
|---|---|---|
| `tracker.weights` (7.6 MB) | Beat and rhythm | Beat This! (JKU Linz, MIT) outputs used as training targets; its weights not included (`NOTICE:17-21`) |
| `letters.weights` (2.47 MB) | Lyric word timing | Larger network made from Whisper's encoder (OpenAI, MIT) gave targets; its weights not included (`NOTICE:23-26`) |
| `solo.weights` (4.06 MB) | Vocal separation | README describes the format and size (`README.md:54`). Teacher and training data not stated there or in NOTICE |

- Training audio is not stated in the README or NOTICE for any of the three.
- `nori/docs/research` discusses candidate datasets. Whether any was used for shipped weights is **not verified**.

## 7. Sonora provider integrations (high level)

| Provider | API basis | Decryption or CDM |
|---|---|---|
| Spotify | Private client endpoints under Spotify's own client identity; or Spotify's Soloist player | Yes, streams are decrypted in the app with keys granted to the account. No CDM seen |
| Tidal | Unofficial use of the official players' API; official-app client identities embedded in source | None seen; encrypted tracks are refused |
| Deezer | Public REST for catalogue; browser session cookie and web gateway for account and streams (`deezer/src/lib.rs:1`) | Yes, in the app (`deezer/src/decrypt.rs`) |
| Apple Music | Web player endpoints with a session cookie; self-described proof of concept (`apple/src/lib.rs:1`) | Yes, **Widevine CDM** on desktop; phones use Apple's own playback [doc] |
| YouTube Music | Unofficial internal API, browser cookie, proof-of-origin token (`youtube/src/lib.rs:1`) | No decryption code found by grep |
| SoundCloud | Web player API with browser session cookies (`soundcloud/src/lib.rs:1`) | **Widevine CDM** for some releases |
| Subsonic, Jellyfin, Plex | The servers' own APIs | None |

- CDM discovery and install: `sonora-core/crates/widevine/src/lib.rs:1`. The downloaded archive's hash is checked (`widevine/src/fetch.rs:7`).
- Embedded client identities and secrets exist in the Tidal and Spotify code. They are not reproduced here.
- Nori has no built-in Spotify, Tidal, Deezer or Apple Music playback. It imports Spotify playlist links (`nori/crates/library/src/spotify.rs`). YouTube Music and SoundCloud live in its external plugin repo.
- JioSaavn: nothing found in any of the three repos.

## 8. Not verified

- Licences of repos that were not cloned: `nori-plugins`, `sonora-ios`, `sonora-android`, the sonorahq forks, `spotiffi`, `ytmusic`.
- A full dependency licence audit (Nori has 1027 lock entries, Sonora 951). Only the components above were looked at.
- Terms of service of any streaming provider or lyrics source.
