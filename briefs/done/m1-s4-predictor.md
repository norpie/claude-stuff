# Brief: milestone 1 stage 4, the predictor and its backtest

Role: worker. Branch: `worktree-m1-predict` from `main`. Files it may touch: `crates/claude-usage/src/predict.rs`
(and submodules under `src/predict/` if it grows), `crates/claude-usage/tests/predict*.rs`, new fixtures under
`crates/claude-usage/tests/fixtures/predict/`, and new files `crates/claude-usage/examples/backtest*.rs`. Another
worker is on stage 2 (`src/store.rs`, `src/daemon.rs`, `src/lib.rs`, `src/main.rs`, the Cargo files) at the
same time; don't touch those, nor `src/api.rs` or `src/jsonl.rs`. If you need a dependency, write why in
Findings and work without it, or stop and report.

## The symptom

What has to exist at the end: a predictor that, per limit, gives the expected percent at the reset, when it
crosses 100% if it does, a spread, and a daily budget; and a backtest comparing it with the linear pace. The
design is in `plans/MILESTONE1.md` ("Prediction design", decisions 4, 6 and 7). Read it first.

## The evidence

- Inputs, as plain types so the predictor has no I/O: API readings (from `api::Snapshot`: time, per limit
  `percent`, `resets_at`, plus `breakdown`) and token buckets (`jsonl::Bucket`: UTC minute, model, `Counts`
  with input, output, cache write 5m and 1h, cache read). Stage 2 stores the readings in SQLite; you get them
  as a `&[...]`.
- Real data now: `nix develop -c cargo run --release --example jsonl_totals` reads `~/.claude/projects` (98
  files, 22.7k responses, from 2026-11-01). Models seen: claude-opus-5-5, claude-fable-5-1, claude-fable-5-2,
  claude-haiku-5-5, claude-sonnet-5-5. Cache reads dominate raw counts (4.2B of 4.2B+85M), so the weights
  matter.
- API readings so far (no daemon has run yet): 2026-11-29 ~20:05 `weekly_all` 76; 20:16 77,
  `weekly_scoped` (Fable) 100. Both reset 2026-12-02T22:59:59Z; the window started 2026-11-25T22:59:59Z
  (`seven_day_breakdown.window_started_at`), and the breakdown says Claude Code is 100% of usage, 77% of the
  limit. `weekly_scoped_shares` says the Fable limit's allowance is 50% of the weekly. That is one solid
  calibration point today: weighted JSONL tokens from the window start to 20:16 equal 77% of `weekly_all`,
  and Fable tokens equal 100% of the Fable limit. Weekly windows are 7 days; past ones end at the same
  weekday and time (assume so, and check it against the token history for gaps that look like resets).
- Not known: the plan's real weights. Start from API price ratios per token kind (input 1, output 5, cache
  write 5m 1.25, cache write 1h 2, cache read 0.1) and relative per-model prices (look up the current list
  prices; the `claude-api` skill has them), fixed, and fit one scale per limit (decision in the plan). Say
  in Findings how well the one calibration point and the readings that come in later pin it down.
- The decisions in the plan: API increments the JSONL can't account for (the breakdown's non-Claude-Code
  rows, or other machines) are unattributed usage, kept out of the scale fit.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- `predict.rs`: calibration (scale per limit from readings and buckets), the hour-of-week usage profile
  with recent weeks weighted more, the intensity of the current window, and the projection to the reset
  with a spread from past weeks' residuals, the 100% crossing time, and percent per remaining day that lands
  at 100%. Pure functions with the current time passed in. An at-100% limit is reported as blocked until
  its reset (decision 7).
- The backtest as a function that takes readings and buckets and replays windows: at points through each
  window (every 6 hours, say), predict the end-of-window percent from what was known then, and compare with
  the actual end, for the predictor and for the linear pace `percent * window / elapsed`. Report mean
  absolute error and how it changes with time into the window. It has to run on API readings (the exit,
  once the daemon has a week of them) and on JSONL-derived percent (the sanity check, available now).
- `examples/backtest.rs` runs the JSONL replay on the real `~/.claude/projects` with the calibration point
  above and prints the comparison; paste it in Findings with what it says and doesn't. The windows so far
  are few (about 3); say what that allows.
- Tests on synthetic data: a known scale is recovered; a steady user gets about what linear gives; a quiet
  start followed by heavy use projects higher than linear; a blocked limit; a window with no history.
- Lint and `nix develop -c cargo nextest run --workspace` pass.

## Findings

Worked on branch `worktree-agent-a52b1300a6aabc4ee` (the harness named it; the brief said
`worktree-m1-predict`). Code in `47c040f`. Only the files the brief lists were touched.

### What there is (20:31)

`src/predict.rs`, pure, `now` passed in:

- `Weights` (default: kinds at input 1, output 5, write 5m 1.25, write 1h 2, read 0.1; models by input
  list price: Opus 5.5 $4, Fable 5.2 $8, Fable 5.1 $10, Sonnet 5.5 $2, Haiku 5.5 $0.10, family fallbacks).
  A weighted unit is a dollar at list price, so a scale reads as "1% = $X".
- `Scope` (all models, or a model substring such as `fable` from the scoped limit's display name),
  `Usage` (per-minute prefix sums for one scope, plus `coverage_start`, from when the history is
  complete), `Reading` (time, percent, reset, the breakdown's non-Claude-Code percent when known) and
  `readings(&[Snapshot], kind, model)` to get them from stage 2's stored snapshots.
- `calibrate`: one scale per limit, least squares through the origin of attributed percent against
  usage since the window start. Attributed means minus the breakdown's other rows, or, with no
  breakdown, minus increments that came with no tokens in the half hour before them. Readings at 100%
  are left out of the fit; if they are all there is, the earliest gives a lower bound
  (`lower_bound_only`).
- `forecast(now, spec, readings, usage, params) -> Option<Forecast>`: `Blocked { until }` when the last
  reading in the current window is at 100% (decision 7); else a `Projection` with `current` (last reading
  plus calibrated tokens since), `expected_at_reset`, `spread` with the number of residuals it comes from,
  `crosses_at`, `daily_budget` (percent per remaining day that lands at 100), `method` (`Profile` with the
  windows and intensity, or `Linear` when there is no history), the calibration and the unattributed
  percent. `None` with no reading at all.
- Profile: per hour of the window from the complete past windows inside the coverage, window k back
  weighted 0.5^((k-1)/2), smoothed ±3h, then mixed 0.2 hour-of-window, 0.4 hour-of-day, 0.4 flat.
  Intensity: (recent-weighted actual + prior) / (recent-weighted profile + prior), half-life 48h, prior
  24 hours of average profile usage. Remaining = intensity × profile over the rest of the window.
- Spread: past windows replayed at the same point into the window with only what was known then; the RMS
  of their relative error in the remainder, times this window's expected remainder. With no residual it
  is half the remainder.

`src/predict/backtest.rs`: `replay(readings, usage, spec, params, step, end_slack)` forecasts every
`step` through each window that has a reading within `end_slack` of its end, against the linear pace
`percent * window / elapsed` from the last reading; both capped at 100. It works the same on stored API
readings and on `synthetic_readings(usage, scale, ends, spec, every)` (floored, capped JSONL-derived
percent). `score` and `score_by_hours` give the MAE.

Tests (`tests/predict.rs`, 15): weights and scope; a scale recovered within 3% from floored readings;
unattributed increments kept out (scale recovered, 10% reported unattributed); breakdown subtraction;
capped-only readings as a lower bound; blocked until the reset, and not blocked by last window's 100;
no history gives linear (expected, crossing time and budget checked exactly); no readings gives `None`;
a steady user within 3% of linear with a narrow spread; a quiet start then heavy use above linear with
intensity over 1.2; usage and readings after `now` don't change the forecast; readings from the saved
fixture; the replay of steady use. Lint passes; `cargo nextest run --workspace`: 35 passed, 0 skipped.

### The backtest on the real logs (`cargo run --release --example backtest`, 20:31)

Calibration: the 20:16 CET (19:16Z) reading, weekly_all 77 with the breakdown at 100% Claude Code,
Fable 100.

```
weekly_all: $2290 at list price since 2026-11-25T22:59:59Z -> 1% = $29.74
weekly_scoped (Fable): $1017 at list price since 2026-11-25T22:59:59Z -> 1% = $10.17 (at 100%: scale is a lower bound)

Per model since the window start, at list price:
  claude-fable-5-1     $   293    9.9%  (cache reads $113; ...)
  claude-fable-5-2     $   724   24.4%  (cache reads $470; ...)
  claude-opus-5-5      $  1272   42.8%  (cache reads $879; ...)
  (haiku, sonnet: $0)

Fable tokens at the weekly_all scale: 34.2% of the weekly limit (API weekly_scoped_shares says 50)

Weekly windows, JSONL-derived percent at the weekly_all scale (and Fable's):
  2026-11-25 .. 2026-12-02: all   78.6%  fable  100.0%  (in progress)
  2026-11-18 .. 2026-11-25: all    2.2%  fable    0.0%
  2026-11-11 .. 2026-11-18: all   12.7%  fable    0.0%
  2026-11-04 .. 2026-11-11: all    8.4%  fable    0.0%
  2026-10-28 .. 2026-11-04: all    2.1%  fable    0.0%  (partial history)

== weekly_all: replay of 3 complete windows ==
  window ending 2026-11-11: actual   8.0%  MAE predictor   4.1  linear   4.1  (27 points)
  window ending 2026-11-18: actual  12.0%  MAE predictor   3.0  linear   4.2  (27 points)
  window ending 2026-11-25: actual   2.0%  MAE predictor   1.4  linear   1.8  (27 points)
  all: MAE predictor 2.8  linear 3.4  (81 points)
  by day into the window:
    day 1: predictor   5.7  linear   6.6
    day 2: predictor   4.6  linear   4.7
    day 3: predictor   3.3  linear   3.8
    day 4: predictor   1.9  linear   2.7
    day 5: predictor   2.0  linear   2.6
    day 6: predictor   1.0  linear   1.4
    day 7: predictor   1.0  linear   1.0
(weekly_scoped (Fable): no Fable use before this week, every point 0 against 0.)

== Forecasts now (2026-11-29T19:31Z) ==
  weekly_all: now 78.6%, at reset 131.5% ± 24.3 (2 residuals), crosses 2026-12-01T03:19Z, budget 6.8%/day, intensity 17.1
  weekly_scoped (Fable): blocked until 2026-12-02T22:59:59Z
  last Fable use 2026-11-29T18:06Z; Fable's share of the last 48h of usage: 52% (list prices)
  with Fable weighted 2.32x its list-price ratio (from the 50% share):
  weekly_all: now 78.0%, at reset 132.4% ± 22.5, crosses 2026-12-01T03:16Z
```

What it shows: on the three complete windows the predictor is a little better than linear (2.8 against
3.4 MAE, ahead on days 1 to 6). What it doesn't show: those windows ended at 2 to 12%, so the errors are
a few points on small numbers. There are three windows, all light and similar to each other, and the
current one is ten times heavier than any of them. That is enough to catch gross faults; it is not
enough to rank the predictor against linear, or to tune it. The first version (hour-of-week profile
alone, no prior) scored 15.4 against 3.4: one heavy day in an hour the sparse hour-of-week profile had
as idle gave intensities in the tens. `examples/backtest_points.rs` has the sweep over the shape mix,
half-life and prior (rows at 48h half-life):

```
weekly daily prior(h)  MAE pred  MAE lin
   1.0   0.0     0      15.36     3.36
   1.0   0.0    24       4.47     3.36
   0.2   0.4     0       4.08     3.36
   0.2   0.4    24       2.84     3.36   <- the defaults
   0.0   0.0    24       2.55     3.36   (flat shape)
   0.0   0.0    48       2.51     3.36
```

The flat shape scores best here because three sparse weeks show no hour-of-week pattern. I kept some
hour-of-day and hour-of-week shape for when the history has one, and didn't take the best corner: a
stronger prior toward the past level helps exactly when the past weeks look like the current one, which
this week doesn't. Retune on the API replay once it exists.

### The calibration

- One point pins the weekly_all scale for this week's model mix only: 1% = $29.74 at list price. The
  whole-percent reading adds ±0.5/77, under 1%. The 20:05 CET reading (76) isn't used, since its exact
  time isn't recorded. Because the weights are fixed, later readings refine the scale, but they can't
  correct the weights unless the mix changes.
- The Fable scale is a lower bound: the limit sits at 100, and the last Fable use was at 18:06Z, so 100%
  was reached at or before $1017 of Fable.
- **The relative model weights are off.** `weekly_scoped_shares` says Fable is 50 of the 77; at list-price
  ratios Fable is 34.2. List cache-read prices don't explain it (they lower Opus and Fable 5.2 alike, and
  the share stays near 34%; with cache reads at zero it reaches only about 40%). Fitting the two numbers
  gives Fable 2.32× its list-price weight relative to Opus, i.e. 1% = $47 of Opus. That matters now:
  Fable is blocked, so the rest of this week is other models, at $47 per percent rather than $29.74. The
  forecast barely moves with Fable reweighted (132.4 against 131.5) because the extrapolated recent usage
  is half Fable either way (open item 1).
- Past weeks: no JSONL-derived week reached 100%, so the token history shows no gap that looks like a
  reset to check the 7-day alignment against. The alignment is assumed from the API's
  `window_started_at`.

### Open

1. **Blocked scopes in the other limits' projection.** weekly_all extrapolates recent usage that is half
   Fable, which can't continue until the reset. Whether it moves to Opus (at a different weight) or stops
   depends on the user. One way: when a scoped limit is blocked, project weekly_all from the usage of the
   other models only, and say so in the tooltip. Not done; it needs a decision.
2. **The Fable-to-rest weight.** Parse `weekly_scoped_shares` (`used_percent_of_weekly`) in `src/api.rs`
   and store it. Then either fit a per-scope factor in `calibrate` (weekly_all as a sum of two scaled
   series) or set the factor from it. Without it, the weekly_all scale is right for this week's mix only.
3. The heavy-day response is damped: a day at 4× the profile after three idle days gives an intensity of
   about 1.4, from the 48h half-life and the prior. That is safe on these windows; whether it is too slow
   is a question for the API replay.
4. Wiring: the daemon (stage 2) keeps the readings and the buckets; the waybar module (stage 5) calls
   `readings`, `Usage::from_buckets` with `Scope::for_limit`, and `forecast` per limit. Set
   `coverage_start` from the store's first ingest or the oldest JSONL file, not the first bucket.
5. The session (5h) limit isn't modelled: `LimitSpec.window` is generic, but past windows are taken at
   fixed multiples of the window, which doesn't fit a window that starts at first use.
6. The exit (decision 6) waits on a week of API readings: then run `replay` on `readings(&snapshots,
   ..)` with an `end_slack` of about an hour and paste it into the log.
