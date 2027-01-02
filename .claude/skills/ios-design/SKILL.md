---
name: ios-design
description: Use when designing, building or reviewing screens of Rove's iPhone and iPad app in apps/ios. Checks them against Apple's Human Interface Guidelines. Not for the Android or desktop apps. Fetches a third-party skill at a pinned commit.
---

# iPhone and iPad design in Rove

**Only for `apps/ios`.** Android and desktop follow `docs/DESIGN_SYSTEM.md` and do not take Apple's look from here.

1. From the repository root, run `sh .claude/skills/ios-design/fetch.sh`. It downloads
   https://github.com/dickwu/apple-design-skill (MIT, not made by Apple) at a pinned commit into
   `target/agent-skills/ios-design`, which git ignores, and prints the skill's path. It runs nothing from the download.
2. Read the printed `SKILL.md`. Use its tables, the five lenses and "Design improvement mode".
3. Open `references/hig/liquid-glass.md` or `references/code-audit.md` when the task touches them, and
   `references/tokens.md` before you state a number.

If the fetch fails, say so and use https://developer.apple.com/design/human-interface-guidelines.

## What the download does not have

- **Apple's guideline pages.** Apple owns that text, so it is left out on purpose. Do not fetch it from that repository
  or commit it here. When exact wording or a recent change matters, read the page on Apple's site. Otherwise say that
  the citation was not checked against the page.
- The web, Flutter, Portuguese and history files it names. Rove does not need them.

## Rove rules

`AGENTS.md`, `docs/` and the task you were given win over the fetched skill.

- **Colour, type and spacing come from `Tokens.swift`,** generated from `design/tokens.json`. Do not replace them with
  the skill's values or Apple's system colours. Type still has to scale with Dynamic Type.
- **Structure and behaviour follow Apple:** navigation, sheets, gestures, safe areas, control sizes, accessibility
  settings. Use the system component before a custom one.
- **Theme and accent choices stay.** The skill says an app should have no appearance setting of its own; Rove has one in Settings.
- **Icons:** the iOS app uses SF Symbols today. Do not copy them to Android or desktop, which use Lucide.
- **The app supports iOS 17.** Guard newer APIs, such as Liquid Glass, with `#available` and keep a plain fallback. Never
  put glass or text on artwork.
- **Phase order holds.** This skill is not a reason to start iOS screens early.
- Do not commit the fetched files.
