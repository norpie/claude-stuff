# Brief: milestone 1 stage 8, usage per project and a usage MCP server

Role: worker. Branch: `worktree-m1-mcp` from `main`. Files it may touch: `crates/claude-usage/src/jsonl.rs`,
`src/store.rs`, `src/shared.rs`, `src/daemon.rs`, `src/main.rs`, `src/lib.rs`, a new `src/mcp.rs` (or
`src/mcp/`), their tests (`tests/jsonl*.rs`, `tests/store*.rs`, `tests/shared*.rs`, `tests/daemon*.rs`, new
`tests/mcp*.rs`), fixtures, the Cargo files, and `docs/code.md`. No other worker is running.

## The symptom

What has to exist at the end, in two parts. Read `plans/MILESTONE1.md` (stage 8 and decisions 8 and 10) first.

1. **Usage per project.** Token buckets carry the project each request came from, through ingest, the
   store, the shared export and import, so usage can be summed per project.
2. **`claude-usage mcp`**: an MCP server over stdio that Claude Code sessions can query, reading only what
   the daemon writes (`state.json`, and `usage.db` opened read-only). It never calls the usage API.

## The evidence

- Assistant lines in the JSONL carry `cwd` (and `gitBranch`). On jupiter the top `cwd`s are subdirectories
  and worktrees as often as repo roots: `/home/norpie/repos/Leonida/tandem`,
  `/home/norpie/repos/tuidom/tuidom/src`, `/home/norpie/repos/Leonida/tandem/.claude/worktrees/impostors`,
  `/home/norpie/repos/dc/ky-group/ky-bi/frontend`. `~/repos` is synced between the machines, so paths
  match across hosts.
- Today the buckets are keyed by (host, minute, model), the `seen` table dedups responses, and the shared
  files are append-only deltas that peers add up (`src/shared.rs`, findings in
  `briefs/done/m1-s7-machines.md`). The real database is at `~/.local/state/claude-usage/usage.db`
  (schema 4) and the shared dir is `~/persist/claude-usage/` with jupiter and mars writing to it.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

1. Project: strip a `/.claude/worktrees/<name>` suffix (and anything below it), then take the nearest
   ancestor of `cwd` that contains `.git` (a dir or a file), cached per path; if none exists on this
   machine, the `cwd` as is. Lines without `cwd`: project unknown (null).
2. Migration 5 adds the project to the bucket key. Existing buckets have no project, so the migration
   rebuilds this host's buckets and ingest state by re-reading the logs (all of them are still on disk;
   decision 8 keeps the store as history beyond the logs from now on, so say what happens to buckets whose
   logs are gone, and keep those as project unknown). The rebuild must not re-export history to the
   shared dir: peers already have it, and the export is additive. Exported lines gain an optional
   `project`; peers' old lines without it stay project unknown. Write in Findings how the per-project totals
   of the rebuilt store compare with the totals before (they must match per model and minute).
3. The MCP server, with the official Rust SDK (`rmcp`, current version, stdio transport) unless it is
   unworkable, in which case say why and hand-roll JSON-RPC for `initialize`, `tools/list`, `tools/call`.
   Tools, each with a clear description and JSON schema, returning JSON text:
   - `usage_now`: per limit, the current percent, the projection at reset with its spread, when it
     reaches 100%, the current pace and its 100% time, the daily budget, the reset time, blocked or not,
     resets used this window, the "elsewhere" share, and the reading's age and status.
   - `usage_history`: one limit's readings between two times (defaults: this window), thinned to at most
     about 200 points.
   - `usage_by_model`: tokens per model and kind, and estimated percent of `weekly_all` (with the current
     scale and weights), per day for this window or a given range.
   - `usage_by_project`: the same per project, sorted by percent, optionally limited to one project (match
     by path or by last path component) and optionally per day.
   Times are RFC 3339 in and out, with local-time strings added for display. Missing `state.json` or
   database gives a clear error result, not a crash.
4. `--state-dir` as in the daemon. Tests: the project rule (worktree, subdirectory, no repo, missing
   `cwd`), migration 5 on a schema-4 fixture made by the current code, export and import with projects
   and with old lines, and each MCP tool through the server's handler on fixture data, plus one stdio
   round trip (initialize, tools/list, tools/call) against the built binary.
5. Lint, `nix develop -c cargo nextest run --workspace` and `nix build .#claude-usage` pass. In Findings:
   the tool outputs on a copy of the real database and state file, and the `claude mcp add` command to
   register it. Stop any process you start; never call the usage API; don't touch the real state dir,
   `~/persist` or `~/.claude.json`.

## Findings
