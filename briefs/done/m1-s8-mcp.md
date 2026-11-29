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

Worker, 2026-11-30 00:09. Branch `worktree-agent-ab9d9b49b0ac54a43` (the harness named it; the brief said
`worktree-m1-mcp`), from `aeb1149`.

### Usage per project

- **The rule** (`jsonl::project_of`): cut the path at `/.claude/worktrees/` when a name follows, then take
  the nearest ancestor (itself included) with a `.git` dir or file; with none, the cut path as is (so a
  worktree that is gone still maps to its repo). A relative or missing `cwd` is project unknown. Cached per
  `cwd` in the ingester, not saved. The project is taken from the line that adds the tokens; a response
  whose copies have different `cwd`s goes to whichever line raised its counts (not seen in the real logs).
- **Ingest**: `Batch` keeps `buckets` (per minute and model, as before, so the predictor and examples are
  unchanged) and adds `project_buckets` (per minute, model and project). The store and the export use the
  latter.
- **Migration 5**: `token_buckets` gets `project` in its key (`''` for unknown, since a `WITHOUT ROWID`
  key can't hold NULL); every existing row becomes project unknown, and a `pending_tasks` row
  `recount_projects` is set when this host has buckets. `Poller::with_projects` then runs
  `Store::recount_projects` once: `Ingester::recount` reads each file the saved state knows *up to its
  saved offset*, with every saved response pre-seeded with the minute it was first counted in (so a copy
  in a later file can't move it to another minute). Per minute and model, the tokens found get their
  projects and the rest (lines without `cwd`, or logs that are gone) stays project unknown. The ingest
  state isn't touched, so the next ingest goes on from the same offsets and its new tokens are exported
  as usual. Nothing is queued for export. If the recount ever found more of a kind than was stored, that
  minute and model would be kept whole as unknown (counted in `over`), so totals never change.
- **Shared files**: bucket lines gain `"project"` when it is known; lines without one (older peers, and
  this host's pre-migration history in the peers' stores) import as unknown. The first-run history export
  writes projects.
- **Readers**: `Store::open_read_only` opens schema 4 or 5 without migrating; on schema 4 every bucket is
  project unknown. `Store::project_buckets(from, to)` sums over hosts.

**Per-project totals check, on a copy of the real database** (SQLite backup at 23:08Z, schema 4, 5401
local bucket rows, the real `~/.claude/projects` read only; throwaway example, not committed): the
recount took 1.2 s and turned 5401 rows into 6337. Local buckets per minute and model before and after:
identical (all 5401 rows). Every host's buckets: identical. Tokens with a project 4,980,293,079, unknown 0,
`over` 0: all logs are still on disk, and every assistant line has a `cwd`. The sum over projects equals
the local total exactly. Mars's 5 imported rows (882,009 tokens) stay unknown.

### The MCP server

`rmcp` 3.12.0 (current; default features off to leave out chrono: `macros`, `server`, `transport-io`),
`schemars` 1 and `tokio` (current-thread runtime). `src/mcp.rs`: `Usage` holds the tools' logic (state
dir, time zone and an optional fixed `now` for tests); `UsageServer` puts it behind `#[tool_router]` and
`#[tool_handler]`. State and database are read again on every call, the database read-only.

- `usage_now`: per limit the API percent, `current`, `expected_at_reset`, `spread` and
  `expected_range`, `reaches_100_at` (and `_upper`), `pace_per_hour` and `pace_reaches_100_at`,
  `daily_budget`, `resets_at`, `blocked`/`blocked_until`, `resets_used_this_window` (with the resets),
  `elsewhere` and its share of `current`, excluded models; plus status, message, reading age, the host the
  reading came from and the next poll.
- `usage_history`: `limit` (`weekly_all` default, `weekly_scoped:Fable` in any case, `session`), `from`
  (default: the limit's window start), `to` (default now); at most 200 points, evenly spread, first and
  last kept.
- `usage_by_model`: per model the five kinds, tokens, `list_usd` and `percent` (list-price dollars ×
  fitted factor × the `weekly_all` scale from `state.json`), sorted by percent; a total; per local day
  unless `per_day: false`. Range defaults to the current weekly window up to now.
- `usage_by_project`: the same per project, sorted by percent, with `name` (last path component) and
  `(unknown)`; `project` matches the full path or the name; `per_day` optional. A name with no usage gives
  an error result listing the projects that have some.
- Times: RFC 3339 in; out RFC 3339 to the second with a `<key>_local` string beside each. Missing
  `state.json` or `usage.db` gives an error result naming the path. JSON keys come out sorted (serde_json
  without `preserve_order`).

**Tool outputs on a copy of the real state** (database copy recounted as above, `state.json` copied at
23:08Z, nix-built binary over stdio, full output in the scratchpad, not kept):

- `usage_now`: status ok, reading 209 s old. `weekly_all` 87% (API), forecast 188.9% ± 45.6 at Thu 00:00
  CET, reaches 100% Mon 12:39 (upper path 10:22), pace 2.36%/h reaching 100% Mon 05:35, daily budget
  4.34, elsewhere 0, Fable excluded until the reset. `weekly_scoped:Fable` blocked until Thu 00:00 CET.
  No resets this window.
- `usage_history` (weekly_all, this window): 39 readings (the daemon's readings start 2026-11-29 19:41Z),
  79% to 87%, not thinned.
- `usage_by_model` (this window): 3.72 G tokens, $2707 at list price, 86.3% of `weekly_all` (the API says
  87): Opus 5.5 36.7%, Fable 5.2 35.3%, Fable 5.1 14.3%, Sonnet 0.05%, Haiku 0.005%. Per day 4.1, 15.4,
  14.8, 51.9 and 0.1 (since local midnight).
- `usage_by_project` (this window): `Leonida/tandem` 75.5%, `Leonida` 4.2%, `tuidom` 2.7%, `claude`
  1.6%, `nix` 0.9%, `Leonida/victory-norpie` 0.8%, then 13 more under 0.3% each, unknown (mars's
  pre-project lines) 0.016%. The project percents add up to the total, 86.34%. With `project: "claude"`
  and `per_day`: 1.65% (1.59 on the 29th, 0.06 on the 30th).
- On the unrecounted schema-4 copy, `usage_by_project` works and puts everything under unknown; the file
  stays at schema 4. With a state dir that doesn't exist, `usage_now` is an error result naming the
  missing `state.json`.

**Registering it** (not run here, since it writes `~/.claude.json`), once the nix package with this build is
on PATH:

    claude mcp add -s user claude-usage -- claude-usage mcp

Add `--state-dir <dir>` after `mcp` for a state dir other than `~/.local/state/claude-usage`.

### Tests

- `tests/jsonl.rs`: the project rule (repo root, subdirectory, a worktree with its own `.git` file, a
  worktree that is gone, another dir with a `.git` file, no repo, relative and empty `cwd`); tokens filed
  per line's project with a missing `cwd` as unknown; the recount stops at the saved offsets, keeps each
  response's first minute and leaves out a deleted file.
- `tests/store.rs`: migration 5 on `tests/fixtures/schema-4.db`, written by the `aeb1149` build (a
  throwaway example in a clone of `main`, not committed): the fixture snapshot and an ingest of
  `tests/fixtures/projects/` while it also held `gone/s2.jsonl`, deleted afterwards. After the upgrade
  and recount: the projects (worktree mapped to its repo, a subdirectory without a repo as is, no `cwd`
  unknown, a gone file's tokens unknown, a response first counted from the gone file kept in that minute
  under the project of the copy left), totals per minute and model unchanged, nothing queued, the ingest
  state kept, the recount done once (also after reopening), and a re-ingest adds nothing. Also: a new
  database has nothing to recount; the read-only open reads schema 4 and 5 and doesn't migrate or create
  a missing file. The schema 1, 2 and 3 upgrade tests now expect version 5.
- `tests/shared.rs`: projects go through the first-run history export and the outbox (3 of the 4 lines
  carry a project), and a peer's line without one imports as unknown; per-project sums on the importing
  host.
- `tests/mcp.rs`: each tool through `UsageServer`'s handler methods on a state dir made by a real
  `Poller` (300 stored readings, logs in two repos and a worktree, the scale and Fable factor in
  `state.json` set to 0.5 and 2 so the percents are exact): `usage_now`, `usage_history` (thinned to 200,
  a range, the scoped limit, a bad time), `usage_by_model` (percents per model and day, a range),
  `usage_by_project` (order, match by name and path, per day, no match), missing state and database; and
  a stdio round trip against the built binary (initialize, tools/list with the four schemas,
  tools/call, clean exit on EOF).
- Lint clean; `nix develop -c cargo nextest run --workspace`: 149 passed; `nix build .#claude-usage`
  passes (it runs the tests too).

### Open

- Peers keep this host's pre-migration history as project unknown, since the recount doesn't re-export
  (as the brief asked). Each host's own store gets its own history's projects when it upgrades.
- Projects without a repo show as their directory (e.g. `~/.local/share/PrismLauncher/libraries/org/lwjgl`
  from a session started there), and `~` is a project of its own.
- `percent` per model and project uses today's scale for the whole range and doesn't subtract what a
  limit reset gave back; the tools say so in `notes` when a reset is in the window.
- Not done here: deploying (the real service still runs the old build; migration 5 and the 1.2 s recount
  happen at its first start on this build), registering with `claude mcp add`, and stage 8's exit (a
  session answering from the tools on jupiter).
