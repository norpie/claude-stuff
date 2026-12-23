# Brief: window C's test of the 12 h prior, and the forecast's spread (`usage` stage 4)

Role: worker. Branch: `worktree-usage-spread` from `main`. Files it may touch: `crates/claude-usage/` (the
predictor in `src/predict*` and its tests, `examples/`), `briefs/usage-spread.md`, log lines in
`plans/usage.md`.

## Where it stands

Not started (03:50).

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

## Findings
