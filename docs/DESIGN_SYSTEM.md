# Rove design system

Status: **First version, 2026-12-29**, Agent 3. Source of truth: `design/tokens.json`. Ask for a role, not for a colour.

## Direction: a quiet wall for record sleeves
A record collection already has all the colour a music player needs. Rove's own interface is therefore close to colourless, and it gets its character from large, heavy, left-aligned type. The direction was worked out from the product goals; no screen of another player was used as a model.

1. **Artwork first.** Surfaces are cool, nearly neutral greys, so a cover is the strongest colour on the screen. Artwork keeps almost square corners (4 px), like a sleeve. Nothing is laid over it, and no gradients or blurs are made from it.
2. **Typography does the work.** One very large title per screen. Hierarchy comes from size and weight before colour, boxes or lines.
3. **One accent, used sparingly.** The accent marks what is selected, what has the focus and the main action. It never decorates. The default, Ember, is the orange-red of the power lamp on hi-fi equipment.
4. **Restrained motion.** Only state changes fade, in 120 ms. Nothing moves to attract attention.
5. **Honest states.** An empty screen says what belongs there and what this version cannot do. No sample music, no controls that do nothing.

## How tokens reach the clients
`python3 tools/tokens/tokens.py` validates the source and writes three files, which are committed and never edited by hand:

| Client | File | Notes |
|---|---|---|
| Desktop | `apps/desktop/ui/tokens.slint` | `desktop` type sizes. `Tokens.dark` follows the Slint palette, so standard widgets agree |
| Android | `apps/android/app/src/main/kotlin/app/rove/ui/theme/Tokens.kt` | `touch` sizes in `sp`. `RoveTheme` maps them to Material 3 |
| iOS | `apps/ios/Rove/Components/Tokens.swift` | `touch` sizes, to be scaled with Dynamic Type |

`--check` writes nothing and fails when a file is out of date. Names are kebab-case in the source and follow each language in the output.

## Colour roles
| Role | Use |
|---|---|
| `surface-base` | Window and content background |
| `surface-sidebar` | Navigation, sheets |
| `surface-raised` | Cards, the blank sleeve |
| `surface-hover`, `surface-pressed` | Pointer and touch feedback |
| `text-primary` | Titles, names, labels |
| `text-secondary` | Supporting text, unselected icons |
| `text-error` | Error messages, always together with words |
| `outline-subtle` | Decorative separators only. It has no contrast guarantee |
| `outline-strong` | Edges of controls, large placeholder icons |
| `accent`, `accent-hover`, `accent-pressed` | Fill of the main action. `accent` is also for selected icons, links and the focus ring |
| `on-accent` | Text and icons on the three fills |
| `accent-surface` | Background of the selected item |

Accents: `ember` (default), `amber`, `moss`, `tide`, `iris`, `rose` and `ink`. `ink` has no colour, for people who want only the artwork to have any. Each accent has its own light and dark values.

**Contrast rule, enforced by the generator.** For every accent, in light and dark:
- every `text-*` role and `accent` on every `surface-*` role and on `accent-surface`: at least 4.5 to 1;
- `on-accent` on the three accent fills: at least 4.5 to 1;
- `outline-strong` on every surface: at least 3 to 1.

New `text-*` and `surface-*` roles are checked without changing the tool. Text on artwork is not covered and is not allowed.

## Type
| Role | Desktop | Touch | Weight | Use |
|---|---|---|---|---|
| `display` | 44/48 | 40/44 | 800 | The title of a screen, once. The narrow Android top bar uses `title` instead |
| `title` | 24/30 | 24/30 | 700 | Album or empty-state title |
| `heading` | 16/22 | 18/24 | 600 | Groups on a page |
| `body` | 14/21 | 16/24 | 400 | Running text, up to `size-reading` wide |
| `label`, `label-strong` | 14/20 | 15/20 | 500, 700 | Controls and rows. Strong means selected |
| `caption` | 12/16 | 13/18 | 500 | Group names, secondary details |

Tracking is a fraction of the size and is tighter for large text. Rove uses the font of the system for now. A bundled OFL font needs a decision, because it adds a binary and a licence file.

## Space, shape and size
- **Spacing:** `hairline` 1, `xxs` 2, `xs` 4, `sm` 8, `md` 12, `lg` 16, `xl` 24, `xxl` 32, `page` 40, `xxxl` 48. Within a group use `sm` or `md`. Between groups use `xl` or more, instead of a line.
- **Radius:** `artwork` 4, `control` 6, `panel` 10, `full` for circles.
- **Icon:** `sm` 16, `md` 20, `lg` 24, `hero` 56.
- **Size:** `control` 36 high on desktop, `touch-target` 48 on phones, `nav-item` 32, `sidebar` 232, `rail` 64, `tile` 168, `play-button` 44, `player-artwork` 56, `reading` 520, `artwork-hero` 200, `focus-ring` 2.
- **Motion:** `quick` 120 ms for state changes, `gentle` 200 ms for a change of view. Anything that moves must respect the reduced-motion setting of the system.

## Icons
Lucide 1.96.0 (ISC, partly from Feather, MIT), with a 1.75 stroke. The sources and the licence are in `design/icons`. Desktop loads them directly. The Android vector drawables were converted from them and name their source. An icon in navigation has a text label. Only the narrow desktop sidebar leaves it out, and shows it under the pointer. A button may be an icon alone if its name is a tooltip and its accessible label.

## Behaviour and accessibility
- **Focus:** a 2 px accent ring with a 2 px gap, shown for keyboard focus and not after a click.
- **Keyboard:** a list or a group of choices is one Tab stop. Arrow keys move inside it and wrap around, Enter and Space activate. What takes the focus is scrolled into view.
- **Names and roles:** every control has an accessible role, name and state. Decorative icons have none. Colour is never the only sign: selected items are also bold.
- **Size:** desktop layouts work at 200% scale in the smallest window. Phone layouts scroll at any font size.
- **Text:** every string can be translated: `@tr` in Slint, `strings.xml` on Android.

## Sections
Both shells list the same sections in the same order: Home, Search; Library: Albums, Artists, Songs, Genres, Playlists, Favourites, Recently added; Listening: Recently played, Statistics, Discovery; Rove: Servers, Settings, About. Now Playing, Queue and Lyrics come with playback and belong to the player, not to this list. On desktop, About must stay in the top-level navigation with the `AboutSlint` widget (LICENSING.md section 4).

## Desktop components
In `apps/desktop/ui/components`. Use these before making new ones; a screen sets no colour, size or font of its own.

| Component | Use |
|---|---|
| `Page` | The frame of a screen that scrolls as a whole. Call its `reveal` from `item-focused`, so that the keyboard never leaves the visible part |
| `MainButton` | The one main action of a page, filled. At most one per page |
| `ActionButton` | Every other action with words. `quiet: true` leaves out the edge, for what is beside a heading |
| `IconButton` | An action that everybody knows by its icon. `label` is required and becomes the tooltip. `can-be-on` and `on` for what stays on. `main` for play alone |
| `Shelf` | A titled row of up to about 20 covers that moves sideways, from a `[RowData]`. `chosen` opens, `play` plays |
| `TileFace` | How one cover with two lines looks. `Shelf` uses it; it has no keyboard or role of its own |
| `RowList` | A list of any length. Only what is visible exists |
| `SettingGroup`, `SwitchRow`, `ChoiceGroup` | Settings. `SwitchRow` for on and off, `ChoiceGroup` for one of a few |
| `TextField`, `LevelSlider`, `EmptyState`, `Cover` | As their names say |

In Rust, `screens/home.rs` has `Tiles`, a short list with covers in the size of a tile. Covers come in two sizes,
`Size::Row` and `Size::Tile`, and share 64 MB.

**Width.** Below 960 px the sidebar shows icons alone, and the player bar leaves out the signal and the volume slider.
The smallest window is 720 by 520.

## Known gaps
- No test with a real screen reader yet (spike S2).
- The reduced-motion setting is not read yet. The only animation is a colour fade.
- The name, wordmark and launcher icon are provisional.
