# Brief: milestone 1, per-model weights, a blocked model's usage, and the session limit

Role: worker. Branch: `worktree-m1-weights` from `main`. Files it may touch: `crates/claude-usage/src/api.rs`,
`src/predict.rs` and `src/predict/`, `tests/api*.rs`, `tests/predict*.rs`, `tests/fixtures/` (new files),
and `examples/backtest*.rs`. Another worker is on `src/store.rs`, `src/daemon.rs`, `src/main.rs` and the
Cargo files at the same time; don't touch those, nor `src/jsonl.rs`.

## The symptom

Three changes, from the log in `plans/MILESTONE1.md` (20:19 and 20:33 entries) and the findings in
`briefs/done/m1-s4-predictor.md`:

1. Fable is under-weighted: at list-price ratios Fable is 34% of `weekly_all`, but `weekly_scoped_shares`
   says 50% (`used_percent_of_weekly`), so the plan weighs Fable about 2.3x its list price relative to
   Opus. Every non-Fable forecast is scaled wrong because of it.
2. Decision 9: while a scoped limit is blocked (at 100%), the forecast of `weekly_all` leaves that model's
   usage out until the reset.
3. The session limit's `kind` is unknown (this plan has none). Map an unknown kind whose `group` isn't
   `weekly` to the session limit as well, as hamed-elfayome/Claude-Usage-Tracker does.

## The evidence

- The fixture `crates/claude-usage/tests/fixtures/usage-2026-11-29.json` has `weekly_scoped_shares`:
  `[{"limit_index": 1, "used_percent_of_weekly": 50, "allowance_percent_of_weekly": 50}]`, where
  `limit_index` points into `limits`. Live readings since 20:23 are in the stage 2 brief and in the daemon's
  database `~/.local/state/claude-usage/usage.db` (read-only for you: open it with `?mode=ro` or copy it).
- The other worker will call `forecast` from one function in `daemon.rs`; if you change its signature or
  add inputs, keep it to what the daemon has (snapshots, buckets, now) and say exactly what changed in
  Findings, so the lead can adjust that function at merge.

## What was ruled out, and how

The stage 4 worker checked that list cache-read prices don't explain the gap (see its Findings).

## What a good answer looks like

- `api.rs`: `weekly_scoped_shares` parsed onto the snapshot (the share per scoped limit), and the session
  fallback by `group`. Tests on the fixture and on a hand-written response with a session entry.
- `predict.rs`: a per-model factor fitted from the scoped shares (Fable's factor relative to the others,
  refit as readings come in, kept to the models a share covers), on top of the fixed kind weights, with the
  single scale per limit as before. Decision 9 in the projection. Tests: a known factor is recovered from
  synthetic shares; with Fable blocked, `weekly_all`'s forecast excludes Fable's usage after the block.
- The backtest example rerun with the new weights; paste the before and after in Findings, with the
  current forecast for both limits.
- Lint and `nix develop -c cargo nextest run --workspace` pass.

## Findings
