# Brief: window C's test of the 12 h prior, and the forecast's spread (`usage` stage 4)

Role: worker. Branch: `worktree-usage-spread` from `main`. Files it may touch: `crates/claude-usage/` (the
predictor in `src/predict*` and its tests, `examples/`), `briefs/usage-spread.md`, log lines in
`plans/usage.md`.

## Where it stands

Done, 03:55 on 12-23 (steps 1 to 3; Findings has the numbers).

- The 12 h prior doesn't win on C and D, so the default stays at 24 h.
- The spread is now 31 points times the square root of the share of the window left. At reset it covers 68% / 96%
  within 1 / 2 spreads over A, B and C, against 52% / 80% before. It was fitted on those windows; the test on data no
  fit has seen is D at its reset.
- Stage 4's exit is not met in full: Findings, 4.
- Open: rerun once D has ended (12-23 23:00Z), with the command at the end. The daemon needs a rebuild and restart.

## What has to exist

Read `plans/usage.md` (stage 4 and the log from 12-07 on), then the end of `briefs/usage-backtest.md` (the
variants table and "Spread").

Stage 4's exit is "better than linear on the API samples": met at +6 h and +24 h, not at reset. Two things
were left for later data, which now exists: window C (12-09 23:00Z to 12-16 23:00Z) and window D (12-16 to
12-23 23:00Z, nearly complete; it includes the promotion's half-rate span from 12-21 19:00Z).

1. **The 12 h prior on fresh windows.** `examples/db_backtest.rs`, default against `--prior 12`, on C and D,
   on a copy of the live database (the brief says how to copy it safely). It was picked after seeing A and B,
   so C and D decide it. Change the default only if it wins there.
2. **The spread.** Within 1 / 2 spreads the forecast held 47% / 59% of the time; with one to three days left
   it claimed ±2 to 13 points against errors of 16 to 27. Make the spread honest: calibrated on the past
   windows (aim near 68% / 95%), checked on the window left out.

Write the numbers into this brief and a log line into `plans/usage.md`. Say whether stage 4's exit is met.
The daemon needs a rebuild and restart for a predictor change; say so in your report.

## Steps

1. **The spread and its upper path** (`src/predict.rs`, `src/predict/backtest.rs`, `src/daemon.rs`, `src/mcp.rs`,
   `examples/backtest.rs`, `tests/`; all under `crates/claude-usage/`).
   - `Params` gets `spread: f64`, default 31.0: one standard deviation of a forecast a whole window ahead, in percent
     of the limit. The deviation `ahead` seconds from now in a window of `w` seconds is
     `spread * sqrt(ahead / w)` (0 for `ahead <= 0`): one function, used for all of the below.
   - `Projection.spread` is that at the reset, whatever the method (profile, borrowed, linear). Remove
     `residual_spread`, `DEFAULT_RELATIVE_SPREAD`, `RELATIVE_FLOOR` and `Projection.residuals`; fix the comments
     that describe them, the module doc's step 4 included.
   - `upper_crosses_at` is when `level(t) + deviation(t - now)` first reaches 100, `level` interpolated along
     `path`. Step at most an hour at a time within a path segment, since a linear path has only two points and the
     deviation is curved; interpolate linearly inside the step. `Core::crossing` loses its `factor`.
   - `state.json` keeps `residuals` with `#[serde(default)]`, always written 0, documented as there only for
     readers from before this change, which can't parse a forecast without it. `usage_now` drops
     `spread_from_past_windows`, and the low end of `expected_range` is at least `current`, since usage doesn't fall.
   - `backtest::Ahead` gets `spread`, the deviation at its horizon.
   - Tests: replace the two that assert on `residuals` or a relative spread (`tests/predict.rs:270` and
     `one_week_far_above_its_forecast_...`) and the one in `tests/predict_scoped.rs:164`. New ones: the spread is 31 a
     whole window ahead and half that with a quarter of the window left; an unused limit (no usage for days, the
     projected rise near 0) still has it; the upper crossing exists when expected + spread is over 100 and expected is
     not, and the upper level at it is 100; an old `state.json` forecast with `residuals` and one without both parse;
     the range's low end is never under `current`.
   - Check: lint and `cargo nextest run -p claude-usage`, both through `workflow-lock --build nix develop -c`.
2. **The backtest shows it** (`examples/db_backtest.rs`). `--spread S` adds a variant with `Params.spread = S`. The report
   prints a coverage row (within 1 / 2 spreads) for +6 h, for +24 h, per whole day left at reset, and, for a
   window still running, for the forecasts of the last whole hour read (`to_last`). Update the doc comment.
   Check: lint, and it runs on `/tmp/usage-spread/usage-1223.db`.
3. **Runs, notes** (no code): the spread left out per window, D as the window no fit has seen, into Findings;
   the log line and checkboxes in `plans/usage.md`; `workflow-land --check`.

Who builds: a `coder` takes 1 and 2, since they are written out here and touch eight files; 3 is runs and
reading them, so the worker does it.

## Findings

Data: a backup of the live database at 03:35 on 12-23 (`/tmp/usage-spread/usage-1223.db`, readings to 12-23 01:33Z). C
ended at 100% (all models) and 5% (Fable). D is at 83% and 1%, 22 hours before its reset, so it has no at-reset
score yet: "D" below scores the forecasts of 12-23 01:00Z made a day or more before.

**1. The 12 h prior.** MAE, predictor with the 24 h default / with 12 h / linear:

| limit | C at reset | D, forecast of 12-23 01:00Z | C +24 h | D +24 h |
|---|---|---|---|---|
| all | 22.4 / 23.8 / 27.7 | 7.0 / 8.8 / 14.5 | 5.5 / 5.8 / 7.2 | 5.0 / 5.1 / 6.9 |
| Fable | 11.9 / 7.3 / 4.1 | 9.0 / 6.1 / 1.0 | 3.5 / 2.3 / 0.6 | 2.8 / 1.9 / 0.0 |

It loses on all models in both windows and wins on Fable in both, so it isn't a win there and the default stays at
24 h. On Fable 12 h has been better at reset in A, B and C, and in D so far; a shorter prior for scoped limits only is
a possible next variant, but it would be picked after seeing all four windows.

**2. The spread, before.** Within 1 / 2 spreads at reset: all models A 61 / 80, B 46 / 57, C 31 / 61; Fable A 78 / 86, B 1 / 99,
C 97 / 98. It was a share of the projected remaining rise, taken from past windows' relative errors. The forecast's
common error is a rise projected too low, and then the spread shrinks with it: B's all models at one to two days
left had 14 points projected, ±2.9, and an error of 21.

**The form.** Ten one-parameter forms were fitted on the six window-and-limit pairs of A, B and C, weighted equally, and
then on two windows and scored on the third (`/tmp/usage-spread/fit.py`, hourly points). Close together were
`c * sqrt(days left)`, 68 / 95 on all at c = 11.8, and `c * remaining rise`, 68 / 98 at c = 0.84. The second fails where the
first doesn't: B's Fable gets 4% within one spread, and the last day of B's all models 0 / 45 against 0 / 95. So the
spread is the square root of the time left, 11.8 points a day, or 31 over a whole window. Hourly points in a window share
one outcome, so this rests on six outcomes, not a thousand points.

Fitted without the window it is scored on, within 1 / 2:

| left out | c | all | Fable |
|---|---|---|---|
| A | 13.8 | 93 / 99 | 92 / 100 |
| B | 9.7 | 41 / 92 | 48 / 71 |
| C | 11.5 | 43 / 98 | 89 / 99 |

**3. The spread, after** (`038e5cd`, `de2e040`; the error rows are identical to before, as only the spread changed).
Default parameters, within 1 / 2 spreads:

| limit, window | at reset, before | at reset | +6 h | +24 h |
|---|---|---|---|---|
| all A | 61 / 80 | 93 / 100 | 71 / 98 | 71 / 90 |
| all B | 46 / 57 | 45 / 100 | 97 / 100 | 98 / 100 |
| all C | 31 / 61 | 43 / 99 | 88 / 100 | 85 / 100 |
| all D | - | - | 96 / 100 | 98 / 100 |
| Fable A | 78 / 86 | 84 / 100 | 66 / 81 | 42 / 83 |
| Fable B | 1 / 99 | 54 / 76 | 99 / 100 | 83 / 100 |
| Fable C | 97 / 98 | 90 / 100 | 100 / 100 | 100 / 100 |
| Fable D | - | - | 100 / 100 | 100 / 100 |

The mean at reset is 68 / 96, by construction. Window by window it is uneven: in B and C the all-models outcome was mostly
between one and two spreads away, with nothing within one spread at 0 to 3 days left in B, because the error there is a
steady underestimate, which a spread can't fix. D, which no fit saw, was covered 100 / 100 (all) and 99 / 100 (Fable)
for the forecasts of 12-23 01:00Z made a day or more before: wide enough, and wider than that window needed. It
is also too wide at +6 h and +24 h in most windows, which only affects the upper crossing's time.

The wider spread shows in what people read: `could reach 100% around ...` in the waybar tooltip and
`reaches_100_at_upper` in `usage_now` will appear more often. The advice doesn't use the spread. The chart in
`crates/claude-tui/src/usage_chart.rs` needs no change (read, not run): it keeps its band between the current percent
and 100, and draws the edges as straight lines.

**4. Stage 4's exit** ("better than linear on the API samples"), MAE predictor / linear:

| | A | B | C | D so far |
|---|---|---|---|---|
| all, at reset | 7.7 / 7.7 | 13.2 / 10.1 | 22.4 / 27.7 | 7.0 / 14.5 (at 12-23 01:00Z) |
| all, +24 h | 10.2 / 21.1 | 4.2 / 9.0 | 5.5 / 7.2 | 5.0 / 6.9 |
| Fable, at reset | 6.5 / 1.9 | 30.7 / 31.9 | 11.9 / 4.1 | 9.0 / 1.0 (at 12-23 01:00Z) |
| Fable, +24 h | 14.5 / 14.5 | 7.7 / 14.0 | 3.5 / 0.6 | 2.8 / 0.0 |

Not met in full. All models: met at +6 h and +24 h in all four windows; at reset one tie, one loss, one win, and
ahead in D so far. Fable: it loses to linear at every horizon in C and D, where Fable was hardly used and the
forecast keeps expecting it, so the earlier "met at +6 h and +24 h" no longer holds for it.

**Rerun after 12-23 23:00Z**, on a fresh copy made as in `briefs/usage-backtest.md`:

```
nix develop -c cargo run --release -p claude-usage --example db_backtest -- <copy> --prior 12
```
