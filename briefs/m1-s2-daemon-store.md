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
