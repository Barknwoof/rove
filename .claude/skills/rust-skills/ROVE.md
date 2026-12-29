# Using rust-skills in Rove

Copied from https://github.com/leonardomso/rust-skills, commit
`0e94a9e517cb2539bfd30694f5d785f610c27374` (v1.7.0), MIT, see `LICENSE`.
`SKILL.md` has one added line that points here. `rules/` and `references/` are
unchanged. The upstream repository's own tooling was left out.

`AGENTS.md`, `docs/` and the task you were given win over any rule here.

- **MSRV is 1.95.** Some rules use features stable only from 1.96 to 1.100.
  Check the version a rule gives before using it.
- **No new dependencies because a rule names a crate** (ahash, parking_lot,
  mimalloc, mockall, loom and so on). Agent 1 approves dependencies, and
  GPL family licences are denied.
- **`opt-target-cpu`:** never use `target-cpu=native` in a shipped build.
- **`algebraic_*` float operations:** not in the playback path. Their results may
  differ between builds, and the FLAC tests compare samples exactly.
- **`num-float-compare`:** its tolerance advice does not apply to those sample
  tests. They must stay exact.
- **Audio callback:** no allocation, locks, I/O or logging, whatever the
  concurrency and logging rules suggest for ordinary code.
