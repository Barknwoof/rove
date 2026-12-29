# Rove licensing

Status: **licence undecided.** On 2026-12-29 the owner chose to skip licensing for now, because Rove is a personal test project, and asked that an App Store release stays possible. Until a licence is chosen, no licence file is added and nobody else is granted rights to this code. The rules below only keep every option open. This is an engineering reading of licence texts, not legal advice. Facts are in LICENSE_FACTS.md.

## 1. Strategy
- Rove's own licence is decided later. The suggestion when that time comes is **MIT OR Apache-2.0**, or MPL-2.0 to make others share changes to Rove's own files. Both allow App Store distribution.
- **No code from Nori (AGPL-3.0-or-later) or Sonora (GPL-3.0-or-later) enters this repository**, in any amount, translated or not. Ideas, feature lists and published facts may be used.
- **No GPL, LGPL or AGPL dependency in anything that ships.**
- The cost: we write exclusive audio output ourselves, from operating system documentation.

## 2. Why no copyleft code comes in
The Free Software Foundation's published view is that App Store terms add restrictions that the GPL forbids. Only copyright holders can grant an exception, and Rove cannot grant one for someone else's code. One adapted file from Nori or Sonora would therefore close the App Store.

## 3. Independence from Nori and Sonora
Both projects were read during Phase 0, so Rove is not a strict clean-room project. These rules keep the work independent:
1. Agents that implement Rove do not open, clone or search the source of Nori or Sonora. They work from Rove's own documents and from primary sources: operating system, codec and OpenSubsonic documentation.
2. REPOSITORY_COMPARISON.md describes behaviour. It must not gain code excerpts.
3. Rove's screens are original designs. Learning from navigation, hierarchy and spacing principles is fine. Close copies of a screen, and any Nori or Sonora name, logo, icon, seal, theme name or model weight, are not.
4. A handoff report states that these rules were followed, and names any third-party code that was read.

## 4. Slint
Slint offers three licences: GPL-3.0-only, a royalty-free licence and a commercial one. Rove uses the **Royalty-free Desktop, Mobile, and Web Applications License 2.0**. It allows proprietary and store distribution of desktop apps. Its conditions, read from the 1.19.1 licence text:
- [ ] Show the `AboutSlint` widget in an About screen reachable from the top-level menu, or show the Slint badge on a public web page. Rove does the first.
- [ ] Do not ship Slint alone or expose its API from Rove.
- [ ] Do not use it in embedded systems.
- [ ] Keep Slint's licence notices.

Slint is used on the desktop only. The phone apps contain none of it.

## 5. Dependency policy
Enforced by `cargo-deny`, with an equivalent licence report for Gradle and Swift packages.

| Rule | Licences |
|---|---|
| Allow | MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, BSL-1.0, CC0-1.0, Unicode-3.0, MPL-2.0, CDLA-Permissive-2.0 |
| Allow for Slint crates only | LicenseRef-Slint-Royalty-free-2.0 |
| Ask first | Custom licences, C libraries, git dependencies, closed SDKs |
| Deny | GPL, LGPL and AGPL in every version, SSPL, BUSL, Commons Clause, non-commercial or no-derivatives terms, missing or unknown licence |

- MPL-2.0 covers Symphonia and UniFFI. It applies per file: publish changes to those files, and tell users where their source is. Rove uses them unmodified.
- A crate offered under a choice of licences is used under the permitted one.
- No vendored forks by default. A fork needs a decision record with an exit condition.
- New dependencies need a reason, an owner and a maintenance check. Known-vulnerable and yanked versions fail CI.
- FFmpeg and libraries under LGPL stay out, because static linking on iOS makes their conditions hard to meet.

## 6. Obligations when distributing
- [ ] Include the notices required by MIT, BSD, ISC, Apache and MPL components in every package and in the About screen.
- [ ] Generate that notice in CI and fail the release if it is stale.
- [ ] Meet the Slint conditions in section 4 on the desktop.

## 7. App Store readiness
The licence is only one part. These constraints apply from Phase 1, so that no rework is needed later:
- Public Apple APIs only. No downloaded code, no plugins.
- Privacy manifest, purpose strings for the local network and media access, and no tracking.
- HTTP home servers need a justified App Transport Security exception.
- App Review will need a demo server and account.
- No integration with streaming services by unofficial means. See PROVIDER_FEASIBILITY.md.
- The unsigned IPA for sideloading remains a Phase 9 deliverable beside a store-ready build. Store release itself needs a paid Apple developer account.
- A Mac App Store build would also need sandboxing. Exclusive output and folder access must be tested under it before that is promised.

App Review rules were not re-read for this document. Check them in Phase 7.

## 8. Brand, assets and data
- Original name, wordmark, icon, colours and copy.
- Fonts: OFL-1.1 only, with the licence shipped. Icons: one MIT or ISC set such as Iconoir or Lucide, plus originals.
- Names such as Navidrome or ListenBrainz appear only to describe compatibility, with a statement that Rove is unofficial.
- Lyrics and cover art belong to their owners. Rove caches them for the user and does not redistribute them.

## 9. Contributions
None are accepted until a licence is chosen. An outside contribution without agreed terms would limit the owner's later choice.

## 10. Questions for a lawyer before the first public release
1. Does having studied both code bases create any risk for independently written code, and are the rules in section 3 enough?
2. What is the copyright status of code written largely by AI agents?
3. Is the name "Rove" free to use for music software in the intended countries?
4. Do the MPL and Slint conditions work as described for each store?
