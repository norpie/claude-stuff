# Brief: the daemon's scale fits about 10% low, and calls the rest "elsewhere"

Role: worker. Branch: `worktree-usage-scale` from `main`. Files it may touch: `crates/claude-usage/src/predict.rs`,
`src/predict/`, their tests, the examples, this brief.

## Where it stands

Not started. The evidence below is the lead's, from 00:16 on 12-10.

## The symptom

At 12-09 22:30Z the daemon's forecast put 10.6 of the week's 98% under `elsewhere` (7.4 points when
`reflections/2026-12-09-usage-week.md` was written). Nothing else used the plan: the API's breakdown has 100% on
Claude Code in every reading, mars used 0.2 points, and venus was off all week (the user).

## The evidence

Data: `/tmp/usage-backtest/usage-1210.db`, a copy of the live database (make a new one with the command in
`briefs/usage-backtest.md` if it's gone). Window A is 11-29 23:52Z to 12-02 23:00Z, B the week after it. The
scripts are in `briefs/usage-scale-low/` (numpy and scipy; run them from that directory). They fit the percent at
each step of `weekly_all` against the logged tokens at list price, with Fable on its own scale.

| | scale (% per $) | Fable factor | unexplained at B's end |
|---|---|---|---|
| plain fit, A / B | 0.0263 / 0.0265 | 1.86 / 1.54 | 1.5 points |
| the daemon (`forecast_db`, 12-09 22:30Z) | 0.0237 | | 10.6 points |

The plain fit's scale from B predicts the week to within 0.4 points (rms) with a constant offset, so the logs
do account for the usage. The daemon prints `at least 0.0` beside its elsewhere: its own lower bound doesn't
require any. The log of 12-04 20:56 in `plans/usage.md` already names a low bias from the fit's tolerance, and
three earlier faults of this fit are recorded there and in `briefs/done/m1-pace.md` item 6.

**Cache reads.** A second finding, separate from the first. The readings fit better with cache reads at about a
third of list price (0.033 of the input price instead of 0.1; 0.025 to 0.04 fit about as well): rms in A
0.48 → 0.24, in B 0.43 → 0.17, and the Fable factor then agrees between the windows (1.77 and 1.76). These are
fits to cumulative counts in two windows, so the figure is approximate.

## What was ruled out, and how

- Other surfaces and machines: above.
- The read weight as the cause: with 0.033 in `Weights::default()` the daemon's elsewhere at 12-09 22:30Z is
  9.9 points instead of 10.6, and 9.2 instead of 7.5 at the end of A.
- The read weight as a way to better forecasts: the backtest's MAE moves by 0.2 points or less, except
  Fable at reset in A (7.2 → 6.0) and at +24 h (14.7 → 14.3).

## What a good answer looks like

1. The mechanism in `fit_stretches` and the scale-and-level rounds that leaves the scale low, shown on this data.
2. A fix that brings the elsewhere at B's end to about 2 points or less, and still finds real outside usage:
   a test with a known outside stream added to the readings.
3. The backtest (`db_backtest`) no worse than in `briefs/usage-backtest.md`.

The cache-read weight isn't part of this: it changes the split in the spend views, and the user decides it.
