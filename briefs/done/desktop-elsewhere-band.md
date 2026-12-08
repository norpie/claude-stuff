# Brief: draw "elsewhere" as its own band on the usage window's model chart

Role: worker. Branch: `worktree-desktop-elsewhere-band` from `main`. Files it may touch:
`crates/claude-usage/src/view.rs` and what it needs from `predict.rs`/`daemon.rs`/`state` to expose the series
(no change to how anything is fitted), `crates/claude-usage/tests/`, `crates/claude-usage-app/` (`ui/`, `src/`),
`design/usage-window/`, `docs/code.md` (the claude-usage and claude-usage-app parts), this brief.
`crates/claude-tui/` is another worker's.

## The symptom

The usage window's "This window, by model" chart stacks each model's usage (logged tokens × the model's
weight × the fitted scale, `view.rs` ~115) under the API's measured line. The stack falls short by what the
daemon calls `elsewhere`: usage the limit counted that the logs on the sharing machines don't explain. On
12-08 that was 7.0 of 67 points (`usage_now`). The user uses claude.ai chats, which land there. Today
elsewhere shows only as a figure in the side panel (`ui/app.js:489`). The user wants it on the graph.

What has to exist: an "Elsewhere" series in the view's history (per step, in the same unit as the models),
drawn as its own band on top of the model stack in a neutral colour, with its own legend entry and total
like the models', and in the hover readout. The stack plus elsewhere should meet the measured line, up to the
API's whole-percent rounding.

## The evidence

- `predict.rs` `calibrate_elsewhere` (~530) fits an elsewhere value at each calibration point
  (`ElsewherePoint`: `at`, `percent`, `lower`); `daemon.rs` ~319/365 carries `elsewhere` into the state. Find
  whether the per-point series reaches `state.json` or the store; if only the latest figure does, expose the
  series (preferred: from the state the daemon already writes) rather than re-fitting in the view.
- Between points, elsewhere is a step or a ramp; choose what matches how it was fitted and say why.
- The past windows on the chart (the ‹ › arrows) need it too where the data exists; where it doesn't, no band
  rather than a guessed one.
- `design/usage-window/` renders the same `ui/` files on exported data, for looking at it in a browser.

## What was ruled out, and how

Nothing tried yet.

## What a good answer looks like

Tests on the view's series (the band's values at known readings, zero where there is no fit). Screenshots
of the window (or the design page on a fresh export of real data) in light and dark, current and a past
window, in the brief. The look follows the window's palette (`plans/desktop.md` decision 11): the band must
read as "not a model". Lint and tests pass; `nix build .#claude-usage` passes.

## Steps

Written 17:57. What the code does now: the per-reading series exists only inside
`predict::forecast_with_resets` (`calibrate_elsewhere` returns an `Elsewhere` with one `ElsewherePoint` per
reading over the 8 weeks of `HISTORY`); only the current window's last value reaches `state.json`
(`forecasts.weekly_all.elsewhere`), and nothing reaches the store. So the series is exposed from the state.

Between points it is a ramp: `Elsewhere::added_to`, which is how the predictor itself feeds elsewhere into the
profile and the pace, spreads each rise evenly over the time since the reading before it (or since the
series' start). The band does the same, so what is drawn is what the forecast counts. Falls of the fitted
value (the `min(percent)` cap after a partial reset) are skipped there, and are skipped here too.

1. **predict: the rises.** `crates/claude-usage/src/predict.rs`, `src/predict/limits.rs`,
   `tests/predict_elsewhere.rs`. A `pub struct ElsewhereRise { from, at, percent }` (serde) and
   `Elsewhere::rises()`: each positive increase, with the span `added_to` spreads it over. `added_to` is
   rewritten on `rises()` with no change in what it returns. `pub fn elsewhere_series(readings, usage, spec,
   resets, now) -> Option<Elsewhere>` (= `calibrate_elsewhere(..).map(|(_, e)| e)`). `limits::LimitForecast`
   gets `elsewhere: Option<Elsewhere>` from that call with the same arguments as its forecast, so it exists
   also when the limit is blocked. No change to fitting. Check: the existing predict tests pass unchanged; a
   new test in `predict_elsewhere.rs` on its stretch-of-remote-usage case: the rises in the current window sum
   to `Projection::elsewhere` (within 1e-9), lie inside the window, and are empty with no remote usage.
2. **daemon: the series in `state.json`.** `src/daemon.rs`, `tests/daemon.rs`. `Forecasted.elsewhere` and
   `State.elsewhere: Vec<ElsewhereRise>` (`#[serde(default)]`, no version bump): `weekly_all`'s rises over
   the history, oldest first, empty without a fit. The store-reading part of `Poller::forecast` becomes a pub
   `daemon::forecast_from_store(store, latest, now, warnings)` so an example can refit a copy (step 4). Check:
   a daemon test where the readings run ahead of the logged tokens gets non-empty `elsewhere` in the written
   state; a state.json without the field still reads; lint and tests.
3. **view: the per-step series.** `src/view.rs` (tests in its `mod tests` or `tests/view.rs`).
   `History.elsewhere: Vec<f64>`, same length and steps as a model's `values`: each rise spread evenly over
   `[from, at]` and binned by overlap with each step, clipped to `[History.from, min(now, end)]`; all zeros
   (or empty) when `unit` is `usd` or there are no rises. Check: tests with known rises: a rise inside one
   step, one across three steps (split by overlap), one before `from` (dropped), no rises (all zero); the
   sum over a window equals the rises' sum in it.
4. **the window: the band.** `crates/claude-usage-app/ui/app.js`, `ui/style.css`,
   `crates/claude-usage/examples/view_export.rs`, `design/usage-window/export.sh`. In `windowData` an
   elsewhere row built like a model's (hourly, cum) when its total in the window is >= 0.05, drawn last on
   top of the stack in a neutral colour (`--elsewhere`, from the ink greys, with a light diagonal hatch so it
   reads as "not a model"), its own legend entry with its total after the models, a row in the hover readout
   (above the models, with the "Claude Code here" total unchanged and a new total with elsewhere beside the
   measured value), and a segment in the hourly strip. The y-max counts it. `view_export --refit` recomputes
   the state's forecasts from a copy of the store with `forecast_from_store` (for a state.json written by a
   daemon from before step 2), so the design page can show real data. Check: the design page on a fresh export
   (copy of the live dir, refit) in light and dark, current and a past window, screenshots in the brief; the
   stack plus band meets the measured line within about a percent.
5. **Wrap-up** (me). `docs/code.md` (claude-usage, claude-usage-app parts), the brief's Findings, `nix build
   .#claude-usage`, lint and the workspace tests.

Who builds: steps 1-4 write code, so they go to a `coder` (the rule for three or more), resumed step by
step; step 5 and the screenshot runs stay with me.

## Findings

- 17:58 A copy of the live state for the runs: `/tmp/elsewhere-band/live/` (`state.json`, and `usage.db` through
  SQLite's backup API from the live file opened `mode=ro`). Its `weekly_all`: current 67.0, elsewhere 7.03.
- 18:02 Step 1 done (`a5ec027`): `ElsewhereRise`, `Elsewhere::rises`, `elsewhere_series`,
  `LimitForecast.elsewhere`; `added_to` rewritten on `rises` with the same output. claude-usage tests
  175/175, lint clean.
- 18:15 Step 2 done (`d486eac`): `State.elsewhere` (weekly_all's rises, serde default), `forecast_from_store`
  factored out of `Poller::forecast`. Daemon tests 26/26. Workspace run: 1119/1120 with `--no-fail-fast`;
  claude-notify timing tests (`answer_waits_for_a_reply`, once `nothing_open_ends_at_once`) failed under the
  parallel load, a different one per run, and passed 129/129 run alone. Not this change's (nothing there reads
  claude-usage); left for the lead.
- 18:16 Step 3 done (`13cfb40`): `History.elsewhere` per step through `view::bin_rises` (rises spread over
  their span, binned by overlap, clipped to `[from, min(now, end)]`; zeros in `usd`). claude-usage 182/182.
- 18:20 Step 4 done (`83c18dd`): the band in `ui/app.js` and `ui/style.css` (`--elsewhere` #A29D90 light,
  #8E8A7F dark; a 45° hatch over a 10% tint, dashed edge), its legend entry and total, a strip segment, and
  "Elsewhere" and "With elsewhere" rows in the hover readout; `view_export --refit`.
  On the live copy, refit: 93 rises over the 8 weeks, the band sums to 7.07 over the current window, equal to
  `forecasts.weekly_all.elsewhere`; models 60.42 + 7.07 = 67.50 against current 67.01 (whole-percent
  readings). At Mon 06:00 the readout gives 46.4 here, 51.2 with elsewhere, 51 measured.
- 18:20 Screenshots of the design page on that export (headless Chrome, 560 × 700, driven by a `shot.js`
  kept outside the repo in `/tmp/elsewhere-band/page/`), in `briefs/done/desktop-elsewhere-band/`:
  `shot-light-0.png` and `shot-dark-0.png` (the current window), `shot-light-1.png` and `shot-dark-1.png`
  (Nov 26 – Dec 2, band 7.5%), `shot-light-hover.png` (the readout). The band reads as grey hatching, apart
  from the model colours. In the past window it's thin against the 200% scale. That window's 200% stack and the
  measured line falling to 0 on Monday come from an early reset, which the view splits only in the current
  window (as before this change).
- Open: the light `--elsewhere` (#A29D90) is close to `--m-other` (#8F8C83), the colour of a model outside
  the five known ones. The hatch keeps them apart on the chart, but not in the strip, where both are solid.
- 18:25 Step 5: `nix build .#claude-usage` passes. Lint is clean. Workspace tests: 1124/1126. The two failures
  are claude-notify timing asserts under the parallel load: `ask.rs:335` (`answer_waits_for_a_reply`,
  elapsed < 3 s) and `wait.rs:167` (`nothing_open_ends_at_once`, elapsed < 5 s), the same ones the coder saw.
  `-p claude-notify` alone: 129/129. This branch doesn't touch that crate; left for the lead.
- Not done: the real window (Tauri) wasn't opened, since the user's window is up; the design page renders the
  same `ui/` files. The live `state.json` has no `elsewhere` until the daemon runs this build; until then the
  window shows no band (the field defaults to empty).
