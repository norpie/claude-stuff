# Brief: the daemon's scale fits about 10% low, and calls the rest "elsewhere"

Role: worker. Branch: `worktree-usage-scale` from `main`. Files it may touch: `crates/claude-usage/src/predict.rs`,
`src/predict/`, their tests, the examples, this brief.

## Where it stands

Mechanism found (Findings), spec written (Steps), code next. The work is on `worktree-usage-scale`, checked out in
`.claude/worktrees/agent-a0451177fa5c9a6ee`: the harness ties the worker to that directory. The evidence below is
the lead's, from 00:16 on 12-10.

Added by the lead between 00:17 and 00:21, the user's decision: cache reads count at a third of list price (0.033 of the input
price) when usage becomes percent of a limit. It comes after the scale fix, as its own commit (step 2), and
replaces the last paragraph of "What a good answer looks like". Figures labelled list price stay at 0.1.
`src/mcp.rs`, `src/spend.rs`, `src/view.rs`, `src/daemon.rs` and their tests are in scope for it.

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
(Decided since; see "Where it stands".)

## Steps

1. **The fit and the level** (`src/predict.rs`, `tests/predict_elsewhere.rs`).
   - Scale: no rounds. Cut each window's readings (between resets) into blocks of local usage worth about 5% of
     the limit, the size set from the plain fit through the origin. The cuts depend on usage only, never on the
     percent. Take the median of the blocks' percent per unit, weighted by usage with a block counting for
     at most one block size, so a window first read late can't outweigh the rest. Then pool the blocks within
     1.5 points of the median (both sides alike). With fewer than 3 blocks, the plain fit.
   - Level: at that scale, the level rises when the percent has gained more than 2 points plus 20% of the scaled
     local usage since a reference (the lowest point since the last rise), so a drift in how the limit counts
     tokens isn't taken for usage elsewhere, whatever it adds up to over a week.
   - Check: tests for a window first read late, and for a known outside stream on uneven usage, which
     fail before; `forecast_db` at both windows' ends; `db_backtest` against `briefs/usage-backtest.md`; known
     streams added to the real readings.
2. **Cache reads at 0.033 of the input price for limits** (`src/predict.rs`, `src/daemon.rs`, `src/mcp.rs`,
   `src/spend.rs`, `src/view.rs`, examples, tests). `Weights` gets a list form and a limit form; the state carries
   the cache-read weight its scales were fitted with, defaulting to 0.1 when absent, and readers use it.
   Check: an old state file's percents are unchanged and its `list_usd` too; the same runs as step 1.

Built by me: two code steps, both following from the analysis here.

## Findings

**Mechanism** (00:26; `forecast_db` at 12-09 22:30Z with the fit's points dumped, replayed in
`briefs/usage-scale-low/mech.py`). Reproduced: first fit 0.02575, then 0.02486, 0.02392, 0.02373, 0.02372;
elsewhere 3.2 at the first fit's scale, then 6.4, 9.9, 10.6. Two faults feed each other:

1. *The weights of the fit collapse onto one unrepresentative window.* A window's first stretch is fitted through the
   origin, later ones from their own means. The 11-25 window was first read in its last hours (48 readings, 79 to
   87%, at $3312 to $3668), so it counts as a first stretch with every reading far from the origin. It gives 0.0237,
   8% under both windows that were read whole; nothing read says why. Its share of the fit's weight goes 0.43,
   0.88, 0.97, 0.98 over the rounds, because each new level cuts A and B into shorter stretches, and a short
   stretch measured from its mean has almost no weight. The scale ends at that window's 0.0237.
   Without those 48 readings the same code settles at 0.0261 with 2.0 points elsewhere.
2. *The cuts are one-sided.* A stretch ends where the percent runs ahead of the usage, and never where it lags,
   so upward drift is dropped between stretches while downward drift stays inside them. B's later stretches
   give 0.0260, 0.0254, 0.0237, 0.0229 as the scale falls. The first fault starts the walk (B still gives 0.0260
   in the first round) and this one speeds it up; it is the kind of selection behind the earlier runaways. On
   A's readings alone, where the first fault can't act, it gives 0.0252 and 3.2 points at A's end. Fitting scale and level together can't be made safe by tuning: scale
   0 with the level equal to the percent fits any readings exactly.

The level has a fault of its own: a running maximum with a fixed 1-point tolerance keeps every upward drift. At the
right scale (0.0256) it still says 3.6 points at B's end, from a 4% mismatch over 98 points.

The lead's plain fit holds up: by blocks, 0.0254 in A and 0.0261 in B, with the daemon's own Fable factor.
