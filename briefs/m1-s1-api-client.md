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
