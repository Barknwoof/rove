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
Tracked in DEVELOPMENT_ROADMAP.md. Not all met. The first batch passed CI on Linux, Windows and macOS. The Android and iOS apps, their keystores and S1 are unproven until CI has run them. S2 is conditional: scrolling passes, Orca reports wrong list sizes, NVDA and VoiceOver are not tested.
