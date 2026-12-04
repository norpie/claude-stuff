# Brief: `spend` stage 1: each session's share of the plan, and the window's expected mark

Role: worker. Branch: `worktree-spend-s1` from `main`. Files it may touch: `crates/claude-usage/`,
`crates/claude-usage-app/`, `crates/claude-hub/`, and in `crates/claude-app/` only what a protocol change
forces to compile (exhaustive matches, test literals). Not the app's `ui/` or `src/board.rs` beyond that:
another worker (`notify2` stage 3) is on the app. Not `docs/code.md`, `STATUS.md`, `plans/` or other
briefs: list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

What has to exist (`plans/spend.md`, stage 1 and decisions 2–4):

- **Per session and per agent:** the weighted usage in the current weekly window, as percent of each weekly
  limit (all models, and Fable for the Fable-scoped one), using the daemon's per-model weights so it agrees
  with the by-project figures. For each agent its own share and its share with everything under it, at any
  depth; for the session, the lead plus every agent. Decide where it's computed: the daemon (it has the
  weights and already reads every transcript; it keeps no session dimension today) or the hub (it knows the
  sessions and agents and reads their transcript files) with the daemon's weights. Say why in Findings.
  Keep it cheap: the user's lead transcript is 15 MB, and figures every few seconds for every live session
  must not reread whole files.
- **To clients:** the hub sends it with each session and agent (serde-default fields, older apps ignore
  them), updated as the session runs; how often is your call, with the cost in Findings.
- **The desktop window's expected mark** (`crates/claude-usage-app/ui/`): on both weekly bars, a tick at the
  share of the window that has passed (even pace, decision 2). The user's screenshot of the window had a
  hand-drawn orange mark on the all-models bar; the mockup's tick (`/tmp/spend-mock/mock.html`, `.exp`) is
  the look for the app; match the window's own style. Check it in the window (screenshot).

## The evidence

`plans/spend.md` (where it starts), `docs/code.md` (usage, hub), `crates/claude-usage/src/predict.rs`
(`Weights`), `view.rs` and `mcp.rs` (by-project figures), `jsonl.rs` (reading transcripts),
`crates/claude-hub/src/server/usage.rs`, `briefs/done/polish-agents.md` (agents' tokens and context),
`plans/usage.md` and `plans/desktop.md` (decisions on the daemon and window).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- **The daemon**: don't stop or replace the user's running `claude-usage` daemon or write to its database.
  Read its database read-only, or run a second daemon on a copy with its own paths.
- No phone needed.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

Tests for the attribution (a recorded session with a subagent and a sub-subagent, the window boundary).
A live run: a temp hub with the figures from `watch` for a session with agents, matching the daemon's
by-project figure for a project that had only that session in the window; the user's own sessions' figures
read once, read-only, for a sanity check. The window's mark in a screenshot. Lint and all tests pass.
Findings: where it's computed and why, the cost, the protocol fields for stage 2, lines for `docs/code.md`.

## Steps

Written 20:08. Design (reasons in Findings): the hub computes the figures from the transcripts it
already knows, with the daemon's weights, factors, scales and windows read from its `state.json`; the
reading and weighing code lives in `claude-usage` so the rules are the daemon's own.

1. **`claude-usage`: one parser and the tally.** Files: `crates/claude-usage/src/jsonl.rs`,
   `src/spend.rs` (new), `src/lib.rs`, `src/mcp.rs` (only to share `Pricing`'s weights), fixtures under
   `crates/claude-usage/tests/fixtures/spend/`.
   - `jsonl.rs`: take the line → response parsing (key `"<message.id> <requestId>"`, the minute, counts
     per model from `iterations` or the top level, `<synthetic>` skipped) and the max-per-model dedup out
     of `Ingester::count` into `pub` items that `Ingester` and the tally both call. No change in what the
     ingester counts.
   - `spend.rs`: `Rates::from_state(&State) -> Option<Rates>`: weights as `Pricing::from_state`
     (default weights, `state.factors` as `Scope::Model`), and for each weekly limit of the snapshot
     (`weekly_all`, `weekly_scoped`) whose forecast is `Projected` with a `scale`: its key, scope, model
     name, scale, and window start = `resets_at - WEEK`, moved to the latest `state.resets[key]` entry of
     kind `weekly` inside it (as `view.rs` does). `None` without a `weekly_all` scale.
     `Tally`: incremental reading of several files with one dedup map (one session's files): `read(path)
     -> io::Result<bool>` (whether anything was counted) reads only the bytes after its offset, a last
     line without newline waits, lines without `"assistant"` skipped before parsing; per file a
     `BTreeMap<(minute, model), Counts>` of the deltas it counted. A file that got shorter is read again
     from 0 with its own buckets and its own keys dropped first. `buckets(path)`.
     `Rates::spend(buckets) -> Spend { all: f64, scoped: Vec<(String, f64)> }`: percent of each limit
     over buckets with minute >= that limit's window start; a scoped entry only when that limit's models
     had tokens in its window.
   - Tests: a fixture session (main, an agent, a sub-agent; streamed lines repeating one response, a
     response before the window start, a Fable response, an `iterations` response): the tally's totals
     equal `Ingester` + `Pricing` over the same files; window boundary; append and partial line; a
     shorter file. Check: `cargo nextest run -p claude-usage` and the lint pass.
2. **`claude-hub` protocol and state.** Files: `crates/claude-hub/src/protocol.rs`, `src/state.rs`,
   and in `crates/claude-app/src/` and `crates/claude-hub/tests/` only struct literals the new fields
   break.
   - `protocol.rs`: `Spend { all: f64, scoped: Vec<ScopedSpend> }` (`scoped` default, skipped when
     empty), `ScopedSpend { model: String, percent: f64 }`, `SpendInfo { own: Spend, total: Spend }`;
     `SessionInfo.spend: Option<SpendInfo>` (own: the main conversation; total: with every agent) and
     `Agent.spend: Option<SpendInfo>` (own: its file; total: with everything under it), both
     `#[serde(default, skip_serializing_if = "Option::is_none")]`. Percent, as the daemon's.
   - `state.rs`: `set_spend(session_id, session: Option<SpendInfo>, agents: Vec<(String,
     Option<SpendInfo>)>) -> Vec<Numbered>`: a `SessionUpdated` / `AgentUpdated` only for what changed;
     a hello and the mod's agent updates keep the spend that was there.
   - Tests in `state.rs`: changes only publish once, hello and agent updates keep it; a protocol test
     that an older client's JSON without the fields reads. Check: `cargo nextest run --workspace`, lint.
3. **`claude-hub` server: the loop.** Files: `crates/claude-hub/src/server/spend.rs` (new),
   `src/server/mod.rs`, `src/server/usage.rs` (only if a helper is shared), `src/watch.rs`.
   - Per live session (not ended, plus ended ones still held, read once more): its transcript from
     `transcripts` (else `history::find_transcript`), one `Tally` per session over the main file first,
     then every `*.jsonl` under `<dir>/<stem>/` (recursively, sorted). Agent own = its
     `subagents/agent-<id>.jsonl`; agent total = own + its descendants by `parent_id` (any depth, guarded
     against cycles); session own = the main file; session total = every file of the session (so agents
     the hub never heard of still count). Rates from the usage dir's `state.json`
     (`daemon::read_state`), read again when its mtime changes; no usage dir or no rates: spend `None`.
   - A loop every 10 s on a blocking thread (like `titles_loop`); figures rounded to 0.01 before
     `set_spend`, so only changes go out. A session's tally dropped when it is removed.
   - `watch.rs`: session and agent lines show `spend <total>% (own <own>%)` and the scoped ones.
   - Tests: the hub's computation on the step 1 fixture laid out as a projects dir with agents in the
     state (tree sums, an unknown agent's file counted in the session total). Check: all tests, lint.
4. **The desktop window's even-pace mark** (me). Files: `crates/claude-usage-app/ui/app.js`,
   `style.css`. On each weekly meter, a mark at the share of the limit's window passed
   (`(now - (resets_at - 7 d)) / 7 d`), told apart from the expected-at-reset tick (which is ink);
   label in the meter's aria text and a title. Check: a screenshot of the window from this worktree's
   build on the user's data (read-only).
5. **Live run** (me). A temp hub (own socket, port, state dir, `usage_dir` the user's daemon dir read
   only), a test session under `/tmp` with the mod pointed at it and the user's mod off, with an agent
   and a sub-agent; `watch` figures against `usage_by_project` for that project in the window; the
   user's own sessions read once read-only for a sanity check. Check: the figures match to rounding.

Steps 1–3 go to a `coder` (three code steps, as the definition says); 4 and 5 stay with me, since 4 is a
small page change checked by eye and 5 is runs.

## Findings

### Progress

- 20:09 Step 4 (the pace mark) committed `7e31d7e`: a grey 2 px mark, taller than the bar, with a
  surface-coloured gap, at `(now - (resets_at - 7 d)) / 7 d`; told apart from the ink expected-at-reset
  tick. Checked in the design study (`design/usage-window/`, which loads the app's `ui/` files) on the
  user's data, headless Chrome at 2×: `/tmp/spend-s1/pace-mark-light.png` (mark at 26.6 % on both bars,
  28 % used of all models, 21 % of Fable).
- 20:12 Step 1 from the coder, `02fdbf7` (cherry-picked; its base was before `7e31d7e`):
  `jsonl::parse_line`, `Seen::absorb` shared with `Ingester`; `spend::{Rates, LimitRate, Spend, Tally,
  Buckets}`; 9 tests in `crates/claude-usage/tests/spend.rs` (totals equal `Ingester` + `Pricing`, the
  window edge, an early reset, append and partial line, a shorter file). Window starts are rounded to
  the minute as `view.rs` does; `usage_by_project`'s default `from` is not rounded (`mcp.rs`
  `window_start`), so it leaves out the first minute of the window: the live check passes `from`
  explicitly.
- 20:16 Step 2 from the coder, `d4f408b`: `protocol::{Spend, ScopedSpend, SpendInfo}`,
  `SessionInfo.spend` and `Agent.spend` (serde default, skipped when none), `State::set_spend`
  (events only for changed values; hello and agent updates keep it). Compile fixes: `spend: None` in test
  literals of `claude-app/src/board.rs`, `transcript.rs`, `claude-hub/src/watch.rs`. 605 tests pass.
- 20:20 Step 3 from the coder, `db903a2`: `server/spend.rs` (`Spender::tick` every `SPEND_EVERY` 10 s,
  `UsageConfig.spend_every`), `State::spend_targets()` (an accessor in `state.rs`, outside the step's
  list), `watch` lines `spend <total>% (own <own>%)` and scoped figures. A tick: stat `state.json`
  (read again on a new mtime), per live session a recursive listing of `<stem>/` and per file an open,
  a stat and the new bytes; an ended session is read once more then only recomputed from its buckets;
  an unknown transcript is looked up with `find_transcript` each tick. 609 tests pass.
  `ef7f567` (me): figures rounded to 0.001 % instead of 0.01 %: the weekly limit is about $5,300 at list
  price (scale 0.0188 %/$), so 0.01 % is about 50 cents and most agents would show 0.
- 20:26 Step 5, the live run. Temp hub from this branch's debug build (`/tmp/spend-live/mod.sock`,
  `127.0.0.1:47931`, state `/tmp/spend-live/state`, `usage_dir` a copy of the daemon's `state.json` and
  a `mode=ro` backup of `usage.db` in `/tmp/spend-live/usage`), `watch` paired, one `claude -p --model
  sonnet` in `/tmp/spend-live/proj` (this worktree's `plugins/hub`, `hub@claude-stuff` off) whose
  general-purpose agent started an Explore agent. From `watch` (`/tmp/spend-live/watch.log`), 2 s after
  the session ended:
  `db21f5c7 main session ... spend 0.002% (own 0.001%)`, general-purpose `spend 0.001% (own 0.001%)`,
  Explore `spend 0% (own 0%)`.
  Unrounded (`/tmp/spend-s1/check`, a throwaway binary on `claude_usage::spend`): session 0.0024962 %,
  main 0.0012680 %. An independent Python recount (`/tmp/spend-s1/scripts/spend.py`): 75,438 tokens,
  $0.1329, session 0.0025 %, main 0.0013 %, general-purpose 0.0007 %, Explore 0.0005 %. The daemon's
  `usage_by_project` for `/tmp/spend-live/proj` from the window start: 75,438 tokens, $0.133, 0.003 % (at
  its newer scale 0.018838 against the copy's 0.018818; 0.0025 sits on the rounding edge). Tokens equal;
  percent equal to rounding. Stopped by PID: hub, watch and the fifo's writer; the test transcripts'
  folder deleted.
- The user's own lead session (`66392b62`, 37 agent files, main 16.5 MB), read once read-only with the
  same binary: session 6.5416 % of the weekly limit, main alone 0.7488 %; the Python recount the same to
  four places. The daemon's figure for the whole `claude` project in the window is 6.601 % (data to 19:19
  UTC; other sessions in the project too), so the session sits just under it, as it should. Cost: the
  first read of all 39 files took 322 ms (release), a tick with nothing new 0.13 ms.
- Not done: a screenshot of the running desktop window. The mark was checked in the design study, which
  loads the window's own `ui/` files; opening the real window would have put it on the user's desktop.

### Where it is computed, and why

In the hub, with the daemon's rules. The hub already knows each session's transcript and its agents'
`parent_id`, which the daemon has no notion of; a session dimension in the daemon would need a store
migration, a bucket per session and agent, and the hub querying the database each tick, and its figures
would lag by the daemon's 5-minute ingest. The rules live in `claude-usage` (`jsonl::parse_line`,
`Seen::absorb`, `spend::Rates` from `state.json`, `spend::Tally`), so the hub's figures and
`usage_by_project` count the same responses with the same weights, factors and scales.

### The cost

Every 10 s (`SPEND_EVERY`): a stat of `state.json` (read again on a new mtime); per live session a
recursive listing of its `<id>/` folder and per file an open, a stat and only the new bytes, lines
without `"assistant"` skipped before parsing. Measured: 322 ms for the first read of the user's largest
session (once per session per hub start), 0.13 ms per tick after. Events go out only when a figure
changes at 0.001 %: an active session gives a `SessionUpdated` and an `AgentUpdated` per changed agent
per tick.

### Protocol fields for stage 2

- `SessionInfo.spend: Option<SpendInfo>`: `own` the main conversation, `total` with every agent's file
  (agents the hub never heard of included).
- `Agent.spend: Option<SpendInfo>`: `own` its file, `total` with everything under it by `parent_id`.
- `SpendInfo { own: Spend, total: Spend }`, `Spend { all: f64, scoped: Vec<ScopedSpend> }` (`scoped`
  left out when empty), `ScopedSpend { model, percent }` (`model` the limit's display name, `Fable`;
  present only when that model had tokens in its window). Percent of each limit in its current window
  (since an early reset, if any), rounded to 0.001. Absent when the hub has no usage dir or the daemon
  has no `weekly_all` scale. All serde-default; older apps ignore them.
- The expected mark needs no new field: `(now - (resets_at - 7 d)) / 7 d` from the usage view's limits.

### Left for later

- Sub-0.001 % figures show as 0 (the Explore agent above); the app may want "<0.01 %".
- An ended session is read once more at the first tick after its end and then only recomputed; a line
  written later than that would be missed (none was in the run: the last write was before the end).
- `usage_by_project`'s default `from` isn't rounded to the minute (`mcp.rs` `window_start`), so it
  leaves out the window's first minute where the hub and `view.rs` count it.
- A response copied into two sessions (a forked or resumed session's history) counts in each; the
  daemon counts it once. None was seen: no response key is shared between the lead session's 37 agent
  files and its main file.

### For `docs/code.md`

- `crates/claude-usage/src/spend.rs`: a session's share of the weekly limits with the daemon's rules:
  `Rates::from_state` (weights with factors, each weekly limit's scale and window start, early resets),
  `Tally` (incremental reading of several files with one dedup map, per-file buckets), `Rates::spend`.
  `jsonl.rs`: `parse_line` and `Seen::absorb`, shared by `Ingester` and `Tally`. Fixtures in
  `tests/fixtures/spend/`, tests in `tests/spend.rs`.
- `crates/claude-hub/src/server/spend.rs`: every 10 s (`UsageConfig.spend_every`) each session's and
  agent's spend from its transcripts (`Spender`), sent through `State::set_spend`.
  `protocol.rs`: `Spend`, `ScopedSpend`, `SpendInfo`, `SessionInfo.spend`, `Agent.spend`;
  `state.rs`: `set_spend`, `spend_targets`; `watch` prints `spend <total>% (own <own>%)`.
- `crates/claude-usage-app/ui/`: the even-pace mark (`.meter-pace`, `evenPace`) on both weekly meters.
