# Rove

A cross-platform music player for local files and self-hosted servers, built around lossless FLAC playback, Navidrome and OpenSubsonic, and listening intelligence computed on your own device.

**Status: early foundation work. There is no usable app yet.** See [project status](docs/PROJECT_STATUS.md).

## Building
Besides Rust and a C compiler, the build needs [CMake](https://cmake.org/download/), which compiles the Opus decoder
(on macOS: `brew install cmake`). Run the desktop app with `cargo run --release -p rove-desktop`.

| Document | What it covers |
|---|---|
| [INSTALLING](docs/INSTALLING.md) | Unsigned test builds for macOS, Windows and Linux |
| [ARCHITECTURE](docs/ARCHITECTURE.md) | Crates, provider contract, audio engine, database |
| [DEVELOPMENT_ROADMAP](docs/DEVELOPMENT_ROADMAP.md) | Ten phases with exit tests, and the risk register |
| [TECHNICAL_DECISIONS](docs/TECHNICAL_DECISIONS.md) | What was chosen and why |
| [MODULE_OWNERSHIP](docs/MODULE_OWNERSHIP.md) | Who may change what |
| [LICENSING](docs/LICENSING.md) | Rules that keep an App Store release possible |
| [REPOSITORY_COMPARISON](docs/REPOSITORY_COMPARISON.md) | Study of the Nori and Sonora projects |
| [PROVIDER_FEASIBILITY](docs/PROVIDER_FEASIBILITY.md) | Streaming and metadata services |

Contributors and coding agents start with [AGENTS.md](AGENTS.md).

No licence has been chosen yet, so all rights are reserved for now.

Rove is not affiliated with Nori, Sonora, Navidrome or any service named in these documents.
