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
