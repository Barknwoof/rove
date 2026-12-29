---
name: slint
description: Use when writing, editing, debugging, or reviewing `.slint` UI code or its Rust wiring in the Rove desktop client. Fetches the official Slint skill at a pinned commit.
---

# Slint in Rove

The official skill is not stored here, because its licence does not clearly allow
redistributing it on its own. Fetch it, then follow it:

1. From the repository root, run `sh .claude/skills/slint/fetch.sh`. It clones
   https://github.com/slint-ui/ai-plugins at a pinned commit into
   `target/agent-skills/slint`, which git ignores, and prints the skill's path.
   It runs nothing from the download.
2. Read the printed `SKILL.md` and the guidance files it names for your task.

If the fetch fails, say so and use the documentation for the pinned Slint version at
https://docs.slint.dev.

## Rove rules

`AGENTS.md`, `docs/` and the task you were given win over the fetched skill.

- Do not commit the fetched files.
- Use the Slint version in `Cargo.lock`. Do not upgrade it because the skill describes
  a newer one.
- Slint is used under its royalty-free licence. Read `docs/LICENSING.md` before
  acting on the skill's licensing guidance.
- Do not install system packages, start the MCP server or add screenshots to the
  README unless your task calls for it.
