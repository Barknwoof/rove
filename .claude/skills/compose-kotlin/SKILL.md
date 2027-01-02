---
name: compose-kotlin
description: Use when writing or reviewing Kotlin or Jetpack Compose code in apps/android - where state lives, effects, coroutines and Flow, or slow and janky screens and lists.
---

# Compose and Kotlin in Rove

Read only the file that fits the task:

| Task | File |
|---|---|
| State, `remember`, view models, `LaunchedEffect` and other effects | `references/compose-state-and-effects.md` |
| Coroutine scopes, cancellation, `StateFlow`, one-shot events | `references/kotlin-concurrency-and-flow.md` |
| Recomposition cost, dropped frames, long lists | `references/compose-performance.md` |

## Rove rules

`AGENTS.md`, `docs/` and the task you were given win over these files.

- **The Rust core owns the library, queue and playback state.** Kotlin mirrors it and sends intents. Do not build a
  second source of truth in a view model. See `docs/ARCHITECTURE.md`, section 7.
- **Ignore the `gradle-run` skill they name.** It is not installed. Use `./gradlew` and the recipes in the `justfile`.
- Links to other skills (`compose-focus-navigation`, `compose-component-design`, `compose-ui-testing-patterns`,
  `kotlin-control-flow`) lead nowhere, because those are not installed. Links between the three files here mean the
  file with that name in `references/`.
- **No new dependency because a file names one** (such as immutable collections). Agent 1 approves dependencies.

## Source

`references/` holds unchanged copies, renamed from `skills/<name>/SKILL.md`, from
https://github.com/chrisbanes/skills, commit `5a99f9e086b7cbef7d3dc09eed52c8ab48c8f697`, Apache-2.0, see `LICENSE`.
