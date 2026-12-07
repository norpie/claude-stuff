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

<Worker writes these before code.>

## Findings

<Worker writes these as it goes.>
