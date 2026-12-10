# Brief: the usage chart on the tablet, one-decimal percents, and Enter on a physical keyboard

Role: worker. Branch: `worktree-polish-app-tablet` from `main`. `polish` items 31, 33 and 37. Files it may touch:
`crates/claude-app/ui/` (`usage.js`, the composer in `transcript.js`, the percent helpers in `agents.js` and their
callers, `style.css`) and its tests, `crates/claude-usage-app/ui/`, `crates/claude-tui/src/usage_text.rs` and what calls
it for percents, `crates/claude-usage/src/waybar.rs` and `main.rs`, the percent texts in
`crates/claude-hub/src/watch.rs`, their tests, this brief.

Another worker (`briefs/session-running.md`) changes the hub's mod, protocol and TUI now and adds to the app's
session screens once this lands, so keep app edits outside those three items small.

## The symptom

- **31. The chart breaks on the tablet in landscape.** On the usage screen (Redmi Pad Pro, two columns) the chart
  is drawn wider than its card and runs over the Pace, Projects and Machines cards:
  `briefs/polish-app-tablet/chart-tablet.jpg`. It doesn't happen on the Note20 or the S24.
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
