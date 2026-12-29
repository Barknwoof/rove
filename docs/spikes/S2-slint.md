# S2: stock Slint 1.19.1, screen readers and long lists

**Verdict: accepted by the owner on 2026-12-29 with accessibility deferred:** keep stock Slint for now and come back to
screen readers much later. That part stays untested. Scrolling and memory are good on this machine. Screen reader support is
usable by keyboard, but Orca gives wrong list sizes. NVDA and VoiceOver are untested.

## Question (TD-004, TD-005)
Are rows, roles and focus announced without a fork, and does a 20,000-row list scroll with no frame over 32 ms?

## Method
- Release build in a 4-core, 15 GB virtual machine, **no GPU**, Ubuntu 24.04, Xvfb 1120x760 with openbox.
- Libraries of 20,000 and 100,000 synthetic tracks: `cargo run --release -p rove-ffi --example page_bench -- N DIR`,
  then `ROVE_DATA_DIR=DIR`.
- Default renderer: **FemtoVG (OpenGL) on Mesa llvmpipe, in software**. Also Slint's **software renderer**
  (`SLINT_BACKEND=winit-software`). Both are pessimistic cases for drawing cost.
- Frame times: `ROVE_FRAME_TIMES=1` (a rendering notifier; OpenGL only). Input by xdotool: wheel, thumb drag, and
  Down and PageDown sent every 16 ms. The measurement scripts are not in the repository.
- Accessibility: AT-SPI (at-spi2-core 2.52) under `dbus-run-session`, and Orca 46.1 with its speech log.

## Numbers (20,000 / 100,000 tracks, FemtoVG on llvmpipe)
| Scroll by | Frame interval, median | 95% | Worst | Over 32 ms | Draw time, worst |
|---|---|---|---|---|---|
| Wheel down | 16.2 / 16.2 ms | 18.3 / 17.9 | 21.3 / 19.6 | 0 / 0 | 5.9 / 6.3 ms |
| Thumb drag | 16.2 / 16.2 ms | 18.3 / 18.6 | 20.0 / 23.1 | 0 / 0 | 6.9 / 7.5 ms |
| Down key | 18.4 / 18.7 ms | 21.2 / 20.9 | 22.5 / 24.5 | 0 / 0 | 7.3 / 8.4 ms |
| PageDown key | 19.1 / 19.6 ms | 21.3 / 22.8 | 23.4 / 27.8 | 0 / 0 | 6.3 / 8.1 ms |

- About 300 frames per run (150 for wheel up, not shown: worst 18.3 / 18.9 ms). Intervals follow the 60 Hz frame
  cap and the input rate, so they show that frames kept up, not how much headroom there is.
- CPU while scrolling: 84 to 115% of one core, 155% for the drag at 100,000.
- Software renderer: 56 to 62 frames/s in the full seconds; CPU 24 to 55%, 122% for the drag at 100,000. It reports
  only frames per second, so **the 32 ms criterion is not checked for it**.
- Memory (RSS), FemtoVG: 141 to 143 MB at start, 149 MB with Songs open, 154 MB after scrolling; same at both sizes.
  Software renderer: 30 to 34 MB. Nothing plays yet, so the 250 MB budget "while playing" is not tested.
- Start to first frame: median 122 to 146 ms (two runs of 12 per size), worst 164 ms, **warm file cache**.
  The Songs list was drawn at most 158 ms after its key press (includes the sidebar highlight animation).
- Seen on the way: a 200-row page from the core took 14.0 ms at the 95th percentile at 100,000 tracks (4.0 ms at
  20,000). ARCHITECTURE.md section 12 targets 10 ms. Scrolling stayed smooth because pages are read asynchronously.

## Accessibility: what AT-SPI shows
- Good: window, landmarks, list boxes and list items with full names ("title, artist, album, length"). Position and
  size are right on the bus (5 of 15 in the sidebar; 20000 of 20000 in Songs). One focus event per key press,
  also for 100 presses at 30 ms. Arrows, PageDown, Home and End work.
- **Off-screen rows do not exist** (12 rows of 20,000 in the tree). Object navigation cannot reach the others.
- End focuses a row that is first named "Loading" and renamed when its page arrives.
- After the wheel has scrolled the current row away, focus goes to the list itself; Down returns to the row.

## Accessibility: what Orca 46.1 says
- Heard: section names, "Songs, List with ... items", each row's full name after arrows, PageDown, End and Home,
  and theme and accent as radio buttons. "List item" is not spoken.
- **Wrong: "List with 12 items" for 20,000 songs.** "Where am I" on the last song says **"2 of 12"** (3 of 3 runs that
  asked). Orca counts the rows that exist here and does not use the size that Slint sends. A sighted user sees
  "20000 songs"; an Orca user tabbing into the list hears 12.
- **One run of five stopped speaking** just after Albums was opened from the sidebar, and did not recover in that
  run (more than 20 s). Cause unknown: not shown to be Slint's or Orca's fault.
- Orca's log had 279 to 361 "app no longer exists" errors in each of three complete runs that were counted. Rows
  and screens are destroyed and created again as the list and sections change. No missing speech was traced to it.
- Home spoke the second row before the first.

## Not proven
- NVDA (Windows) and VoiceOver (macOS): not run. TD-005 needs all three systems.
- Real hardware, a GPU, vsync, high refresh rates, Wayland, and a cold start on a slow disk.
- A menu and a slider (TD-005): the app has neither yet. A screen reader at 200% scale (only layout and keyboard
  were checked there). Braille. Touch. How often "…" rows are visible during a very fast drag.

## Manual check for NVDA and VoiceOver (expected, not observed)
Use a release build, a 20,000-track library in `ROVE_DATA_DIR` and speech on. VoiceOver: VO is Ctrl+Option.

| # | Do | Pass if announced |
|---|---|---|
| 1 | Start Rove, press Tab | Window "Rove"; "Home", selected, 1 of 15 |
| 2 | Down four times | "Search", "Albums", "Artists", "Songs", each with its position |
| 3 | Tab | List "Songs" with 20,000 items (not about 12); first song in full, 1 of 20000 |
| 4 | Down twice, then PageDown | Each new row once, with position; no silence |
| 5 | End, wait, then ask position (NVDA+Tab; VO+F3) | Last song's title, not only "Loading"; 20000 of 20000 |
| 6 | Home | First song only |
| 7 | Wheel far down, then press Down | List named; then the second song, and the view returns |
| 8 | Next/previous object (NVDA+numpad 6/4; VO+Right/Left) | Moves through rows; note where it stops |
| 9 | Shift+Tab, Down to Settings, Tab, Right | "Theme", radio button, "Light", selected |
| 10 | At 200% system scale, repeat 1 to 5 | Same speech; focus stays visible |

## Recommendation
Keep stock Slint for now; nothing here needs a fork to scroll or to be read. Do not record a pass until:
1. Steps 1 to 10 are run on NVDA and VoiceOver. A wrong size or silent rows there is a **fail** under TD-005.
2. The owner accepts the Orca gap (size and position of long lists) or asks for a fix. Options: report to Orca or
   Slint; or add the position to each row's name on Linux only, which would repeat it in an Orca that reads sizes.
3. Frame times are taken on a reference device with a GPU (`ROVE_FRAME_TIMES=1`).
4. The Orca stall is repeated or ruled out on a real desktop.
