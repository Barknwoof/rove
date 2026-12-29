# Rove licensing

Status: **Accepted 2026-12-29**. This is an engineering reading of licence texts, not legal advice. The facts are in LICENSE_FACTS.md. Section 8 lists what a lawyer should check before the first public release.

## 1. Strategy
Rove's own code is proposed as **AGPL-3.0-or-later**, in a new repository, with selected files adapted from Nori and Sonora only through the process in section 4 (TD-001, TD-002, TD-003).

**The point of no return is the first adapted file, not the licence choice.** While every line is the owner's, the owner may also offer Rove under other terms, although copies already published under the AGPL stay under it. After the first copyleft file from someone else, or the first outside contribution without a separate agreement, changing licence needs either that person's consent or the removal and rewriting of their work. Neither Nori nor Sonora was found to use a contributor agreement, so consent would mean many people. The first import therefore needs its own owner approval.

## 2. Options
| | A. Fork Nori | B. New code, AGPL, selected imports | C. New code, permissive, ideas only |
|---|---|---|---|
| Rove's own code | AGPL-3.0-or-later | AGPL-3.0-or-later | MIT OR Apache-2.0, for example |
| Desktop binary with GPL Slint | GPLv3 and AGPLv3 parts, whole conveyed on version 3 terms | Same | GPLv3 as a whole; Rove's own source stays permissive |
| Desktop with Slint royalty-free licence | Not safe to assume with others' AGPL code | Same once imports exist | Possible, with the attribution it requires |
| Android and iOS binaries (no Slint) | AGPL | AGPL | Permissive, plus MPL-2.0 duties for Symphonia and UniFFI |
| Closed product possible | No | No, after the first import | Yes |
| App Store | Conflict, see section 6 | Conflict, see section 6 | No copyleft conflict from Rove's own code; iOS dependencies still need checking |
| Reversible | No | Until the first import or outside contribution | Yes, moving from C to B later is easy |

### Exact points
- **AGPLv3 with GPLv3.** Section 13 of GPLv3 permits linking or combining a GPLv3 work with an AGPLv3 work and conveying the result. Section 13 of AGPLv3 contains the matching permission. Neither relicenses anything: the GPL part stays GPL, the AGPL part stays AGPL, and the AGPL network clause applies to the combination.
- **Sonora code is GPL-3.0-or-later.** It may sit in an AGPL Rove, but its files keep their GPL headers and notices. They are not converted to AGPL.
- **Slint is GPL-3.0-only when its GPL option is used.** The combination above still works because it needs exactly version 3. The effect is that the desktop binary is held to version 3; it cannot move to a later version while Slint is in it on that basis. Rove's own source files can still say "or later". Slint's documentation, icons and commercial option do not change this.
- **kakasi is GPL-3.0-only** and is used by `sonora-core/crates/lyrics`. It is legally combinable in the same way as Slint. Many Sonora crates depend on that lyrics crate, including its Subsonic crate. Importing them would bring the version-3-only limit to the phone apps, which have no Slint. Proposal: import nothing that depends on it.
- **MPL-2.0 (Symphonia, UniFFI).** Usable in all three options. Changes to MPL files must be published under the MPL. No "Incompatible With Secondary Licenses" notice was seen in the Symphonia core files that were checked.
- **Proprietary SDKs.** Under A and B, linking a closed SDK, such as Spotify's or Apple's Android library, into the same app is a likely conflict. A separate app opened by a link is different. This limits Phase 6 and is a real cost of copyleft.
- **C is not a clean room.** Rove's analysts have read Nori and Sonora source. "Ideas only" would need a written rule: specifications in own words, no source open while implementing, and similarity review. Independent work from a different team would be the strict version.

### Ideas and looks
Navigation patterns, feature lists, thresholds and general layout ideas are normally not what copyright protects; code, icons, artwork, text, animations and close visual copies can be. Names, logos and distinctive marks are a separate matter under trademark and unfair competition rules, which a code licence does not grant. Rove may learn from Nori's alignment and colour-role principles. It must not copy screens closely or use Nori's marks.

## 3. Obligations when distributing (A or B)
- [ ] Offer the complete corresponding source for every binary: same commit, build scripts, lock files, patches.
- [ ] Ship the AGPL-3.0, GPL-3.0 and MPL-2.0 texts, and every notice required by MIT, BSD, ISC and Apache licences.
- [ ] Show copyright, no-warranty and licence information in the app's About screen, with a link to the source of that version.
- [ ] Mark modified files with who changed them and when.
- [ ] Keep existing copyright headers and SPDX lines.
- [ ] Add no further restrictions, such as terms that forbid redistribution.
- [ ] AGPL section 13 applies if users interact with a modified version remotely over a network. Rove v1 has no such feature. If one is added, offer the source there too.
- [ ] Generate the third-party notice in CI and fail the release if it is stale.

## 4. Attribution and import process
1. The agent opens an import request: source repository, commit, exact paths, line count, licence, reason, and the cost of writing it independently.
2. Agent 1 checks the licence, the file's own dependencies, and whether it is original to that repository or ported from somewhere else.
3. The **owner** approves the first import. Agent 1 approves later ones and lists them in PROJECT_STATUS.md.
4. The import lands in a commit of its own that changes nothing else, so later changes are visible.
5. The file carries a header, and `docs/provenance/<file>.md` records the same data:
```text
// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from Sonora (sonora-core/crates/sound/src/output/output_wasapi.rs, commit ad1bc91),
// Copyright 2026 Sonora Contributors. Modified for Rove from 2027: <summary>.
```
6. `NOTICE` and the About screen name the project. Attribution must not suggest endorsement.
Reading a file for its idea and writing something new does not need an import request, but the handoff report must say that it was read.

## 5. Dependency policy
Enforced by `cargo-deny`, and by an equivalent licence report for Gradle and Swift packages.

| Rule | Licences |
|---|---|
| Allow | MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, BSL-1.0, CC0-1.0, Unicode-3.0, MPL-2.0, CDLA-Permissive-2.0 |
| Allow for named crates only | GPL-3.0-only for Slint crates; AGPL-3.0-or-later for Rove's own crates |
| Ask first | LGPL, GPL-3.0-or-later, any crate with a custom licence, any C library, any git dependency |
| Deny | GPL-2.0-only, SSPL, BUSL, Commons Clause, any non-commercial or no-derivatives term, missing or unknown licence |

- No git dependencies or vendored forks by default. A fork needs a decision record with an exit condition.
- New dependencies need a reason, an owner, a maintenance check, and a look at build scripts and unsafe code. Known-vulnerable and yanked versions fail CI.
- Under option C the list is the same, except that GPL entries must never reach the phone apps or any crate meant for reuse.

## 6. iOS distribution
- Phase 9 produces an **unsigned IPA**. Users sign it with their own identity through a sideloading tool. No App Store release is claimed or planned.
- The Free Software Foundation's published view is that App Store terms add restrictions the GPL forbids. The author of all the code can grant an extra permission. Under A, and under B after an import, the owner cannot grant it for others' code. Under C this barrier does not arise from Rove's code.
- If the App Store matters to the owner, choose C now. It is the only option that keeps it open at low cost.
- Free Apple accounts are understood to need frequent re-signing and to limit entitlements. Verify the current limits in Phase 7.

## 7. Brand, assets and data
- Original name, wordmark, icon, colours and copy. Nothing from `nori/docs/brand`, no seal, seasons, kanji motif or theme names. No Sonora marks.
- Proposed fonts: OFL-1.1 only, with the licence shipped. Proposed icons: one MIT or ISC set such as Iconoir or Lucide, plus originals.
- Names such as Navidrome or ListenBrainz appear only to describe compatibility, with a statement that Rove is unofficial.
- No Nori model weights. The training data of its vocal model is not documented.
- Lyrics and cover art belong to their owners. Rove caches them for the user and does not redistribute them. Respect each metadata service's terms. The licences of MusicBrainz data beyond its core are **not verified**.

## 8. Questions for a lawyer
1. Is conveying the AGPL, GPL-only Slint and MPL combination as described correct, including inside app bundles?
2. What is the copyright status of code written largely by AI agents, and what does that mean for enforcing the AGPL or for option C?
3. Does having studied both code bases affect option C, and which precautions are enough?
4. Does an unsigned IPA that users sign themselves raise any issue under the AGPL or Apple's terms?
5. Should contributions need a sign-off or a licence agreement, if the owner wants to keep other options?
6. Is the name "Rove" free to use for music software in the intended countries?
7. Are links or handoffs to closed apps and SDKs acceptable next to AGPL code?
