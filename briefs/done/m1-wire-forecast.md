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

20:52, on branch `worktree-agent-ac07ca573845ef8fd` (commits `9d728ef` store, `76f65e6` daemon). Lint is
clean; `cargo nextest run --workspace` gives 63 passed and 0 failed. Only the files this brief lists were
touched.

### Store (migration 2)

- `token_buckets (minute, model, five counts)`, keyed `(minute, model)`, merged on conflict by adding.
  `ingest_files (path BLOB, read_offset)`: the path is stored as raw bytes, so a non-UTF-8 path still
  round-trips. `ingest_seen (key, model, minute, five counts)`, keyed `(key, model)`. All three are
  `WITHOUT ROWID`. Minutes are µs, as elsewhere in the store.
- `Store::ingest(&mut Ingester, root)` runs the ingest, then writes the buckets, the changed `seen` rows and
  all file offsets in one transaction. Only `seen` entries whose minute is among the batch's bucket minutes
  are written. A response whose counts grew always adds to the bucket at its own minute, so that set covers
  every change without cloning the 22k-entry map each poll.
- On any error, from the ingest or from saving it, the ingester is reloaded from the database. That matters
  because `Ingester::ingest` mutates `seen` and the offsets as it reads. A read error partway through would
  otherwise leave responses counted in memory whose buckets were never returned, and they would be lost for
  good.
- A response with all-zero counts creates a `seen` entry in memory but no rows, so it isn't persisted. That
  is harmless, since it carries no tokens.
- `Store::open_at_version(path, v)` (`#[doc(hidden)]`) migrates only up to `v`. The upgrade test uses it to
  make a schema-1 file with the current code.
- Also added: `Store::snapshots(from, to)` (whole snapshots, three range queries), `buckets(from)` and
  `bucket_span()`.

### Daemon and `state.json` v2

- `Poller::with_projects(dir)` loads the ingester from the store. After the fetch, each poll ingests
  (whatever the fetch result was), then forecasts and writes the state. `main.rs` adds `--projects-dir`
  (default `$CLAUDE_CONFIG_DIR/projects`, else `~/.claude/projects`). `Poll` gained `warnings`, which `run`
  logs as `warning: …` lines.
- All predictor calls are in `daemon::forecasts(now, latest, snapshots, buckets, coverage_start, errors)`,
  which is pure, so the weights and decision-9 changes land there. It uses `Weights::default()`,
  `LimitSpec::default()` and `Params::default()`, reads the last `HISTORY` = 8 weeks of snapshots and
  buckets, and sets the coverage start to `max(first stored bucket, now - 8 weeks)`. Each limit runs under
  `catch_unwind`. A `None` or a panic gives `null` plus a warning. A failure loading the data gives `null`
  for every limit. The state file is written in every case.
- New `state.json` fields (`STATE_VERSION` = 2; the v1 fields are unchanged):
  - `forecasts`: an object with one entry per limit in `snapshot`, keyed by `limit_key`: the kind, or
    `kind:model` for a scoped limit (`weekly_all`, `weekly_scoped:Fable`). It is `{}` before the first
    snapshot. Each value is `null` or tagged by `state`:
    - `{"state": "blocked", "until"}`
    - `{"state": "projected", resets_at, current, expected_at_reset, spread, residuals, crosses_at|null,
      daily_budget, method: "profile"|"linear", profile_windows (0 for linear), intensity (1 for linear),
      scale|null (percent per list-price dollar), scale_lower_bound, unattributed}`.
  - `ingest`: `null` when the daemon has no projects dir. Otherwise `{files_read, new_buckets,
    malformed_lines, usage_through (latest stored minute)|null, error|null}`.
- The log line gains `; at reset weekly_all 132%, weekly_scoped:Fable blocked` and the ingest and forecast
  times.

### Tests added

- `tests/store.rs`:
  - `a_schema_1_database_is_upgraded_and_keeps_its_snapshots`
  - `ingest_state_round_trips_and_nothing_is_counted_twice`: ingest, reopen, then a streamed response
    grows, a forked copy appears in another file and a new response arrives. After another reopen the
    stored buckets equal a fresh in-memory ingest of the tree.
  - `a_failed_ingest_leaves_the_store_and_reloads_the_ingester`
  - `snapshots_in_a_range_come_back_whole_and_in_order`
- `tests/daemon.rs`:
  - `a_poll_ingests_the_logs_and_writes_a_forecast_per_limit`: three weeks of synthetic logs. It checks for
    Fable blocked and a `weekly_all` profile forecast with two windows, the JSON tags, and no re-ingest
    after a restart.
  - `an_ingest_error_is_reported_and_the_forecast_still_written`: a missing projects dir gives a linear
    forecast.
  - The v1 assertions were updated for v2.

### Live run (20:48–20:52)

The scratch state dir was in this session's scratchpad. `usage.db` there was a SQLite backup of the real
schema-1 database (2 snapshots), taken through a read-only connection. The real projects dir (785 MB, 101
files) was read only. The binary was the release build with `--interval 60`. The copy upgraded to schema 2
and kept its snapshots.

- **Timing:** the first poll ingested the whole tree in 533 ms into 5,206 buckets, 23,555 `seen` rows
  (23,549 responses) and 101 file offsets. Later polls took 4–11 ms to ingest and 1–2 ms to forecast. After
  a restart nothing was re-read beyond what had been appended. The database is about 3.3 MB, most of it
  still in the WAL.
- **Rate limit:** the restarted run's first poll got a 429 (`retry after 0s`). That was my fourth fetch in
  about 2 minutes, alongside the real daemon on the same token. The real daemon may have seen one too. Use
  a longer interval for any further live tests.
- **Shutdown:** two runs started with `nohup … &` ended on `kill` without logging `SIGTERM: stopping`. Run
  under a waiting parent (`kill -TERM $P; wait $P`), it logged the line and exited 0. `run()`'s signal
  handling is unchanged here, so I didn't go further.
- **Forecast:** the `weekly_all` forecast has `intensity` 17.6. This week is far heavier than the three
  profiled weeks (2–12%, see stage 4). With that intensity and the profile it projects 132% ± 25%, crossing
  100% at Dec 1 02:54Z. That is for the predictor work in `briefs/m1-weights-session.md` to judge (the
  damping), not something wiring can fix.

`state.json` after the restart (the 429 poll):

```json
{
  "version": 2,
  "status": "stale",
  "message": "rate limited, retry after 0s",
  "fetched_at": "2026-11-29T19:51:48.076193Z",
  "last_attempt_at": "2026-11-29T19:51:58.85035772Z",
  "next_poll_at": "2026-11-29T19:53:58.85035772Z",
  "snapshot": {
    "fetched_at": "2026-11-29T19:51:48.076193Z",
    "limits": [
      { "kind": "weekly_all", "group": "weekly", "label": "Weekly, all models", "model": null,
        "percent": 79.0, "resets_at": "2026-12-02T22:59:59.988501Z", "severity": "warning", "active": false },
      { "kind": "weekly_scoped", "group": "weekly", "label": "Weekly, Fable", "model": "Fable",
        "percent": 100.0, "resets_at": "2026-12-02T22:59:59.988648Z", "severity": "critical", "active": true }
    ],
    "breakdown": { "as_of": "2026-11-29T19:51:48.017052Z", "window_started_at": "2026-11-25T22:59:59.988501Z",
      "rows": [ "… claude_code 100% / 79 of limit; chat, cowork, other 0 …" ] }
  },
  "forecasts": {
    "weekly_all": {
      "state": "projected",
      "resets_at": "2026-12-02T22:59:59Z",
      "current": 79.0,
      "expected_at_reset": 131.99923556783943,
      "spread": 24.517706231097637,
      "residuals": 2,
      "crosses_at": "2026-12-01T02:54:36Z",
      "daily_budget": 6.708049733622694,
      "method": "profile",
      "profile_windows": 3,
      "intensity": 17.56061899670482,
      "scale": 0.033068631900590874,
      "scale_lower_bound": false,
      "unattributed": 0.0
    },
    "weekly_scoped:Fable": { "state": "blocked", "until": "2026-12-02T22:59:59Z" }
  },
  "ingest": {
    "files_read": 6,
    "new_buckets": 1,
    "malformed_lines": 0,
    "usage_through": "2026-11-29T19:51:00Z",
    "error": null
  }
}
```

(The breakdown rows are abbreviated here; the file has all four in full.)

### Open

- Merging with the weights worker: if `predict::forecast` or `Weights` change signature, only
  `daemon::forecasts` needs updating. If `Forecast` or `Projection` gain fields, `LimitForecast::from` is
  where they go into the JSON.
- The predictor truncates `resets_at` to the second (`22:59:59Z`, where the snapshot has `22:59:59.988Z`).
  Readers should compare rounded times, as noted at 20:41.
- `seen` grows without bound (by design, decision 8), at about 23k rows a month.
