# Rove project status

Updated 2026-12-29. **Current phase: 1, foundation.** Phase 0 is complete.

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

## Early Phase 2 work
The owner asked on 2026-12-29 to keep the project moving and Phase 2 does not wait for the screen reader checks. FLAC decoding (`rove-audio`, spike S3) is
on branch phase-2-decode.
