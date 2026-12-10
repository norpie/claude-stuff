# Brief: the daemon's scale fits about 10% low, and calls the rest "elsewhere"

Role: worker. Branch: `worktree-usage-scale` from `main`. Files it may touch: `crates/claude-usage/src/predict.rs`,
`src/predict/`, their tests, the examples, this brief.

## Where it stands

Both steps are done, checked and landed (12-10 01:14), see Findings; not deployed. The commits named below were rebased: `5347819` and `9f9b393` on `main`. The work is on `worktree-usage-scale`, checked out in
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
scripts are in `briefs/done/usage-scale-low/` (numpy and scipy; run them from that directory). They fit the percent at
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
`briefs/done/usage-scale-low/mech.py`). Reproduced: first fit 0.02575, then 0.02486, 0.02392, 0.02373, 0.02372;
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

**Step 1 done** (00:41). `fit_blocks` and `elsewhere_levels` replace `fit_stretches`, `envelope` and the rounds. The
level's reference is the reading with the least gain, and a spell ends once its gain falls 2 points.

| cache reads at 0.1 | elsewhere before | after | 1% before | after |
|---|---|---|---|---|
| A's end (12-02 22:50Z), all | 7.5 | 0.0 | $43.73 | $41.16 |
| B's end (12-09 22:30Z), all | 10.6 | 0.0 | $42.16 (0.0237) | $39.03 (0.0256) |
| B's end, Fable | 1.4 | 0.0 | $20.17 | $19.76 |

Known streams added to the stored readings of a copy, judged at the last reading under 98%
(`briefs/done/usage-scale-low/streams.py`):

| stream | added | before | after |
|---|---|---|---|
| A, 1%/h for 12 h | 12.0 | 19.6 | 13.0 |
| A, 5%/h for 3 h | 15.0 | 22.6 | 16.3 |
| B, 1%/h for 10 h overnight | 10.0 | 16.7 | 10.8 |
| B, 1%/h for 24 h | 24.0 | 27.2 | 25.2 |
| B, 0.5%/h for 48 h | 24.0 | 27.4 | 24.3 |
| B, 4%/h for 5 h | 20.0 | 24.1 | 21.6 |
| B, 0.5%/h for 8 h | 4.0 | 12.6 | 5.2 |
| B, 0.15%/h all week | 22.1 | 25.7 | 20.3 |

Limits: a spell that gains under 2 points, or runs under a fifth of the local usage's rate, isn't reported. Found
spells read 1 to 2 points high, since a spell runs from its lowest to its highest reading. A stream
all week long is partly taken for a higher scale (0.0287), as nothing in the readings tells the two apart.

Tests (`tests/predict_elsewhere.rs`): 40 seeds of uneven usage each with nothing elsewhere, 15 points elsewhere, and a window
first read late. The scale is within 8% for every seed and 3% on average; elsewhere is 0, 14 to 19, and 0. The old code
fails all three (scale down to 0.72 of the truth). The old test allowed 10% and 5 points on one seed.

Backtest, MAE at reset / +6 h / +24 h (`db_backtest`, defaults):

| | A all | A Fable | B all | B Fable |
|---|---|---|---|---|
| before | 7.8 / 3.7 / 10.1 | 7.2 / 5.9 / 14.7 | 12.8 / 1.7 / 4.4 | 31.2 / 2.0 / 8.3 |
| after | 7.5 / 3.7 / 10.0 | 7.4 / 5.9 / 14.7 | 13.1 / 1.7 / 4.4 | 30.9 / 2.0 / 8.1 |

So "no worse" holds at +6 h and +24 h; at reset two rows gain 0.3 and two lose 0.2 and 0.3. B's all-models forecast was
already too low, and the elsewhere that wasn't there had been raising it.

`tests/daemon.rs` had one change: a state was compared with its JSON read back, and `serde_json` reads some floats
one digit off; the new scale happened to be one. Both sides now go through JSON.

**Step 2 done** (01:08). `Weights::list()` (reads at 0.1) and `Weights::limits()` (0.033) replace `Weights::default()`, so
each use says which it means. Forecasts, fits, factors and the splits by project, model and session use `limits`;
`list_usd`, and the view's dollars before any scale is fitted, use `list`.

State file: nothing checks its `version`, so a hub or app that hasn't restarted would read a new scale with old weights
and nearly double every percent.
- `scale` keeps its meaning, percent per dollar at list price, converted from the fitted scale over the last
  week's tokens (`predict::list_price_scale`). Old readers use it with their 0.1 and get the right total.
- New: `limit_scale` per forecast (the fitted one) and `cache_read_weight` on the state. New readers use those two
  together; without the weight in the file they use `scale` with 0.1, as before.
- The MCP's `scale_percent_per_usd` is still `scale`, so it is true to its name; `cache_read_weight` is
  beside it and the note says how they differ.

Checked on copies of the live state and database (window B's total over all models): the old daemon's file in a new
reader 89.42 (its own low scale, unchanged), a refitted file in a new reader 99.51, the same file without the fields an old
reader ignores 99.48. The split between models shifts by up to 0.5 points there.

| cache reads at 0.033 | elsewhere | 1% at list price | fitted scale |
|---|---|---|---|
| A's end, all | 0.0 | $38.44 | 0.0457 |
| B's end, all | 0.0 | $37.70 | 0.0467 |
| B's end, Fable | 0.0 | $18.85 | 0.0941 |

Backtest, MAE at reset / +6 h / +24 h:

| | A all | A Fable | B all | B Fable |
|---|---|---|---|---|
| `briefs/usage-backtest.md` | 7.8 / 3.7 / 10.1 | 7.2 / 5.9 / 14.7 | 12.8 / 1.7 / 4.4 | 31.2 / 2.0 / 8.3 |
| step 1 | 7.5 / 3.7 / 10.0 | 7.4 / 5.9 / 14.7 | 13.1 / 1.7 / 4.4 | 30.9 / 2.0 / 8.1 |
| steps 1 and 2 | 7.4 / 3.7 / 10.0 | 6.2 / 5.8 / 14.4 | 12.8 / 1.7 / 4.4 | 31.1 / 2.0 / 8.3 |

With both, none of these errors is above the old one. The spread stays too narrow (all models within 1 / 2 spreads: A 61% / 82%, B 47% /
57%; B was 47% / 59%).

Known streams again, added → found: 12 → 12.9, 15 → 16.0, 10 → 10.6, 24 → 24.6, 24 → 23.6, 20 → 20.7, 4 → 5.1, and the
all-week one 22.1 → 18.9.

`examples/backtest.rs` printed limit units with a dollar sign; it now says units.

**For the lead.**
- Deploying: no migration; the daemon refits on its first poll. Any order of restarts is safe.
- `docs/code.md`: under the predictor, the scale is fitted by `fit_blocks` and elsewhere by `elsewhere_levels`, apart
  from each other; `Weights::list` against `Weights::limits`; the state's `limit_scale` and `cache_read_weight`.
- `briefs/done/m1-pace.md` item 6 and `briefs/done/usage-fable-scale.md` describe the fit this replaces.
- Not explained: why the 11-25 window reads 8% under the others. It was first read at 79%, so an earlier reset or unlogged
  difference before that can't be told apart. It no longer matters to the fit.

**Tests** (01:09). Lint passes. Full workspace run: 1165 of 1168 pass, under a load average of about 140; `claude-notify::ask
answer_waits_for_a_reply` failed its 3 s bound and two `claude-tui::git` paging tests timed out at 120 s. A second run
(this crate's 187 tests and those three) passed all but `answer_waits_for_a_reply`, which then passed 3 of 3 alone in 1.4 s;
it is in `briefs/timing-tests.md`, and `claude-notify` doesn't use this crate. The two `claude-tui` tests took 53 and 62 s
even when they passed, and aren't in that brief.

Commits: `d4a5adf` (step 1), `12a2ce4` (step 2).
