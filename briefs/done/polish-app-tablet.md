# Brief: the usage chart on the tablet, one-decimal percents, and Enter on a physical keyboard

Role: worker. Branch: `worktree-polish-app-tablet` from `main`. `polish` items 31, 33 and 37. Files it may touch:
`crates/claude-app/ui/` (`usage.js`, the composer in `transcript.js`, the percent helpers in `agents.js` and their
callers, `style.css`) and its tests, `crates/claude-usage-app/ui/`, `crates/claude-tui/src/usage_text.rs` and what calls
it for percents, `crates/claude-usage/src/waybar.rs` and `main.rs`, the percent texts in
`crates/claude-hub/src/watch.rs`, their tests, this brief.

Another worker (`briefs/done/session-running.md`) changes the hub's mod, protocol and TUI now and adds to the app's
session screens once this lands, so keep app edits outside those three items small.

## Where it stands

31, 33 and 37 are built, committed and checked on the Note20. Left: the user's check of Enter with the real keyboard
on the tablet, and what is under "Open" at the end.

## The symptom

- **31. The chart breaks on the tablet in landscape.** On the usage screen (Redmi Pad Pro, two columns) the chart
  is drawn wider than its card and runs over the Pace, Projects and Machines cards:
  `briefs/done/polish-app-tablet/chart-tablet.jpg`. It doesn't happen on the Note20 or the S24.
- **33. Usage percents have mixed precision**: `95% → 96%` in the hero, `10.6%` in the legend, `0.156%` and
  `0.014%` on agents. The user wants 0.1% precision wherever usage is shown.
- **37. Enter in the composer.** With a physical keyboard (the user has one on the tablet), Enter sends and
  Ctrl+Enter adds a newline. On the on-screen keyboard Enter keeps adding a newline.

## The evidence

- `usage.js` `renderChart` sizes by `chart.clientWidth`, redrawn by a `ResizeObserver` on `#u-chart`. The grid is
  `style.css:825` (`1.6fr 1fr`); fr columns have an automatic minimum, so a drawn SVG may hold its column open or
  overflow it. That is a guess from reading, not a finding.
- Item 28 checked tablet widths with the Note20's display size overridden (`briefs/done/polish-tablet.md`) and didn't
  see this.
- Percent helpers: `fmtPct` in both `usage.js` and the desktop's `app.js`, `Math.round(current)` in the heroes,
  `agents.js:61`, `usage_text.rs` `pct` and `share_text`, `waybar.rs:184`, `watch.rs:638`.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- 31: the cause shown by reproducing the overflow, then a fix that holds on first open, after rotating both ways,
  on going between split and full width, and when a later reading arrives. Check the desktop window for the same fault.
- 33: one decimal for every usage percent shown to the user, in the app, TUI, desktop window, waybar,
  `claude-usage`'s terminal output and the notifications: `95.0%`, `0.2%`. A share above zero that would round to
  `0.0%` shows `<0.1%`, and zero shows `0%`. Axis labels (25%, 100%) and MCP or JSON values stay as they are. The
  wider texts must still fit at phone width and in the TUI's narrow columns.
- 37: tell a physical keyboard from the on-screen one by something the device really reports (check what the
  WebView sends for each; `isComposing` and autocorrect must not send half a word). Enter keeps its job in an open
  slash-command or file picker, and Shift+Enter adds a newline. Tests where the UI tests can reach it.
- Checked on the Note20 through `flock /tmp/note20.lock`, with the display size overridden to the tablet's and put back
  afterwards, against a temporary hub, with screenshots beside this brief. `adb shell input keyevent` can stand in for
  a physical keyboard if it reports as one; say what it does and doesn't show. Never use the S24 or the tablet.
- Lint and full tests from `AGENTS.md` pass, the node tests too.

## Steps

1. **Reproduce 31 before changing anything** (no code). The app's real page in headless Chrome at 1280 x 750 with a stub
   for Tauri, the SVG's drawn width against its box on: first open, second open, rotation both ways, split and full, a
   later reading. The same for the desktop page. Then the same on the Note20 at the tablet's size with the installed
   build, which is from before this branch. Lead to test first: `renderChart` runs on every open, reading and
   window change, but only the `ResizeObserver` writes `drawnSize`, and `route()` draws usage before it sets
   `html.full`. A second open would then draw at the detail pane's width, and the observer would skip the redraw
   because the size equals the one it last saw. Check: the overflow shown, and what it takes to get it.
2. **Fix 31** (`ui/usage.js`; `crates/claude-usage-app/ui/app.js` if it has the fault; `ui/app.js` only if the order
   in `route()` has to change). Check: step 1's Chrome runs, all sizes equal.
3. **Percents, the pages** (new `ui/percent.js` with one formatter, `ui/index.html`, `usage.js`, `agents.js`,
   `style.css` where a width no longer fits, `tests/percent.test.mjs`; the desktop's `app.js` with the same function).
   Check: node tests for 0, 0.04, 0.05, 0.156, 95, 100 and null; the pages at 411 px and the desktop's 560 px.
4. **Percents, Rust** (`claude-tui` `usage_text.rs`, `side_ui.rs`, their tests; `claude-usage` `waybar.rs`, `main.rs`,
   `tests/waybar.rs`; `claude-hub` `watch.rs`). The spread (`± 21`) gets a decimal too. Left as they are: context
   fill (`45k of 160k · 28%`, not plan usage), the fixed 100% of a limit, MCP and JSON, and the daemon's log.
   Check: lint, the three crates' tests.
5. **Enter** (new `ui/enter.js`: a pure decision from the key event and whether the slash menu is open;
   `index.html`, `transcript.js`, `style.css`, `tests/enter.test.mjs`). First a probe on the Note20 of what the
   WebView reports for Gboard's Enter, `adb shell input keyevent`, and a kernel-level keyboard (`adb shell uinput`,
   which shell may use there). Expected: `event.code` is `Enter` only when the key has a scan code, so only for a
   real keyboard. Enter in the open slash menu takes the first row, as Enter chooses in the TUI's menu. The app has no
   file picker to type in. Check: node tests.
6. **On the Note20** (no code): the branch's APK against a temporary hub, everything under "What a good answer looks
   like". Then lint, all tests, node tests.

Who builds: me. Step 2 is the end of finding its cause, steps 3 and 4 are one formatter applied in named places, and
step 5 hangs on what the device reports, so there are no three separate steps of code to hand over.

## Findings

### 31: the cause (01:28)

Shown with the real page in headless Chrome at 1280 x 750 (a stub for Tauri, usage from a copy of the daemon's state).
The grid isn't involved: the card keeps its width, only the drawing in it is too wide.

`route()` unhides usage and draws it before it sets `html.full`, so each opening first draws at the width the screen has
without the two columns. The `ResizeObserver` is there to correct that, but it compared the chart's size with the size
**it** had last drawn, and no other drawing updated that value. On the first opening the sizes differ and it redraws. On
the second they're equal, so the too-wide drawing stays until the next reading (up to 5 minutes) or a rotation.

| Opened | Chart's box | Drawn |
| --- | --- | --- |
| first time | 724 | 724 |
| again from home | 724 | 1212 |
| again from a screen beside home | 724 | 812 |
| again, tablet upright | 428 | 732 |

In the user's screenshot the axis ends at about 1019 of 1568 px, which at 1280 CSS px wide is a drawing of about 812:
the third row. On a phone nothing changes width between the two moments, so it never showed there. Item 28 opened usage
once per size.

**Fix** (`fefb53a`): `renderChart` records the size it drew, so the observer compares with what is on screen. All 13
openings, rotations, splits and readings tried then draw at the box's size.

**The desktop window** has no such fault in the width. Its height had a relative: in one column (under 520 px wide)
the Projects list was drawn after the chart was measured, so going to a week with more or fewer projects left the chart
31 px too tall or short. Fixed by drawing the list first (`b32f313`).

### 33: what changed

- One rule, `fmtPct` in `ui/percent.js` (the app), the same function in the desktop's `app.js`, `claude_hub::watch::pct`
  (the hub's `watch` and the TUI) and `claude_usage::waybar::pct` (waybar and `claude-usage snapshot`): `95.0%`, `0.2%`,
  `<0.1%`, `0%`. `tests/percent.test.mjs` runs both pages' copies.
- The spread has a decimal too (`± 20.9`). Pace and daily budget go through the same rule.
- The TUI's side column: the percent has 6 cells (`100.0%`), so the bar is 13 cells, not 15.
- The app's hero under 430 px wide went from 52 to 42 px: at 360 px the longer figures pushed "Resets in" onto five
  lines. `style.css`.
- Left whole: context fill (`45k of 160k · 28%`), which isn't plan usage, a limit's own 100%, axis labels, MCP and JSON
  values, and the daemon's log lines in the journal (`daemon.rs`, outside this brief).
- No notification shows a usage percent: neither `claude-hub` nor `claude-notify` writes one.

### 37: what tells the keyboards apart

Not the page. Enter as the app's own WebView (159) gets it on the Note20; `keyCode` is 13 and `isComposing` false in
every row:

| Keyboard app | Enter from | `code` at keydown |
| --- | --- | --- |
| Gboard | its on-screen key | `Enter` |
| Gboard | a simulated physical keyboard | `Enter` |
| Samsung | its on-screen key | empty |
| Samsung | a simulated physical keyboard | empty (Samsung's app replaces the key with one of its own) |
| Gboard | `adb shell input keyevent 66` | empty |

The first version went by `code` and sent on Gboard's on-screen Enter. `Activity.dispatchKeyEvent` is too late as well:
it saw nothing with Gboard and only the key's release with Samsung.

Android shows a device's key to the views in `dispatchKeyEventPreIme`, before the keyboard app has it. Logged there:

| Enter from | Seen before the keyboard app |
| --- | --- |
| on-screen key, Gboard and Samsung | no |
| `adb shell input keyevent 66` | yes, from a virtual device (id -1, no scan code) |
| simulated physical keyboard | yes, from a real device (scan code 28) |

**Built** (`4cf28d3`): `HardwareEnter.kt` wraps the WebView in a view that notes such an Enter from a non-virtual device
and passes it on unchanged. Its JavaScript interface has one method, `latest()`: the press's number, negative for a
held key's repeat, 0 once it is over 500 ms old. `ui/enter.js` uses each number once and decides. Without a noted press
Enter adds a newline. Ctrl+Enter adds a newline whichever keyboard it is from. On the desktop page every Enter is taken
for a physical one.

- A word still being composed: both keyboard apps end it before the Enter arrives, so the whole word is sent.
- A held Enter repeats about every 50 ms **without** `repeat` set in the page, so the repeats are told from the number.
- The slash menu has no highlighted row or arrow keys. Enter takes its first row.

### On the Note20 (02:05)

The branch's APK against a temporary hub; the keyboard simulated with `adb shell uinput`, which registers an input device
in the kernel. "Sent" was read from the hub's log.

| Check | Gboard | Samsung |
| --- | --- | --- |
| On-screen Enter | newline | newline |
| Physical Enter after an on-screen one | sent | sent |
| Physical Enter in the middle of a word | sent whole | sent whole |
| On-screen Enter after a physical one sent | newline | newline |
| Ctrl+Enter, Shift+Enter | newline | newline |
| Enter held down | sent once | sent once |
| Enter held down on `/con` | `/context` filled in, not sent | the same |

Pictures: `enter-gboard.jpg`, `enter-samsung.jpg`. The on-screen Enter after a physical one came seconds later, so it
shows the age limit; that a press counts only once within the 500 ms is shown by `tests/enter.test.mjs` alone.

Not shown by a simulated keyboard: the tablet's own keyboard app and Android version, and a keyboard whose maker's
software sends Enter another way.

31 and 33 at the tablet's size (1600 x 2560, density 320): the chart fits its card on the first and second opening in
both orientations and after rotating (`chart-after-landscape.jpg`, `chart-after-upright.jpg`). Split and full width and a
later reading were checked in headless Chrome only. The home card's forecast wrapped onto a second line in the tablet's
upright side pane; fixed (`b9d2904`) and looked at in landscape and on the phone, not again upright.

### Tests (02:05)

Lint clean, node tests 27 of 27, `cargo nextest` 1169 of 1169. A full run earlier in the night, on the percent commits
with the machine busy, took 186 s instead of 38 and had 2 failures in `claude-tui::answers`
(`a_send_that_cannot_go_is_a_toast_and_the_modal_stays`, `a_single_question_shows_its_header_once`): connection refused
on the test hub's socket, `tests/common/mod.rs:59`. The cause wasn't looked into.

### For the code map

- `ui/percent.js`: the usage percent format. `ui/enter.js`: what Enter does in the composer.
- `gen/android/.../HardwareEnter.kt`: notes Enter presses from a physical keyboard for `ui/enter.js`.

### Open

- The user's check with the real keyboard on the tablet.
- When a keyboard connects while the composer has the focus, the focus can jump to the Back button (seen with Samsung's
  keyboard, and the same without `HardwareEnter`'s view). Letters are then lost and Enter presses Back.
- The desktop window under 520 px wide, or at 560 px tall, is too short for its content and the chart runs over the
  cards. It does so on `main` too.
- The two `claude-tui::answers` failures above.
