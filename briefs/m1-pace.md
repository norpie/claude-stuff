# Brief: the forecast misses a switch to Opus after Fable blocks, and the tooltip has no current-pace run-out

Role: worker. Branch: `worktree-m1-pace` from `main`. Files it may touch: `crates/claude-usage/src/predict.rs`,
`src/predict/`, `src/daemon.rs` (only the `state.json` forecast fields and their conversion),
`src/waybar.rs`, `tests/predict*.rs`, `tests/daemon.rs`, `tests/waybar.rs`, fixtures under `tests/fixtures/`.
No other worker is running.

## The symptom

On 2026-11-29 at about 21:58 the tooltip said `weekly_all` 82% now, 102% ± 9 at reset, reaching 100% on
Wed 2 Dec 17:35. The user, watching their usage, expects to run out in about 8–9 hours at the current pace.

## The evidence

- Readings in `~/.local/state/claude-usage/usage.db` (read-only; open with `?mode=ro` or copy it):
  `weekly_all` 79% at 20:41, 80% at 21:08, 81% at 21:28, 82% at 21:43 local (CET): about 2.7–3% an hour,
  so the 18% left lasts 6–7 hours of use like this. Fable (`weekly_scoped`) has been at 100% all evening.
- `state.json` at that time: `intensity` 10.4, `profile_windows` 3, `excluded: ["fable"]` until the
  reset, `factors: {"fable": 2.27}`. `Params::default()` has `intensity_half_life` 48 h and
  `intensity_prior_hours` 24.
- Cause, as the lead reads it: decision 9 projects the remainder from the non-Fable models, and their
  intensity is measured with a 48 h half-life. The user's non-Fable (Opus) usage was low until Fable
  blocked, then took over Fable's work, so the 48 h average dilutes the new rate to about 6.6% a day.
  Check this against the code before relying on it.

## What was ruled out, and how

- The Fable factor isn't the cause: it is fitted (2.27) and `scale` 0.0215 matches the stage 4 worker's
  fitted figure (1% ≈ $46.8 of Opus).

## What a good answer looks like

1. Substitution: while a scoped limit is blocked, the remaining models' intensity is measured from usage
   since the block began (when that span is long enough to say anything, say an hour or more of data;
   otherwise fall back to treating the blocked model's earlier usage as demand that moves to the rest, in
   the rest's weighting). Find the block's start from the readings (the first reading at 100%).
2. A shorter half-life for intensity in general, chosen with the JSONL replay (`examples/backtest.rs`) and
   kept a parameter; report the replay numbers before and after. Don't overfit three light weeks: prefer a
   value that is defensible over the best-scoring one, and say why.
3. Current pace: per projected limit, the percent per hour over the last 2 hours (from the scaled tokens of
   the limit's usable scope, anchored to the readings) and the time 100% is reached at that pace, or none
   if it isn't before the reset. New fields in `state.json` (`pace_per_hour`, `pace_crosses_at`, both
   optional with serde defaults so old files still read).
4. Tooltip: a line like `at the last 2 h's pace: 100% Mon 30 Nov 04:30` (or `at the last 2 h's pace:
   stays under 100%`), and when the main forecast doesn't cross but its upper spread does, `could reach
   100% around <time>`; when neither, `stays under 100% at the expected pace`.
5. Tests: a synthetic week where one model blocks and the rest picks up its work projects at least the
   new rate; the pace fields; the tooltip lines. Lint and `nix develop -c cargo nextest run --workspace`
   pass. Run the predictor on a copy of the real database and paste the forecast and pace for now in
   Findings.

## Findings
