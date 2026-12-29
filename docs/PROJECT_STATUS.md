# Rove project status

Updated 2026-12-29. **Current phase: 1, foundation.** Phase 0 is complete.

## Active agents
Cap: three implementing at once. See MODULE_OWNERSHIP.md.

| Wave | Agents | State |
|---|---|---|
| 1 | 1 Architect, 5 Platform and QA | Starting |
| 2 | 1 Architect, 4 Providers, 3 UI | Waiting for wave 1 |
| 3 | 5 (S1), 3 (S2), 1 | Waiting for wave 2 |

## Settled by the owner
- Go-ahead for the recommended proposal: new codebase, shared Rust core, native clients (TD-001 to TD-022).
- Public repository, `AGENTS.md` as the policy for every agent.
- Test devices for every target platform are available.

## Still open for the owner
| Decision | Recommendation | Needed by |
|---|---|---|
| Licence (TD-002) | AGPL-3.0-or-later. Choose a permissive licence instead if an App Store or closed release may ever matter | Before the first import from Nori or Sonora |
| First import from Nori or Sonora (TD-003) | Decide after spike S5 | End of Phase 2 |
| Trademark check on the name "Rove" | Check before a public release | Phase 9 |

## Phase 1 exit tests
Tracked in DEVELOPMENT_ROADMAP.md. None run yet.
