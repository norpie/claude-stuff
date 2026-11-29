# Brief: milestone 1 stage 2, the daemon and its SQLite store

Role: worker. Branch: `worktree-m1-daemon` from `main`. Files it may touch: new `crates/claude-usage/src/store.rs`
and `crates/claude-usage/src/daemon.rs`, `src/lib.rs` (to add those modules), `src/main.rs`, `src/api.rs` only
if something there has to change for the daemon (say why in Findings), `crates/claude-usage/tests/store*.rs`
and `tests/daemon*.rs`, and the crate and root `Cargo.toml` for dependencies. Another worker is on
`src/jsonl.rs`, `tests/jsonl*`, `tests/fixtures/jsonl/` and `examples/` at the same time; don't touch those.

## The symptom

What has to exist at the end: `claude-usage daemon` polls the usage endpoint, records every reading in SQLite
and keeps a current-state JSON file up to date for readers (the waybar module in stage 5). Context is in
`plans/MILESTONE1.md` (decisions 1, 7 and 8, stage 2). Stage 1's client is in `src/api.rs`:
`Credentials::read`, `api::fetch`, and `ApiError` with `TokenExpired`, `RateLimited { retry_after }` and the
rest.

## The evidence

- The plan (Max 20x) shows only weekly limits; percentages are whole numbers and move about 1% per hour
  under heavy use, so a 5-minute poll is plenty.
- Claude Code refreshes the token itself when it runs and rewrites `~/.claude/.credentials.json`. The daemon
  never refreshes it (decision 1), so it has to re-read the file before each poll to pick up a new token.
- Stage 3 (in progress elsewhere) will produce per-minute token buckets and an incremental-read state that
  will be stored in the same database later. Don't build that here, but use a schema with versioned
  migrations so tables can be added.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- Store: SQLite (rusqlite with the `bundled` feature, so the nix build needs no system library) at
  `$XDG_STATE_HOME/claude-usage/usage.db`, defaulting to `~/.local/state/claude-usage/`; a `--state-dir`
  flag overrides it. Tables for readings (fetch time, and per limit: kind, label, model, percent, reset
  time, severity, active) and the breakdown rows. Timestamps as integer seconds or milliseconds UTC.
  Queries the predictor will need: the readings for one limit between two times, and the latest reading.
- Poll loop: every 5 minutes; on `RateLimited` wait `retry_after` when given; on transport, status and
  parse errors back off exponentially up to about 30 minutes, then return to 5 minutes after a success; on
  `TokenExpired` keep polling (re-reading the credentials) at the normal interval, without calling the
  server while `expiresAt` is past. Shut down cleanly on SIGTERM and SIGINT. Logs go to stderr (systemd's
  journal later), one line per poll, never the token.
- State file: `state.json` in the state dir, written atomically (temp file and rename), with the latest
  snapshot, when it was fetched, a status (`ok`, `stale` with the reason, or `error` with the message),
  the time of the last attempt and of the next poll. A schema readers can rely on; describe it in Findings.
- The loop's decisions are testable without a network or real time: the next delay as a function of the
  outcome and the backoff state, tested directly. Store tests on a temporary database: migrations, insert
  and query, reopening an existing file.
- Lint and `nix develop -c cargo nextest run --workspace` pass. A live run of the daemon for 15 minutes
  (with a 1-minute interval via a flag is fine), with the rows it recorded and the state file pasted in
  Findings. The lead does the hour-long run for the stage exit.

## Findings

Worker, 2026-11-29 20:10–20:40. Commits on `worktree-agent-a25f5f049bd7f191a`: `9a8a3a7` (store), `dba436d`
(daemon), `6285e69` (signal handlers first). `src/api.rs` is unchanged.

### What exists

- `src/store.rs`: `Store::open(path)` (WAL, 5 s busy timeout, foreign keys) and `open_in_memory()`;
  `insert(&Snapshot)`, `latest()`, `readings(kind, model, from, to)` (both ends inclusive, oldest first;
  `model` matched with `IS`, so `None` finds the unscoped limit). `default_state_dir()` is
  `$XDG_STATE_HOME/claude-usage` (only if absolute) or `~/.local/state/claude-usage`.
- Schema: migrations are a `MIGRATIONS` array of SQL strings, `PRAGMA user_version` counts how many ran,
  each runs in its own transaction; a database with a higher version than the build is refused. Stage 3
  adds its tables as a second entry. Version 1:
  - `snapshots(id, fetched_at, has_breakdown, breakdown_as_of, breakdown_window_started_at)`
  - `limit_readings(snapshot_id, position, kind, grp, label, model, percent, resets_at, severity, active)`
  - `breakdown_rows(snapshot_id, position, key, display_name, percent, percent_of_limit)`
  Timestamps are integer **microseconds** UTC, not milliseconds as the brief suggested: the API sends
  microseconds, and with milliseconds a stored snapshot didn't compare equal to the one fetched.
- `src/daemon.rs`: `next_delay(outcome, &mut Backoff, interval, max_backoff)` is the pure decision:
  `Ok` and `TokenExpired` give the interval and reset the failure count; `Failed` (transport, status,
  parse, credentials file) doubles from 2× interval to 30 min (never below the interval);
  `RateLimited` counts as a failure and waits `max(retry_after, backoff)`. `Poller::poll(now,
  credentials, fetch)` takes the clock and the fetch as arguments: it skips `fetch` when `expiresAt` has
  passed, records successes, writes the state file and returns the delay and one log line. `run()` re-reads
  the credentials file before each poll, waits on a channel fed by signal-hook so SIGTERM/SIGINT end the
  wait at once, and exits with an error only if the store or the state file can't be written (systemd's
  restart handles that).
- `claude-usage daemon [--state-dir DIR] [--interval SECS] [--credentials FILE] [--base-url URL]`.
- Log line: `<UTC time> ok weekly_all=79% weekly_scoped(Fable)=100%; next poll in 60s`, or
  `<time> stale|error: <message>; next poll in Ns (k failed in a row)`. No token in any message
  (`ApiError` never holds it; a test checks the log).

### `state.json`, schema version 1

Written to `state.json.tmp`, fsynced, renamed over `state.json`.

| Field | Type | Meaning |
| --- | --- | --- |
| `version` | int | 1; bumped when a field changes meaning or goes away (new fields don't bump it) |
| `status` | `"ok"` \| `"stale"` \| `"error"` | last poll: success; no new reading for an expected reason (token expired or rejected with 401, or 429); failure (network, other status, bad body, credentials file) |
| `message` | string \| null | why it isn't `ok` (the `ApiError` text); null when `ok` |
| `fetched_at` | RFC 3339 \| null | when `snapshot` was fetched; null until the first success ever |
| `last_attempt_at` | RFC 3339 | when the last poll started |
| `next_poll_at` | RFC 3339 | when the next poll is due; a reader can call the file stale itself once this is well past (the daemon isn't running) |
| `snapshot` | object \| null | the latest successful `api::Snapshot` as serde writes it (`fetched_at`, `limits[]` with `kind`, `group`, `label`, `model`, `percent`, `resets_at`, `severity`, `active`, and `breakdown`); kept through later failures and loaded from the database on restart |

Stage 5 reads it with `daemon::read_state`.

### Tests

`tests/store.rs` (7): migration of a new database, round trip with and without breakdown, latest by fetch
time, the range query per limit and model, reopening a file, refusing a newer schema. `tests/daemon.rs` (15):
the delay table (success, backoff and cap, reset by success and by expired token, Retry-After longer and
shorter, a long interval, overflow), `Outcome` from each `ApiError`, and `Poller` on a temp dir: success
recorded and written, expired token not sent and stale, a refreshed token used, errors keeping the
snapshot and backing off, 429 stale, restart from the database, whole-file replacement of the state.
Lint clean; `nix develop -c cargo nextest run --workspace`: 33 passed, 0 skipped.

### Live run (20:23–20:38, `--interval 60`, state dir in the session scratchpad)

16 polls, all `ok`, then SIGTERM: `SIGTERM: stopping`, exit 0. `user_version` 1; 16 snapshots, 32 limit
rows, 64 breakdown rows. `weekly_all` went 78% → 79% at 19:37:45Z; `weekly_scoped` (Fable) stayed at 100%,
`critical`, active.

```
id | fetched (UTC) | kind | model | % | severity | active | resets_at
1  | 19:23:41 | weekly_all    | -     |  78 | warning  | 0 | 2026-12-02 22:59:59.859
1  | 19:23:41 | weekly_scoped | Fable | 100 | critical | 1 | 2026-12-02 22:59:59.859
2  | 19:24:42 | weekly_all    | -     |  78 | warning  | 0 | 2026-12-02 23:00:00.159
...  (3–14 the same at 78 / 100, one a minute)
14 | 19:36:45 | weekly_all    | -     |  78 | warning  | 0 | 2026-12-02 22:59:59.616
15 | 19:37:45 | weekly_all    | -     |  79 | warning  | 0 | 2026-12-02 22:59:59.886
16 | 19:38:46 | weekly_all    | -     |  79 | warning  | 0 | 2026-12-02 23:00:00.223
16 | 19:38:46 | weekly_scoped | Fable | 100 | critical | 1 | 2026-12-02 23:00:00.223
breakdown, snapshot 16: claude_code 100% of usage / 79% of limit; chat, cowork, other 0 / 0
```

Final `state.json` (breakdown rows shortened):

```json
{
  "version": 1, "status": "ok", "message": null,
  "fetched_at": "2026-11-29T19:38:46.317346705Z",
  "last_attempt_at": "2026-11-29T19:38:45.979273616Z",
  "next_poll_at": "2026-11-29T19:39:45.979273616Z",
  "snapshot": {
    "fetched_at": "2026-11-29T19:38:46.317346705Z",
    "limits": [
      {"kind": "weekly_all", "group": "weekly", "label": "Weekly, all models", "model": null,
       "percent": 79.0, "resets_at": "2026-12-02T23:00:00.223058Z", "severity": "warning", "active": false},
      {"kind": "weekly_scoped", "group": "weekly", "label": "Weekly, Fable", "model": "Fable",
       "percent": 100.0, "resets_at": "2026-12-02T23:00:00.22322Z", "severity": "critical", "active": true}
    ],
    "breakdown": {"as_of": "2026-11-29T19:38:46.253415Z", "window_started_at": "2026-11-25T23:00:00.223058Z",
                  "rows": [{"key": "claude_code", "display_name": "Claude Code", "percent": 100.0, "percent_of_limit": 79.0}, "..."]}
  }
}
```

A second short run with a fake credentials file (`expiresAt` in 2023, in the scratchpad) logged
`stale: OAuth token expired at 2023-11-14T22:13:20Z; next poll in 60s` each minute without a request, and
stopped on SIGINT (`SIGINT: stopping`).

### Notes for later stages

- `resets_at` jitters by up to about ±0.5 s between polls (22:59:59.57 to 23:00:00.45): the server derives
  it per request. Anything grouping readings by window (the predictor, the backtest) should round it, to
  the minute say, rather than compare it exactly.
- `fetched_at` in `state.json` keeps nanoseconds; after a restart the copy loaded from the database is
  truncated to microseconds. Nobody should compare those two exactly.
- The first SIGINT in the fake-token run was lost: it was sent about 2 s after start from a non-interactive
  shell, which starts background jobs with SIGINT ignored, and I think it landed before signal-hook's handler
  was installed (the harness may also have cut the `sleep 2` short, so not certain). The handlers are now
  registered first (`6285e69`); a SIGINT sent later stopped it at once. Under systemd SIGTERM isn't ignored,
  so this doesn't affect the service.
- A token rejected with 401 before its `expiresAt` is sent again each interval (stale meanwhile). That is one
  request per 5 minutes, and it recovers by itself if the 401 was transient.
- The unused-dependency warning for `walkdir` is the JSONL worker's; nothing here uses it.

### Still open

The hour-long run for the stage exit (the lead's).
