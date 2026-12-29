---
name: codegraph
description: Use in Rove to trace how code fits together across Rust, Kotlin and Swift - who calls a function, what a change affects, or how a flow works across several files - once the code is too large to answer with one or two searches.
---

# CodeGraph in Rove

CodeGraph (https://github.com/colbymchenry/codegraph, MIT) indexes the repository on
this machine and answers questions about calls and dependencies. Run it only through
the script here, from the repository root:

```sh
sh .claude/skills/codegraph/codegraph.sh explore "how does a track get from the queue to the output"
sh .claude/skills/codegraph/codegraph.sh callers <symbol>
sh .claude/skills/codegraph/codegraph.sh impact <symbol>
sh .claude/skills/codegraph/codegraph.sh affected path/to/changed.rs
```

The first run downloads about 300 MB from npm into `target/agent-tools`, at a pinned
version with pinned checksums, and builds an index in `.codegraph/`. Git ignores both.
Later runs only refresh the index.

## When to use it

- Use `grep` for a name, a string or a small area. It is quicker and complete.
- Use CodeGraph for a flow or an impact question across several files or crates.
- `explore` can return about 25 KB. Add `--max-files 4` to a narrow question.

## Limits

- It does not index `.slint` files.
- The graph comes from parsing, not from the compiler. Calls through macros, traits and
  the generated UniFFI bindings can be missing. Before you delete or rename something,
  confirm with `grep` and a build.

## Rules

- Do not run `codegraph install` or `codegraph upgrade`. The first edits the agent's own
  settings, permissions and instructions, and the second moves off the pinned version.
- The script turns off usage statistics and the update check. Keep it that way.
