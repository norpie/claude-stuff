# Brief: the usage chart in the TUI (`parity` stage 5)

Role: worker. Branch: `worktree-parity-usage` from `main`. Files it may touch: `crates/claude-tui/src/usage_ui.rs`,
`usage_text.rs`, a new module for the chart if it helps, `lib.rs` (its `mod` line), and `crates/claude-tui/tests/`.
`ui.rs` is shared: small wiring lines only, and say so in your brief. No other stage runs at the same time, but
anything outside this list goes past the lead first.

## Where it stands

All four steps built (15:24): the usage screen shows per account the meters with the projection and the
even-pace mark, the excluded note, the pace card, the history chart per window (`[` `]`, readout on `h` `l`)
and the projects, at 80 and 120 columns. Commits 03dbd5f, a7e51a1, 9e760da, d9dd8a6, a34abe3. `ui.rs` was not
touched. Seen only in the test harness's text dumps, not in colour or on a live hub.

## The symptom

`briefs/parity.md` item 37: the TUI's usage screen has no history chart, though `Shown.view.history` arrives; no
projects, no pace card, no even-pace mark and no "left out of the forecast" note. The app's version is
`crates/claude-app/ui/usage.js` (lines 81-87, 227, 273-629).

## What a good answer looks like

The usage screen shows what the app's does, drawn for a terminal: a history chart per window (block or braille
characters, your choice; write down why), the even-pace mark, the pace card, the per-project figures and the
"left out of the forecast" note. It fits 80 and 120 columns; where the app's content doesn't fit, choose what to
show and write the choice down. Tests cover each part, including both widths. Lint and tests pass;
`workflow-land --check` before reporting. Not seen by eye on a live hub is fine to report, but say so.

## Steps

Design (decided 14:26, from a survey of tuidom at rev 1331f6e):
- **Blocks, not braille.** The chart is stacked areas, one colour per model. A braille cell carries one colour,
  so two layers meeting in a cell would blot; a lower-eighth block (`▁`..`█`) carries two (fg the lower layer,
  bg the one above) and gives 1/8-cell steps. The measured line and the forecast are glyphs drawn over it.
- **A hand-written painter on tuidom's `canvas`**, sized from `on_size_change`. `tuidom-charts` (not a
  dependency) has no areas or stacking, and adding it would touch the workspace's `Cargo.toml`.
- The painting is a pure function into a grid of `(char, Ink)` (`Ink` an abstract colour: a model slot,
  elsewhere, measured, forecast, axis, muted, the limit, the cursor) so tests read it without a terminal;
  the canvas maps inks to theme colours (`--chart-1`..`--chart-5` for model slots in the app's order:
  opus, fable 5.2, older fable, haiku, sonnet, other; `--muted-foreground` for axes and elsewhere).
- Per account, in the app's order: the account line, the limits (meters now with the projection and the
  even-pace mark), the pace card, the chart (title and window, legend, plot, the hourly strip, the readout),
  the projects. Then Hubs and the sessions table as now. Several accounts are stacked as now (the TUI has
  no tabs); the window shown is an offset from the current one, shared by all accounts, clamped per account.
- Keys on the usage screen: `[` and `]` the previous and next window; `h`/`l` (and Left/Right) move a
  readout cursor over the chart (off until first pressed; starts at the window's last point).

1. **The words** (`usage_text.rs`). `LimitText` gains `pace: Option<f64>` (the app's `evenPace`: weekly
   limits only, from the forecast's `resets_at`, else `until`, else the limit's `resets_at`, against the
   view's `generated_at`, 0..1) and `projected: Option<f64>` (expected at reset, 0..1, projected only); the
   figures line ends `  even pace 43.0%` when there is a pace. A scoped limit whose model (lowercased) is in
   the `weekly_all` forecast's `excluded` gets ` · left out of the forecast above` on its label. New
   `pace_facts(forecast, tz) -> Option<Vec<(String, String)>>`: the app's `renderFacts` rows (Now `x%/h`,
   At this pace `100% Wed 11:43` or `stays under`, Expected likewise from `crosses_at`, Headroom, Elsewhere,
   Method `profile, 4 wk`); `None` without a projection. New `project_rows(window) -> Vec<(String, f64)>`:
   the top 5 with value >= 0.05, `(unknown)` named `Before projects were recorded`. Unit tests for each.
   Check: `cargo nextest run -p claude-tui usage_text`, lint.
2. **The chart's data and painting** (new `usage_chart.rs`, its `mod` line in `lib.rs`). `Chart::from_view(
   &Value, offset) -> Option<Chart>` follows the app's `use`/`windowData`: the window, its times, per model
   the hourly and cumulative series (models sorted by slot, dropped under 0.05 total), the elsewhere series,
   the `weekly_all` readings in the window, the forecast when the window is the current one and projected,
   the window count. `paint(&Chart, width, height, cursor) -> Grid`: a y axis of 5 cells (`100%`, `75%`,
   ... `0` at the app's 25% steps, `niceMax`), the stacked areas in blocks (elsewhere on top, in `▒`-style
   or muted), the 100% line as `┈` on empty cells when ymax > 100, the measured readings as `•` at their
   column and row, the forecast as `·` from now to the reset (or to its crossing at 100%) with the spread
   band `░` on empty cells, `●` at now, day names on the bottom row (skipped when they would collide), and a
   last row: the hourly strip (`/h` in the axis, per column the summed rise scaled to the max, `▁`..`█`, in
   the colour of the column's largest model). `legend(&Chart) -> Vec<(String, Ink)>` (model name and total,
   Elsewhere, Measured, Forecast), `title(&Chart, tz)` (`By model · Dec 3 – Dec 10` or `Earlier · ...`),
   `readout(&Chart, column, tz) -> String` (the app's tooltip in a line: time, each model's cumulative and
   `+x.x` that hour, Claude Code here, With elsewhere, Measured). Unit tests on a synthetic history at plot
   widths for 80 and 120 columns: layer order bottom-up, elsewhere on top, a reading glyph where expected,
   forecast only in the current window, labels not overlapping, strip heights, a window with no data.
   Check: `cargo nextest run -p claude-tui usage_chart`, lint.
3. **The screen** (`usage_ui.rs`). Replace the limit's `ProgressBar` by a one-row canvas meter: the fill in
   the level's tone, the projected part `▒` up to expected, `│` at expected, `┃` at even pace in
   `--foreground`. Add the blocks: the pace card under the limits (heading `Forecast`, three lines of two
   `key value` pairs padded to fit 80 columns; `No forecast.` without one), the chart (title line, a legend
   line of coloured `■ name pct` spans that wraps, the canvas 12 rows high growing to the width, the readout
   line when the cursor is on), `Projects` (name, pct, a bar of up to 20 cells against the largest; `No usage
   in this window.`). Keys `[` `]` `h` `l` Left Right in `UsageScreen::key`, hints `[ ] window`, `h l
   readout`. `ui.rs` untouched (keys already go to `UsageScreen::key`). Check: build, lint, existing tests.
4. **Tests** (`crates/claude-tui/tests/usage.rs`, `tests/common/mod.rs`). A fixture variant whose store
   holds history (ingest the fixture transcripts with `Store::ingest`, insert a few snapshots with
   `Store::insert` for readings) and whose state can be edited (an `excluded` model). At 80 and 120 columns:
   the chart's axis and title, the legend, the pace card's rows, the even-pace text and mark (a `┃` in the
   meter row), the projects list, the excluded note, `[` to an earlier window (title `Earlier`, no Forecast
   in the legend), `h` showing a readout; no line wider than the terminal. Check: the whole `claude-tui`
   test run, lint.

Built by a `coder`, one step at a time in one worktree: all four steps write code, and the spec above
leaves it no design decisions.

## Findings

- 14:30 step 1 (03dbd5f): even pace, expected mark, excluded note, `pace_facts`, `project_rows`; 17 `usage_text` tests pass. Pace is measured against the view's `generated_at` (the app uses `NOW` there too); a blocked limit's `until` wins over its `resets_at`, as in the app's `evenPace`.
- 14:50 step 2 (a7e51a1): `usage_chart.rs`, 13 tests at canvas widths 76 and 116. A cell is `Cell { ch, ink, bg }` (two layers in a block need a background), `paint` and `readout` also take the time zone and the plot width. Where three or more layers share a cell only the bottom and top show, and a stack top inside a cell takes the top layer's colour: a half-cell blur at layer joins, accepted. Readings and the y labels round to rows over `rows - 1`, the areas over `rows * 8` eighths: up to half a row apart, accepted.
- 15:20 step 3 (9e760da): the screen in `usage_ui.rs`. The meters are one-row canvases (fill as background in
  the tone colour, `▒` projected, `│` expected, `┃` even pace); the pace card is three lines of two pairs; the
  chart canvas is 12 rows (10 plot, day names, the `/h` strip). The screen is now taller than 40 rows with one
  account, so the two older tests that wait for the sessions table got 90-row terminals (the table stays last,
  as before; the app has hubs last). The `view!` macro wants `Send` closures, so the time zone and the limit
  ride in `state(Some(..))` signals.
- 15:20 step 4 (d9dd8a6): `start_with_usage_history` ingests the fixture transcripts and inserts three snapshots;
  three tests at 80 and 120 columns (each part, the window keys, the readout). Found: the fixture shifted the
  transcripts against the unrounded reset while the hub rounds the reset to the minute, so a row near the
  window's edge moved in and out with the wall-clock second (a project share of 3.4% one run, 6.1% the next);
  the shift now uses the rounded reset.
- 15:24 a34abe3 (mine): the legend marks Elsewhere, Measured and Forecast with the glyph the chart draws them
  with (`▒`, `•`, `·`) instead of `■`; the readout test renamed, since it checks `h` only.
- Choices for the terminal: blocks over braille (the design above); accounts stacked, one window offset for all;
  the app's hover tooltip became a keyboard cursor with a readout line under the chart; the chart's x axis
  shows day names only (no grid lines); the hourly strip is one row, coloured by each column's largest model.
- Open: not looked at by eye in colour or on a live hub; `l` and Right are not covered by a test.
