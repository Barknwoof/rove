# Using uniffi-boundary in Rove

Copied from https://github.com/po4yka/rust-skills, folder `skills/uniffi-boundary`,
commit `3c5d19079456a3ef89098bb4ba8cc4a0cb6e67e0`, BSD-3-Clause, see `LICENSE`.
`SKILL.md` has one added line that points here. `references/` is unchanged.
The other skills it names (`ffi-error-progress-cancel`, `uniffi-packaging-versioning`
and so on) are not installed.

`AGENTS.md`, `docs/` and the task you were given win over this skill. The boundary is
defined in `docs/ARCHITECTURE.md`, section 7, and in TD-006.

- **Records, not JSON strings.** Rove passes typed records and enums, in pages of up to
  200 rows. The skill's advice to send evolving payloads as JSON does not apply.
- **Async exports are allowed.** They run on the core's own Tokio runtime. The skill's
  preference for synchronous exports does not apply, but its rules for async ones do.
  Dropping a Tokio `JoinHandle` does not stop its task, so abort it explicitly.
- **Cancelling a Swift `Task` does not stop the Rust future** in UniFFI 0.33. Cancelling a
  Kotlin coroutine does. Give long operations an explicit cancel method.
- **The event listener lives longer than one job.** Rove has one ordered listener, so it
  needs a way to unregister it, and must not form a reference cycle.
- **`rove-ffi` also holds the C render function,** which needs `unsafe`. Do not add
  `#![forbid(unsafe_code)]` to that crate. The render function stays outside UniFFI.
- **Examples use `thiserror` and `serde`.** Adding any dependency still needs Agent 1.
