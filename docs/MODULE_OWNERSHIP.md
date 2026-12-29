# Rove module ownership

Status: **Accepted 2026-12-29**. Every path has one owner. The most specific path wins.

## Agents
1 Architect and analyst. 2 Audio. 3 UI and UX. 4 Providers and intelligence. 5 Platform and QA.
**Cap:** at most three agents implement at the same time. Agent 1 keeps the list of active agents in PROJECT_STATUS.md. An agent without a place there may review and answer questions but does not change code.

## Paths
| Path | Owner | Reviewer |
|---|---|---|
| `crates/types`, `crates/provider`, `crates/app`, `crates/ffi` | Agent 1 | The agents that use the change |
| `crates/db` | Agent 1 | Agent 4 |
| `crates/audio`, `crates/engine`, `crates/output` | Agent 2 | Agent 1 |
| `crates/net`, `crates/subsonic`, `crates/local`, `crates/library`, `crates/intel`, `crates/metadata` | Agent 4 | Agent 1; Agent 5 for security in `net` |
| `crates/jellyfin` (Phase 6) | Agent 4 | Agent 1 |
| `crates/platform`, `crates/testkit` | Agent 5 | Agent 1 |
| `apps/desktop/ui`, `apps/desktop/src/screens`, `apps/desktop/src/main.rs` | Agent 3 | Agent 1 |
| `apps/desktop/src/platform` (tray, media keys, MPRIS, keystore) | Agent 5 | Agent 3 |
| `apps/android/app` | Agent 3 | Agent 5 |
| `apps/android/playback` (service, Keystore, Auto) | Agent 5 | Agent 2 |
| `apps/android/playback/.../sink` (`AudioTrack`, bit-perfect) | Agent 2 | Agent 5 |
| `apps/ios/Rove/Screens`, `apps/ios/Rove/Components` | Agent 3 | Agent 5 |
| `apps/ios/Rove/Platform` | Agent 5 | Agent 2 |
| `design/` | Agent 3 | Owner |
| `packaging/`, `.github/workflows/`, `tools/` | Agent 5 | Agent 1 |

## Shared files with one owner
| File | Owner | Others do this |
|---|---|---|
| Root `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` | Agent 1 | Ask for a dependency with name, licence and reason |
| `deny.toml`, `docs/architecture/deps.toml` | Agent 1 | Ask, with the reason for the new edge or exception |
| `crates/db/migrations/*` | Agent 1 | Describe the query and data needed. Released migrations never change |
| `crates/provider/src/*`, `crates/ffi/src/*` | Agent 1 | Interface change request |
| `crates/audio/src/output.rs`, `crates/audio/src/signal_path.rs` | Agent 2 | Interface change request |
| `design/tokens.json`, `apps/desktop/ui/tokens.slint` | Agent 3 | Ask for a role, not for a colour |
| Test fixtures and mock server | Agent 5 | Send samples that are free to distribute |
| `justfile`, version numbers | Agent 5 | Ask |
| `LICENSE`, `NOTICE`, `docs/provenance/`, all project documents | Agent 1 | Send facts in the handoff report |

## Changing an interface
1. The requester writes: the interface, the problem, the smallest change that solves it, who is affected, and whether old callers still compile.
2. The owner answers accept, change or decline. The requester may use a fake in `rove-testkit` meanwhile, but not a private copy of the interface.
3. The owner makes the change and updates all callers, or agrees on the order with their owners, so that the main branch always builds.
4. A change to a crate edge, the schema, the provider contract or the FFI style also needs a decision record. One that changes scope, licence or cost goes to the project owner.

## Review
- Every change needs one reviewer who did not write it. Agents do not approve their own work.
- Agent 5 reviews anything that handles secrets, certificates or untrusted input. Agent 2 reviews any code on the audio callback path.
- First import of third-party copyleft code: the project owner approves. Later ones: Agent 1.

## Handoff report
Saved as `docs/handoffs/phase-N-agent-M.md`, one page at most.
```text
Phase and agent:
Commit range:
Done, with paths:
Not done, and why:
Interfaces changed or requested:
Tests added, exact commands run, results:
Not tested, including devices not available:
Third-party code read, adapted or added, with licences:
Measurements against budgets:
Known problems and risks:
What the next agent needs to know first:
```
A report must separate what was run from what is assumed.
