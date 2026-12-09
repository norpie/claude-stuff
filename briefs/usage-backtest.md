# Brief: backtest the predictor against the daemon's recorded API readings

Role: worker. Branch: `worktree-usage-backtest` from `main`. Files it may touch:
`crates/claude-usage/examples/` (a new example, or `scoped_replay.rs`), `crates/claude-usage/src/predict/backtest.rs`
and its tests, this brief. Changes to the predictor itself (`src/predict*`) only for the burst item below, and
only if the numbers call for it; say so in the findings before making them.

## The symptom

`usage` stage 4's exit (`plans/usage.md`) is "backtest numbers in the log, better than linear on the API
samples". The daemon has recorded `weekly_all` and `weekly_scoped:Fable` every 5 minutes since 2026-11-29
21:08 local (about 1950 readings), but nothing scores the forecasts against them yet. `examples/backtest.rs`
replays old JSONL windows at a fitted scale, which is only a sanity check.

What has to exist: a repeatable backtest over a copy of `usage.db` that, at each hour of a window, rebuilds
the forecast as the daemon would have made it then (only data up to that hour), and scores it against what
happened, next to the linear pace (current percent extrapolated at the window's average rate so far).

## The evidence

- Live database: `~/.local/state/claude-usage/usage.db` (WAL). Copy the `.db`, `-wal` and `-shm` together, or
  use `VACUUM INTO`/a read-only open, and run only on the copy: opening the store runs migrations.
- Windows recorded (`weekly_all`):
  - A: from the early weekly reset at 2026-11-29 23:52Z to 2026-12-02 23:00Z, complete, 0 → 92%.
  - B: 2026-12-02 23:00Z to 2026-12-09 23:00Z, in progress (47% at 12-06 22:19Z).
  Fable had its own early reset in A (both zeroed at 23:52Z).
- `examples/scoped_replay.rs` already replays hourly forecasts from a database copy; `examples/forecast_db.rs`
  forecasts at given times with a few half-lives; `src/predict/backtest.rs` has `score` and `score_by_hours`
  for the JSONL replay.
- Make sure the replay at time t uses no buckets, readings or shares after t (the daemon's `HISTORY` and
  the scale/elsewhere fits included); look-ahead would flatter the predictor.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

For each limit and window, numbers in this brief and a log line in `plans/usage.md` (the lead writes the
log; give it the line):

1. At-reset error: forecast at reset vs the final reading, per hour of the window, as MAE over the window and
   by days before reset, predictor vs linear. Window A now; window B the same command after 12-09 23:00Z.
2. Short horizons: forecast for +6 h and +24 h vs the reading then, MAE predictor vs linear, both windows
   (B up to now).
3. Whether the stated spread covers the outcome about as often as it claims.
4. The burst item (stage 4's last checkbox): does one busy evening inflate the forecast? Window B has quiet
   days after busy evenings (e.g. 12-04 01:41 said 107%, 10:51 said 88%). Show it in the numbers; if damping
   intensity over short bursts helps, try it as a parameter in the replay first and report the A/B, before
   changing the default.

Lint and tests from `AGENTS.md` pass. The example's doc comment says how to run it.

## Steps

Written 07:50 on 12-07, before code.

1. **Replay and scores in the library** (`src/predict/backtest.rs`, `src/predict.rs` for one field,
   `tests/predict_backtest.rs`). `Projection` gets `path`, the hourly `(time, level)` the projection already
   computes in `Core` (no change to any forecast; needed to read the forecast at +6 h and +24 h).
   `backtest.rs` gets `replay_limits`: for each time given, the snapshots, shares and buckets cut at that
   time exactly as `daemon::forecast` loads them (snapshots with `fetched_at <= t` over the history span,
   buckets with `minute < t`, coverage from the first bucket), then `forecast_limits` with given `Params`,
   one point per weekly limit: current reading, predicted at reset, spread, predicted at each horizon,
   linear at reset and at each horizon (last reading plus its average rate since the window start or the
   latest full reset), and the actuals (the window's last reading, the reading at `t + h`). Plus
   `score_by_days_left` and `coverage` (share of points within 1 and 2 spreads). Check: tests pass,
   including one that a replay over data cut at t gives the same point at t as one over all the data
   (no look-ahead).
2. **The example** (`examples/db_backtest.rs`). `cargo run --example db_backtest -- <usage.db copy>
   [--half-life H] [--prior H]...`: finds each weekly window from the readings, replays hourly from the
   window start (or its latest full reset) to its end or the last reading, prints per limit and window the
   tables of item 1 to 3 of the brief, and the same for each parameter variant given. Check: runs on the
   copy, window A's table printed.
3. **Runs** (no code): windows A and B-so-far on `/tmp/usage-backtest/usage-1207.db` (a backup of the live
   file taken 07:40Z), numbers into Findings. Check: the numbers in the brief.
4. **The burst A/B** (example flags; `src/predict*` only if the numbers call for a mechanism `Params` hasn't
   got, and said so here first): intensity half-life 6/12/48/96 h and the intensity prior, scored on B's
   busy-evening hours (12-04 01:41 vs 10:51 and the like). Check: the A/B table in Findings.
5. Lint and tests from `AGENTS.md`, commit per step.

Who builds: I do. Two steps write code (1 and 2) and the rest are runs and reading their results.

## Findings

**How it runs** (08:47, 12-07). `replay_limits` in `src/predict/backtest.rs` cuts the snapshots at `fetched_at <= t`
and the buckets at `minute < t` over `daemon::HISTORY`, fits shares, factors, scale and elsewhere from that cut
only, and calls `forecast_limits` as `daemon::forecast` does. A test checks that the point at t is identical
with and without the data after t. `Projection` gained `path` and `level_at` (the hourly path `Core` already
had) to read the +6 h and +24 h forecasts; no forecast changed (172 tests pass unchanged). The example is
`examples/db_backtest.rs`; a run takes 2.5 s in release. Linear is the last reading at its average rate since
the window start or the latest full reset. Both forecasts are capped at 100 when scored; blocked points (Fable
at 100% from 12-02 15:26) are left out. Window A's points start at its early reset (11-30 00:00).

Left in: buckets are used if their minute is before t, though the daemon may have ingested them a few minutes
later (and the other host's later still); and the code's constants were tuned on this week (the 12-04 scale
fix). Both favour the predictor slightly; neither can be removed from a replay.

Data: a backup of the live file at 07:40Z (`/tmp/usage-backtest/usage-1207.db`, readings to 12-07 07:38Z).
Fable was not used after 12-03 06:00 (13k tokens in the next 6 h, none since), so its reading sits at 21%.

**1. At reset** (window A only; B after 12-09 23:00Z). MAE, predictor / linear:

| limit (final) | all | 2–3 days left | 1–2 days | 0–1 day |
|---|---|---|---|---|
| all (92%), 71 points | 7.8 / 7.7 | 13.9 / 11.5 | 4.9 / 8.0 | 4.3 / 3.5 |
| Fable (100%), 64 points | 7.2 / 1.9 | 14.4 / 4.2 | 0.5 / 0.0 | 6.4 / 1.4 |

A tie on `weekly_all`. On Fable the linear pace wins because it overshot (120–170%) a limit that did reach
100, and the cap turns an overshoot into an exact hit; the predictor said 89–95% on 12-02 00:00–08:00, before
Fable's last 25 points in 7 hours. A is a 3-day stretch after an early reset in a week about 30 times the
history's intensity (the profile's past weeks ended at 2–12%), so it is a hard case for a profile.

**2. Short horizons**, MAE predictor / linear (points):

| window | +6 h | +6 h from a day in | +24 h | +24 h from a day in |
|---|---|---|---|---|
| A all | 3.7 / 5.4 (66) | 2.3 / 5.4 | 10.1 / 21.1 (48) | 6.5 / 18.9 |
| A Fable | 5.9 / 7.9 (64) | 4.4 / 7.7 | 14.7 / 14.5 (48) | 9.5 / 13.4 |
| B all | 1.5 / 2.9 (98) | 1.3 / 1.7 | 3.9 / 12.7 (80) | 2.8 / 5.4 |
| B Fable | 2.5 / 4.9 (98) | 2.0 / 2.4 | 11.0 / 21.8 (80) | 9.2 / 10.9 |

The predictor wins every row but one tie. B so far, forecasts for 12-07 07:00 made a day or more before
(all read 51%, Fable 21%): all 13.9 / 21.8 (80 points; 6–7 days before 29.1 / 46.6, 4–5 days 5.2 / 6.5),
Fable 36.9 / 41.3.

**3. Spread.** Window A at reset, share within 1 / 2 spreads (a normal error gives 68% / 95%): all 55% / 76%,
Fable 80% / 86%. All's spread is too narrow late in the window: 0.1–1.7 points in the last day against
errors of 2–8.

**4. Bursts.** The 12-04 swing (107% at 01:41, 88% at 10:51) replays as 107.6 at 01:00 and 89.5 at 10:00 with
the reading at 21% throughout: no burst then. It is the intensity (1.35 → 1.12) decaying through nine quiet
night hours that the profile, built mostly from window A's round-the-clock week, expected to be busy. The
Fable case is the clearer one: a 21% burst in B's first 6 hours, then nothing for four days, and the forecast
still says 35.5% at 12-07 04:00, because the 24-hour prior keeps the intensity at or above about 0.4 however
quiet the hours are.

A/B over the parameters `Params` has (`--half-life`, `--prior`, `--variant`), MAE predictor at reset in A /
forecast of 12-07 07:00 in B, for all models:

| variant | A at reset | B to 12-07 | A +24 h from a day in | B +24 h from a day in |
|---|---|---|---|---|
| default (24 h, prior 24 h) | 7.8 | 13.9 | 6.5 | 2.8 |
| half-life 6 h | 21.4 | 8.0 | 12.9 | 2.1 |
| half-life 12 h | 12.3 | 10.7 | 8.0 | 2.2 |
| half-life 48 h | 7.0 | 16.5 | 5.6 | 3.8 |
| prior 12 h | 4.9 | 17.8 | 7.3 | 3.3 |
| 12 h, prior 12 h | 6.5 | 14.0 | 8.4 | 2.3 |
| 48 h, prior 12 h | 5.5 | 20.7 | 6.4 | 4.5 |
| 12 h, prior 48 h | 21.4 | 7.7 | 11.5 | 2.1 |

A shorter memory fixes B's overshoot and wrecks A, and the other way round; no variant is better on both,
and Fable follows the same split. So the numbers don't call for a default change or a new damping mechanism
yet, and `src/predict*` is unchanged beyond `path`. A per-hour cap on intensity would also flatten A, where
every hour was far above the profile. B's at-reset outcome on 12-09 is the deciding sample; rerun then.

**Rerun after 12-09 23:00Z** (on a fresh copy):

```
python3 -c "import sqlite3; s = sqlite3.connect('file:$HOME/.local/state/claude-usage/usage.db?mode=ro', uri=True); s.backup(sqlite3.connect('/tmp/usage-backtest/usage-1210.db'))"
nix develop -c cargo run --release -p claude-usage --example db_backtest -- /tmp/usage-backtest/usage-1210.db --half-life 12 --half-life 48 --prior 12 --variant 12 48
```

**Stage 4's exit** ("better than linear on the API samples"): met for the +6 h and +24 h horizons in both
windows; not met at reset in window A (tie on all, behind on Fable through the cap). It waits on B's
at-reset numbers.

### Rerun with window B complete (00:08, 12-10)

On `/tmp/usage-backtest/usage-1210.db`, the command above plus `--variant 48 12`. B ended at 99% (all models) and
22% (Fable). MAE, predictor / linear:

| window B | at reset | 0–1 day left | 1–2 days | 2–3 days | +6 h | +24 h |
|---|---|---|---|---|---|---|
| all | 12.8 / 10.1 | 10.5 / 11.1 | 21.1 / 19.1 | 21.5 / 17.3 | 1.7 / 2.5 | 4.4 / 9.0 |
| Fable | 31.2 / 31.9 | 2.6 / 1.7 | 6.0 / 5.0 | 11.4 / 10.6 | 2.0 / 3.3 | 8.3 / 14.0 |

**At reset** the predictor loses on all models and ties on Fable. For all models it forecast too low from the
second day on (mean error −4, −12, −20, −22, −21, −10 points by day): with one to three days left it said
72–83%, and 43 of the 99 points then came in the last two days. Linear was low too, by a little less.

**Spread**: all models within 1 / 2 spreads 47% / 59%. With one to three days left it claimed ±2 to 13 points
against errors of 16 to 27. This is the clearest fault both windows show.

**Burst damping**: not called for. It lowers forecasts after busy hours, and the all-models forecast was already
too low. Fable's
overshoot after its first-day burst is real, but a shorter half-life doesn't fix it (31.1) and makes A worse.

**Variants**, predictor MAE at reset, then +24 h:

| variant | A all | A Fable | B all | B Fable |
|---|---|---|---|---|
| default | 7.8, 10.1 | 7.2, 14.7 | 12.8, 4.4 | 31.2, 8.3 |
| prior 12 h | 4.9, 9.3 | 2.1, 13.9 | 12.4, 5.1 | 28.5, 8.1 |
| 48 h, prior 12 h | 5.5, 9.2 | 2.4, 13.9 | 10.8, 5.8 | 31.1, 9.1 |
| half-life 48 h | 7.0, 9.7 | 6.0, 14.2 | 11.1, 4.9 | 32.8, 8.8 |
| half-life 12 h | 12.3, 11.7 | 13.9, 16.6 | 14.3, 3.9 | 31.1, 8.3 |

A 12 h prior is better at reset in all four, at a cost of 0.7 points at +24 h on B's all models. It was picked
after seeing these two windows, and it still loses to linear on B, so the default stays. The test for it is
window C (ends 12-16 23:00Z): the same command, default against `--prior 12`.

**Stage 4's exit**: met at +6 h; met at +24 h but for a tie on A's Fable; not met at reset.
