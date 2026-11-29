# Brief: milestone 1 stage 1, the API client and `claude-usage snapshot`

Role: worker. Branch: `worktree-m1-api` from `main`. Files it may touch: `crates/claude-usage/src/api.rs`,
`crates/claude-usage/src/main.rs`, `crates/claude-usage/tests/api*.rs`, new files under
`crates/claude-usage/tests/fixtures/` (not the JSONL ones), and `crates/claude-usage/Cargo.toml` plus the
root `Cargo.toml` only to add a dependency. Another worker is on `src/jsonl.rs` at the same time; don't touch
it or `src/lib.rs`.

## The symptom

What has to exist at the end: `crates/claude-usage/src/api.rs` reads the OAuth token, calls the usage
endpoint and parses the response into typed limits; `claude-usage snapshot` prints them. Context is in
`plans/MILESTONE1.md` (decisions 1 and 7, stage 1).

## The evidence

- Endpoint: `GET https://api.anthropic.com/api/oauth/usage` with `Authorization: Bearer <token>` and
  `anthropic-beta: oauth-2025-04-20`.
- Token: `~/.claude/.credentials.json`, `claudeAiOauth.accessToken`, with `expiresAt` in epoch milliseconds.
  Read-only: never refresh or write that file (decision 1). An expired token is a distinct error the daemon
  will turn into a stale state, so make it its own error variant, checked before calling and also when the
  server answers 401. Never print or log the token.
- A live response is saved at `crates/claude-usage/tests/fixtures/usage-2026-11-29.json`. Parse:
  - `limits[]`: `kind` (`weekly_all`, `weekly_scoped`, maybe a session kind when `five_hour` is set),
    `group`, `percent` (integer), `severity`, `resets_at`, `scope.model.display_name`, `is_active`. Unknown
    kinds and severities must parse, not fail.
  - `five_hour` and `seven_day` (`utilization`, `resets_at`) as the fallback when `limits` is missing or
    empty.
  - `seven_day_breakdown`: `window_started_at` and `rows[]` (`key`, `percent`, `percent_of_limit`). The
    calibration in stage 4 uses the `claude_code` row to separate Claude Code from other usage, so keep it.
  - Everything else can be ignored; most fields are null codenames that may change.
- Dependencies already in the crate: anyhow, clap, jiff (serde), serde, serde_json, ureq 3 (json), walkdir.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- Types the daemon can use later: a `Snapshot` with fetch time, limits (kind, label, percent, resets_at,
  severity, active), and the breakdown. A function that fetches with a given token and base URL, so tests
  can point it at a local server or skip HTTP and parse a string.
- `claude-usage snapshot` prints one line per limit (label, percent, reset time in local time) and the
  breakdown; `--json` prints the parsed snapshot.
- Tests: parsing the fixture; the fallback with `limits` absent; an unknown limit kind; expiry detection
  from `expiresAt`. Lint and `nix develop -c cargo nextest run --workspace` pass.
- One live run of `claude-usage snapshot` with its output pasted in Findings.

## Findings

20:17. Done on branch `worktree-agent-a408a1f64fc1d009f` (the harness named it; the brief said `worktree-m1-api`).

- `src/api.rs`: `Credentials` (token kept private, `Debug` redacts it, `parse`/`read`, `is_expired(now)`),
  `default_credentials_path()` (`$CLAUDE_CONFIG_DIR` if set, else `~/.claude`), `parse_snapshot(body,
  fetched_at)`, and `fetch(base_url, &Credentials)`. `Snapshot { fetched_at, limits, breakdown }`; `Limit {
  kind, group, label, model, percent: f64, resets_at, severity: Option, active }`; `Breakdown { as_of,
  window_started_at, rows }` with `row("claude_code")`.
- `LimitKind` and `Severity` keep unknown strings in `Other(String)` and serialize back to the API's
  strings. The session kind's name is a guess (`session` or `five_hour` both map to `Session`): no live
  response has had one, since this Max plan has no five-hour window.
- Fallback: `five_hour`/`seven_day` are used only when `limits` is absent or empty; a null window is skipped.
  Fallback limits have `severity: None`. A `limits` entry with a null `percent` is dropped.
- `ApiError` variants: `TokenExpired { expires_at }` (`Some` from the `expiresAt` check, which runs before any
  request; `None` from a 401), `Credentials`, `RateLimited { retry_after }` (seconds form of `Retry-After`
  only), `Status`, `Transport`, `Parse`. ureq is set with `http_status_as_error(false)` and a 20 s timeout.
  No message includes the token.
- `claude-usage snapshot [--json] [--credentials PATH] [--base-url URL]`.
- Tests (`tests/api.rs`, 11): the fixture, fallback with `limits` absent and with it empty, unknown kind and
  severity, JSON round trip, `expiresAt` expiry and redaction, missing token, expired token not sent, and
  against a one-shot local TCP server: headers sent and parsed, 401 to `TokenExpired`, 429 with
  `Retry-After`.
- Lint passes; nextest 11 passed, 0 skipped. Cargo warns that `walkdir` is unused; that's the skeleton's
  dependency for `jsonl.rs`, left alone.

Live run at 20:16:

```
fetched Sun 2026-11-29 20:16 CET
Weekly, all models   77%  resets Wed 2026-12-02 23:59 CET [warning]
Weekly, Fable       100%  resets Wed 2026-12-02 23:59 CET [critical] active
breakdown since Wed 2026-11-25 23:59 CET:
  Claude Code   100% of usage,   77% of limit
  Chats           0% of usage,    0% of limit
  Cowork          0% of usage,    0% of limit
  Other           0% of usage,    0% of limit
```

Open: the session kind's real name; `weekly_scoped_shares` isn't parsed (not asked for).
