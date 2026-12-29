# Rove project status

Updated 2026-12-29. **Current phase: 1, foundation.** Phase 0 is complete.

## Active agents
Cap: three implementing at once. See MODULE_OWNERSHIP.md.

| Wave | Agents | State |
|---|---|---|
| 1 | 1 Architect, 5 Platform and QA | Done: types, provider contract, database, platform traits, desktop keystore, CI |
| 2 | 1 Architect, 4 Providers, 3 UI | Done: networking, app layer, FFI, tokens, desktop and Android shells |
| 3 | 5 Platform and QA, 3 UI | Active: test kit, iOS shell, phone keystores, S1, S2 |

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
Tracked in DEVELOPMENT_ROADMAP.md. Not all met. Android, iOS, Windows and macOS builds are unproven until CI has run.
