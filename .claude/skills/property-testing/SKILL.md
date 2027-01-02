---
name: property-testing
description: Use when testing Rust logic in Rove that must hold for every input or order of actions, such as the play queue, shuffle, play history totals, smart playlist rules, identity matching, or parsers. Fetches the Trail of Bits skill at a pinned commit.
---

# Property tests in Rove

A property test states a rule and lets the library search for an input that breaks it. Use it beside ordinary tests,
not in place of them.

The skill is not stored here, because its licence (CC BY-SA 4.0) would apply to the copy. Fetch it, then follow it:

1. From the repository root, run `sh .claude/skills/property-testing/fetch.sh`. It downloads
   https://github.com/trailofbits/skills at a pinned commit into `target/agent-skills/property-testing`, which git
   ignores, and prints the skill's path. It runs nothing from the download.
2. Read the printed `SKILL.md`, then only the reference file it names for your task. Its examples are in Python. The
   Rust library is `proptest`. Skip the smart contract parts.

If the fetch fails, say so and use https://docs.rs/proptest.

## Rove rules

`AGENTS.md`, `docs/` and the task you were given win over the fetched skill.

- Do not commit the fetched files.
- **`proptest` is not a dependency yet.** Ask Agent 1 first, and add it only under `[dev-dependencies]`.
- Keep the FLAC sample tests exact. Do not loosen them with a tolerance.
- Keep the number of cases small enough for `just check`. Commit a failing case as an ordinary test.

## Where it fits

- **Play queue and shuffle:** after any mix of actions, no entry is lost or doubled, and shuffling keeps the current
  track.
- **Play history:** totals kept as plays arrive equal totals rebuilt from every play.
- **Smart playlists:** the rule compiler agrees with a simple in-memory filter (`docs/ARCHITECTURE.md` asks for this).
