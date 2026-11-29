# Brief: milestone 1, the daemon ingests the JSONL and writes forecasts into `state.json`

Role: worker. Branch: `worktree-m1-wire` from `main`. Files it may touch: `crates/claude-usage/src/store.rs`,
`src/daemon.rs`, `src/main.rs`, `tests/store*.rs`, `tests/daemon*.rs`, and the Cargo files for a dependency.
Another worker is on `src/api.rs`, `src/predict.rs` (and `src/predict/`), `tests/api*.rs` and
`tests/predict*.rs` at the same time; don't touch those, nor `src/jsonl.rs`.

## The symptom

What has to exist at the end: each poll of `claude-usage daemon` also ingests new JSONL lines into SQLite
and writes a forecast per limit into `state.json`, so the waybar module (stage 5) only reads that file.
Context: `plans/MILESTONE1.md` (decisions 7–9, stages 2–5, the log), and the finished briefs in
`briefs/done/` for stages 2, 3 and 4.

## The evidence

- `src/jsonl.rs`: `Ingester` (serde state: per-file offsets, and `seen`, about 22k responses a month that
  must never be pruned), `Ingester::ingest(root) -> Batch` with new `Bucket`s. Today the state lives only
  in memory.
- `src/store.rs`: versioned migrations, snapshots with limits and breakdown rows, `latest()`, `readings()`.
- `src/predict.rs`: `predict::readings(snapshots, kind, model)`, `Usage::from_buckets(buckets, weights,
  scope)`, `forecast(now, spec, readings, usage, params) -> Option<Forecast>` (`Blocked { until }` or
  `Projected(Projection)`). `examples/backtest.rs` shows the wiring end to end. The other worker is changing
  how the weights are fitted and how a blocked model is handled (decision 9); keep your calls to the
  predictor in one function in `daemon.rs` so those changes land in one place at merge.
- A real daemon is running from a copy of the binary with state in `~/.local/state/claude-usage/`, started
  20:41 on 2026-11-29. Your migration must open that database (schema 1) and upgrade it; test the upgrade on
  a schema-1 file made by the current code. Don't touch the real state dir; use a scratchpad or temp dir.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- Migration 2: tables for the token buckets (minute, model, the five counts; merged on conflict by adding),
  per-file offsets, and the seen responses, so the ingester's state round-trips through SQLite and survives
  restarts. Each ingest commits buckets and state in one transaction, so a crash can't count a response
  twice or lose one.
- The daemon ingests every poll (`--projects-dir`, default `~/.claude/projects` or `$CLAUDE_CONFIG_DIR/projects`),
  also when the API fetch fails, then computes the forecast per limit in the latest snapshot from the stored
  readings and buckets, and writes it into `state.json` as `forecasts` (keyed by the limit's kind and model).
  Bump `STATE_VERSION` to 2 and describe the new fields in Findings. A forecast error must not stop the
  state file being written (log it, leave that limit's forecast null).
- The first ingest of the full tree takes about 0.5 s; later ones read only what was appended. Say in
  Findings how long a poll takes with a full database.
- Tests: the migration from schema 1; the ingest round trip (ingest, reopen, ingest again: no double count);
  `state.json` v2 with forecasts on synthetic data. Lint and `nix develop -c cargo nextest run --workspace`
  pass. A short live run against a copy of `~/.claude/projects` (or the real one, read-only) and a scratch
  state dir, with `state.json` pasted in Findings.

## Findings
