# Brief: `hub` stage 1, the mod and the hub's read side

Role: worker (large stage: spec by the worker, code by a chore). Branch: `worktree-hub-s1-read-side` from
`main`. Files it may touch: `crates/claude-hub/` (new), `plugins/hub/` (new), `.claude-plugin/marketplace.json`
(to list the mod), and in the root `Cargo.toml` only new entries under `[workspace.dependencies]`, plus
`Cargo.lock`. Not `flake.nix` (the `app` worker is changing it), not `docs/code.md`, `STATUS.md` or `plans/`
(the lead's: report the lines instead).

## The symptom

What has to exist at the end: stage 1 of `plans/hub.md`.

- A crate `crates/claude-hub` with a library (the protocol types, serde, which the phone app and later the TUI
  will share) and a binary `claude-hub` running the hub daemon on the local machine.
- A Claude Code mod in `plugins/hub/` that reports its session to the hub: machine, folder, repo, branch, the
  session's name, the tmux pane when there is one (`$TMUX_PANE`), agents as they appear and end, and every
  transcript row tagged with its agent. After a mod reload it announces itself again and the hub keeps the
  session (same session id).
- The hub keeps the live state (sessions, agent trees, recent rows) and a short event buffer, and serves it to
  clients over a WebSocket. Plain WebSocket on localhost is fine for this stage; TLS, pairing and tokens are
  stage 2, so keep the client-facing side easy to put behind them.
- A test client (a subcommand such as `claude-hub watch`, or an example) that connects and prints the state
  and the events live.

## The evidence

- The design: `investigations/APP_HUB.md`. The decisions: `plans/hub.md` (1, 7, 8, 12 bear on this stage).
- The probe, with log lines and figures: `briefs/done/hub-probe.md`. Its mod `plugins/hub-probe/` and stub
  hub `probes/hub/hub.py` show every mechanism this stage needs working on Claude Code 2.1.332: rows arrive
  live tagged with `agentId`; `$.http.fetch` (with `socketPath` for a Unix socket) is cut at 30 s for the whole
  body whatever `signal` or `timeoutMs` say, so any wait on the hub is a loop of fetches the hub answers within
  about 25 s; a reload kills in-flight fetches and runs `session.start` again; `$.agent.list()` forgets a
  finished agent after about 30 s, so the hub must keep finished agents itself.
- An existing mod for layout and the marketplace entry: `plugins/self-compact/`, `.claude-plugin/marketplace.json`.
- Crate conventions: `CLAUDE.md` (Rust rules) and the existing crates.

## What was ruled out, and how

- Permission holds: not wanted (decision 5); the hub never holds a tool call.
- Teams: not used (decision 12).

## What a good answer looks like

The stage's exit: two live Claude Code sessions, each running a subagent, show live in the test client
(sessions, agents, rows as they arrive), and reloading the mod in one of them (`/reload-plugins`) doesn't lose
it or its agents. Check it with real `claude` sessions as the probe did, then record what you ran and saw under
Findings. Unit tests cover the hub's state (sessions, agents, the buffer, re-announce after reload) without a
live session. The lint and tests pass. The mod reaching a hub that isn't running must not slow or break the
session: it gives up quietly and retries later.

This is a large stage. Write the spec into Steps below first (numbered steps, the files each may touch, the
check that ends each), commit it, then run one `chore` through the steps as `.claude/agents/worker.md`
describes, reviewing each before sending the next.

## Steps

Written by the worker, 2026-12-03 17:40, from Claude Code 2.1.332's mod types
(`/tmp/claude-1000/bundled-skills/2.1.332/*/plugin-authoring/types/claude-code.d.ts`) and the probe. The chore
does steps 1 to 5, one per message, on branch `worktree-hub-s1-read-side` (rebase onto it first); the worker
reviews each and does step 6 (the live check) itself. Every step ends with the lint and the tests passing
(`CLAUDE.md`'s commands) and one commit or a few, `feat(hub): ...` style, with explicit paths.

### Design the steps share

- **Two sides.** Mods talk to the hub over HTTP/1.1 with JSON on a Unix socket, default
  `$XDG_RUNTIME_DIR/claude-hub/mod.sock` (dir made 0700), path overridable with `--mod-socket` on the hub and
  `CLAUDE_HUB_SOCKET` in the session's environment. Clients talk to it over a WebSocket at `/ws` on TCP, default
  `127.0.0.1:47810` (`--listen`). Each side is its own axum router, so stage 2 can put TLS and a token check in
  front of the client side alone.
- **Machine name**: the hub's own (`--machine`, else `/proc/sys/kernel/hostname` trimmed, else `HOSTNAME`,
  else `unknown`); the mod doesn't send one.
- **Times**: integers, milliseconds since the Unix epoch, fields named `*_ms`. **Serde**: fields snake_case,
  enums `#[serde(tag = "type", rename_all = "snake_case")]`. Unknown fields are ignored on input (no
  `deny_unknown_fields`), so the mod can send more than the hub reads.
- **Sessions are keyed by Claude's session id.** A hello for an id the hub has keeps everything it holds
  (agents, rows) and updates the info; that is the re-announce after a reload. Rows are deduplicated by `uuid`
  per session, so a mod that sends a row twice (backfill after a reload) costs nothing.
- **Liveness**: the mod keeps a long-poll on `/mod/poll`, answered after `poll_hold` (25 s; a setting so tests
  use less) with `{"known": true, "commands": []}` (commands come in stage 5). A session is `connected` while a
  poll is held or its last mod request was under 40 s ago; a sweep every 5 s marks the rest disconnected.
  Sessions ended or disconnected for over an hour are removed.

### 1. The crate and its protocol types

Files: `crates/claude-hub/Cargo.toml`, `crates/claude-hub/src/lib.rs`, `crates/claude-hub/src/protocol.rs`,
root `Cargo.toml` (new `[workspace.dependencies]` entries only), `Cargo.lock`.

- `Cargo.toml` as `CLAUDE.md`'s Rust rules say (`edition.workspace`, `[lints] workspace = true`, workspace
  dependency versions). The crate has a library (`claude_hub`) and a binary `claude-hub` (step 3 adds
  `src/main.rs`; until then the library alone).
- `protocol.rs`, the types the app will share (serde only, no I/O):
  - Mod side. `Hello { session_id, cwd, repo_root: Option, repo_remote: Option, branch: Option, tmux_pane:
    Option, tmux: Option (the `$TMUX` value: socket,pid,session), transcript_path: Option, model: Option,
    agent_type: Option, mod_version: String, started_ms }`. `EventBatch { session_id, events: Vec<ModEvent>,
    dropped: u64 }` (`dropped`: events the mod's queue lost since its last batch). `ModEvent` = `Row(Row)`,
    `Agent(AgentInfo)`, `AgentReport { agent_id, status, at_ms }`, `TurnStart { agent_id: Option, at_ms }`,
    `TurnEnd { agent_id: Option, reason, at_ms }`, `End { reason, at_ms }`. `ModReply { known: bool, commands:
    Vec<serde_json::Value> }` answers every mod request.
  - Rows. `Row { uuid, agent_id: Option, at_ms, role: user|assistant|system, door: String, is_meta: bool,
    name: Option, blocks: Vec<Block> }`. `Block` = `Text { text, truncated: bool }`, `Thinking`, `ToolUse {
    id, name, input: serde_json::Value }`, `ToolResult { tool_use_id, is_error: bool, text, truncated: bool }`,
    `Other { kind }`.
  - Agents. `AgentInfo { id, parent_id: Option, agent_type, description, name: Option, status: String,
    label: Option, model: Option, started_ms: Option }` as the mod sends it. `Agent { info: AgentInfo
    (flattened), first_seen_ms, ended_ms: Option, report_status: Option }` as the hub keeps it.
  - Client side. `SessionInfo { session_id, machine, cwd, repo_root, repo_remote, branch, tmux_pane, tmux,
    name: Option (the title, step 3), model, agent_type, first_seen_ms, last_hello_ms, hellos: u32,
    connected: bool, busy: bool (main turn running), ended: Option<{ reason, at_ms }> }`. `SessionState {
    info, agents: Vec<Agent>, rows: Vec<Row> }`. `HubInfo { machine, hub_id (random per start), started_ms,
    version }`. `ServerMsg` = `Snapshot { hub, seq, sessions: Vec<SessionState> }` or `Event { seq, event }`.
    `Event` = `SessionUpdated(SessionInfo)`, `SessionRemoved { session_id }`, `AgentUpdated { session_id,
    agent }`, `Row { session_id, row }`, `Turn { session_id, agent_id: Option, busy: bool, reason: Option }`,
    `Gap { session_id, dropped }`. No client-to-hub messages yet.
- Check: tests that each mod-side type parses from a JSON literal written the way step 5's mod will send it
  (the shapes above), and that `ServerMsg` round-trips. Lint and tests pass.

### 2. The hub's state

Files: `crates/claude-hub/src/state.rs` (in the library), `src/lib.rs`.

- `State` holds the sessions (by id, each with its `SessionInfo`, agents by id, rows in a ring per conversation
  (main and each agent) of `ROWS_PER_CONVERSATION = 200`, and a set of seen uuids kept in step with the rings),
  the event buffer (a ring of the last `EVENT_BUFFER = 2000` `(seq, Event)`), `next_seq`, and `HubInfo`. No
  I/O and no clock: every method takes `now_ms`. Each method returns the events it produced (already numbered
  and in the buffer), so the server broadcasts exactly those.
- Methods: `hello(Hello, now)`; `apply(EventBatch, now) -> Result<Vec<_>, Unknown>` (unknown session: the
  caller answers `known: false`); `touch(session_id, now) -> bool` (known?); `poll_started`/`poll_ended` (a
  held-poll count per session, for `connected`); `set_name(session_id, name)`; `sweep(now)` (disconnect after
  40 s with no request and no held poll; remove after an hour ended or disconnected); `snapshot()`;
  `events_since(seq) -> Option<Vec<(u64, Event)>>` (None when `seq` has left the buffer; stage 2 uses it).
- Rules: an `Agent` event merges into the kept agent (never removes it; `ended_ms` set when status first
  becomes `completed`, `failed` or `killed`); `AgentReport` sets `report_status` and `ended_ms`; an agent
  never listed but seen on a row or turn is created with type `unknown`; `TurnStart`/`TurnEnd` without
  `agent_id` set `busy`; `End` sets `ended` and `connected: false`; a hello after `End` (same id, as after
  `/resume`) clears `ended`; a row whose uuid was seen is dropped with no event; `dropped > 0` makes a `Gap`
  event; an update that changes nothing makes no event.
- Check: unit tests for: first hello; re-hello keeps agents and rows and bumps `hellos`; rows land in their
  agent's ring and the ring and uuid set stay at 200; a duplicate uuid makes no event; an agent missing from
  later lists is kept, and its end is recorded once; busy follows main turns only; the event buffer wraps and
  `events_since` answers None for a dropped seq; sweep disconnects and removes on the stated times and not
  while a poll is held; unknown session in `apply` and `touch`; `End` then hello. Lint and tests pass.

### 3. The daemon: `claude-hub serve`

Files: `crates/claude-hub/src/main.rs`, `src/server.rs`, `src/title.rs` (library or binary modules, the
chore's choice), `crates/claude-hub/tests/serve.rs`, `crates/claude-hub/Cargo.toml`, root `Cargo.toml`
(dependencies), `Cargo.lock`. Likely dependencies: `axum` (feature `ws`), `tokio` (the crate adding the
features it needs: `net`, `time`, `sync`, `rt-multi-thread`, `signal`), `futures-util`, `clap`, `anyhow`;
`tokio-tungstenite` for the test.

- `main.rs`: clap, subcommands `serve` (`--mod-socket`, `--listen`, `--machine`) and, in step 4, `watch`.
- `server.rs`: `State` behind a `std::sync::Mutex`, a `tokio::sync::broadcast` of `(seq, Event)`.
  - Mod router on the Unix socket: `POST /mod/hello` (Hello → `ModReply { known: true }`), `POST /mod/events`
    (EventBatch → `known` false when the session is unknown, and then nothing is applied), `POST /mod/poll`
    (`{ session_id }`; known false at once for an unknown session, else held `poll_hold` then answered; the
    held count stays right when the client goes away mid-hold, which axum shows as the handler's future
    dropped: use a guard). A stale socket file is removed at start; if a hub already answers on it, exit with
    an error saying so.
  - Client router on TCP: `GET /ws` upgrades; the hub sends a `Snapshot`, then every broadcast `Event` as
    `ServerMsg::Event`, as JSON text frames. A client that lags past the broadcast's capacity gets a fresh
    `Snapshot`. Messages from the client are read and ignored.
  - A sweep every 5 s; a title read every 10 s (`title.rs`): for each connected session with a
    `transcript_path`, read the bytes added since the last offset, and take the last `{"type":"custom-title",
    "customTitle": ...}` or else the last `{"type":"ai-title","aiTitle": ...}` row as its name (a custom title
    wins over an AI one, whichever came later); a partial last line waits for the next read.
  - stderr, one line each: listening addresses, hello (first or again, with the count), end, session
    removed, client connected or gone.
  - `serve(config) -> handle` usable from tests: config holds the socket path, the listen address (port 0 in
    tests), the machine name, `poll_hold`; the handle gives the bound TCP address and a way to stop.
- Check: `tests/serve.rs` starts a hub on a temp socket and port 0 with `poll_hold` 1 s, speaks HTTP to the
  socket (raw HTTP/1.1 over `tokio::net::UnixStream` with `Connection: close` is enough), connects a WebSocket
  with `tokio-tungstenite`, and checks: the snapshot; a hello then a batch with an agent and two rows arrive
  as events in order; events for an unknown session answer `known: false`; a poll is held about `poll_hold`;
  a second hello (the reload) keeps the agent and rows in a fresh snapshot. `title.rs` has unit tests on a
  temp file (custom over ai, partial line, offset). Lint and tests pass.

### 4. The test client: `claude-hub watch`

Files: `crates/claude-hub/src/watch.rs`, `src/main.rs`, `crates/claude-hub/Cargo.toml`, root `Cargo.toml`
(dependencies), `Cargo.lock`.

- `claude-hub watch [--url ws://127.0.0.1:47810/ws] [--json]`: connects (`tokio-tungstenite`), and on a
  `Snapshot` prints the board: the hub line (machine, hub id, started), then per session one line (short id
  (8 chars), name or `-`, repo folder name or cwd, `@branch`, tmux pane, `connected`/`disconnected`/`ended
  (reason)`, `busy` when it is, hellos count) and its agents as an indented tree by `parent_id` (short id,
  type, description, status, `ended` time), and the number of rows kept. Then one line per event: local
  `HH:MM:SS`, short session id, short agent id or `main`, the event kind and a summary (a row: role, and its
  first text block's first 100 characters on one line, or `tool_use <name>`, `tool_result [error]`; an agent:
  type, status, description; a turn: busy or idle with reason; a session update: what the board line would
  say). `--json` prints each message as received instead. On a closed connection it says so and retries
  every 2 s, printing the next snapshot when it reconnects.
- Formatting is a pure function from messages to lines, so it is unit tested.
- Check: unit tests on the formatting of each event kind and the board; then, by hand, `claude-hub serve`
  with a temp socket, `claude-hub watch`, and a `curl --unix-socket` hello and batch: paste the watch output
  into the chore's report. Stop both processes by PID. Lint and tests pass.

### 5. The mod: `plugins/hub/`

Files: `plugins/hub/hooks/hooks.json`, `plugins/hub/hooks/register.ts`, `.claude-plugin/marketplace.json`
(add `hub`, described as reporting the session to the local claude-hub). Layout as `plugins/self-compact/`;
API from the declarations named above and the probe mod `plugins/hub-probe/hooks/register.ts`.

- **No hook ever waits on the hub.** Hooks queue an event and call `next(e)` as they would without the mod;
  all hub traffic runs from `$.clock.after` callbacks. Every fetch has a `.catch`.
- Socket: `CLAUDE_HUB_SOCKET`, else `$XDG_RUNTIME_DIR/claude-hub/mod.sock`; with neither the mod does nothing.
  Requests are `$.http.fetch('http://hub/mod/...', { method: 'POST', socketPath, headers: { 'content-type':
  'application/json' }, body })`.
- **Queue and flush**: events go to a queue of at most 2000 (oldest dropped, counted in `dropped`). One
  flush in flight at a time, started 100 ms after the first queued event: if a hello is owed, send it first;
  then send up to 200 events. On `known: false` a hello is owed and the batch is sent again after it. On a
  failed fetch the events stay queued, a hello is owed (the hub may have restarted), and the next try waits
  2 s, doubling to 60 s; a success resets that and flushes again at once if events are waiting.
- **Hello**: built fresh each time: `$.session.id()`, `$.session.cwd()`, `$.session.repo()` (root, remote),
  `$.vcs.detect({ path: cwd })`'s `branch`, `TMUX_PANE` and `TMUX` from `$.env.get`, `$.session.info()`'s
  `transcriptPath` and `agentType`, `$.session.model()`, `mod_version` (a constant), `started_ms` (when this
  copy of the mod loaded). Any of these that rejects is left out.
- **Hooks**: `session.start` (after `next`: a hello is owed, start the poll loop and the agent watch, then a
  backfill: `$.session.messages({ last: 20 })` for main and for each agent `$.agent.list()` gives, converted
  to rows, each with its `uuid`; skip any without one); `session.append` (skip `message.type ===
  'attachment'`; convert to a `Row`: blocks from `message.content` (a string content is one text block),
  text and tool results cut at 8000 characters with `truncated`, a tool_use's input with every string over
  2000 characters cut, thinking as `{ type: 'thinking' }` only, anything else `other` with its kind;
  `role` from `message.role`, else `system`); `turn.start` and `turn.complete` (`TurnStart`/`TurnEnd` with
  `agentId` and `reason`); `agent.report` (`AgentReport`); `session.end` (`End` with `reason`, and a flush at
  once). After a main-loop `turn.complete`, re-detect the branch and owe a hello if it changed.
- **Agent watch**: every 2 s `$.agent.list()`; send an `Agent` event for each agent whose (status, label,
  name, model, description) changed since the last send. On every hello, all listed agents are sent again.
- **Session id changes** (`/clear` runs no `session.start`): each flush reads `$.session.id()`; when it
  differs from the last hello's, owe a hello.
- **Poll loop**: `/mod/poll` with `{ session_id }`; on an answer, poll again 100 ms later (`known: false`
  owes a hello and starts a flush); on an error, back off as the flush does. One loop per copy of the mod.
- Check: no Rust here, so no lint. Run `claude-hub serve --mod-socket <temp>`, `claude-hub watch`, and one
  short headless session with the mod: `CLAUDE_HUB_SOCKET=<temp> claude -p 'Reply with the word ok.' --model
  haiku --plugin-dir <worktree>/plugins/hub --settings '{"remoteControlAtStartup":false}'` from a scratch
  folder under `/tmp`, with a no-op `claude-notify` first on `PATH` as `probes/hub/README.md` shows. The watch
  output must show the session's hello and its rows; paste it into the report. Then the same with no hub
  running: the `-p` run's wall time with and without the mod differs by under a second. Stop every process by
  PID.

### 6. The live check (worker)

Two interactive sessions in a tmux session of the worker's own (`hub-s1`), as the probe ran them (haiku,
scratch folders, `--plugin-dir`, the no-op `claude-notify`), against a hub on a temp socket and port, with
`claude-hub watch` logging to a file. Each starts one background subagent that runs a few short steps
(`sleep 5` between them). Then `/reload-plugins` (or a save in the mod's folder) in one session while its
agent runs. Pass: both sessions, their agents and rows show live; after the reload the session keeps its id,
`hellos` goes to 2, its agent is still listed and its later rows arrive. Also: `--name` and `/rename` show as
the session's name (or note what does), and a session started with no hub running behaves normally and
appears once the hub starts. Everything stopped after.

## Findings

Worker log, 2026-12-03.

- 17:40 Steps written (9f8b2a5). Chore started on step 1 in its own worktree (branch
  `worktree-agent-a3e706914795532df`), resumed for each step; each reviewed and fast-forwarded here.
- Step 1 (b917c2a): protocol types, 5 tests. `ServerMsg` has `#[allow(clippy::large_enum_variant)]` rather
  than a boxed `Event`, to keep the shape simple for clients.
- Step 2 (24ca0a8): `State`, 14 tests. `touch`/`poll_*`/`set_name` return `Option<Vec<(seq, Event)>>` (None:
  unknown session). After `End` only a hello reconnects a session. Main-turn `Turn` events only when `busy`
  changes; agent turns always pass.
- Step 3 (2ad08a1): `serve` (axum 0.8: mod router on the Unix socket, `/ws` on TCP), `title.rs`, 6 serve
  tests (~1 s). Titles are read for every session with a transcript path (not only connected ones).
- Step 4 (0f0f7dd): `watch`, 5 formatting tests; tokio-tungstenite 0.29 so the lock has one tungstenite.
  Hand check against curl-fed hub showed the board and event lines.
- Step 5 (ec0a764): the mod. The chore found two engine rules that shaped it: a module may not store `$` in
  a variable or pass it to a function declared inside `register` (load refused), so state is a module-level
  object and helpers are top-level; and a held `/mod/poll` keeps a `-p` run alive until answered (25.7 s), so
  only interactive sessions poll (`session.start`'s `isInteractive`). `-p` wall time: no mod 2.28/2.39 s, mod
  with hub 2.29/2.26 s, mod without hub 2.25/2.30 s. A prompt arrives as two user rows (door `queue`, then
  `prompt`, different uuids); both are sent.
- Review fix (own commit): `post` refuses to fetch before the socket path is known (it would have gone to a
  TCP host named `hub` and cost a backoff).

### Step 6, live check, 17:53 to 17:58

Hub on `/tmp/hub-s1/mod.sock` and `127.0.0.1:47898`, `claude-hub watch` to `/tmp/hub-s1/watch.log`, sessions
in tmux session `hub-s1` (windows a, b, c), haiku, `--name sess-<x>`, `--plugin-dir` this worktree's
`plugins/hub`, `--debug-file /tmp/hub-s1/debug-<x>.log`, the no-op `claude-notify` first on `PATH`.

- **Two sessions with a subagent each, live: yes.** Both sessions' hellos at 17:54:00/01; each started a
  background subagent; the watch shows every row as it was stored, tagged with the agent (`abf88e8b`,
  `abafd21f`), the Bash calls and results 5 s apart, the agents' status from `running` to `completed`, the
  main turns busy/idle, the task notifications. Names: `--name sess-a` showed as the session's name 14 s after
  start (a `custom-title` row), and `/rename renamed-b` showed 3 s after the command.
- **`/reload-plugins` alone does not reload an unchanged mod**: the debug log says `hooks modules kept as
  loaded, unchanged: hub, ...` (16:54:30Z), environment 1 stays, nothing to re-announce. A changed file does
  reload it: appending a line to `register.ts` while session a's second agent ran made both sessions (same
  plugin dir) reload at 16:55:19Z (`hooks module hub@inline reloaded in 6.0ms`, `session.start: raised for
  hub (loaded later)`), and the hub logged `hello 6dd6c84d (again, 2 so far)`. Session a kept its id, both
  agents (`a6cb3122` running, `abf88e8b` finished), and `a6cb3122`'s later rows arrived (17:55:21 to 17:55:44)
  and its completion. A fresh `watch` at 17:56 showed finished agents still listed after 60 s (the hub keeps
  them; `$.agent.list()` had dropped them). The old environment's timer died with it (`$.clock.after (not
  awaited): its environment was unloaded`), harmless.
- **No hub running: no effect on the session.** Hub stopped, session c started, prompted, answered at once.
  Hub started again at 17:56:53: a and b re-announced at 17:57:00 (poll loop's backoff), c at 17:57:07 with
  its queued rows (prompt, answer, turns) delivered. `/exit` in each gave `end ... (prompt_input_exit)`.
- Everything stopped after: sessions exited, tmux session killed, hub and watch by PID. A `watch` the chore
  had left running from step 5 (pid 3980248, port 47898) was stopped too.

### Open after stage 1

- A hub restart loses what came before it: sessions come back on the next poll, but rows before the restart
  and agents already dropped from `$.agent.list()` are gone (the backfill runs only at `session.start`).
  Decision 7's history-on-demand (stage 6) covers the rows; a re-announce could also backfill.
- An agent's first row can arrive before the 2 s agent sweep lists it, so it shows as `unknown unknown` for
  up to 2 s. A `agent.spawn` hook would close that.
- Catch-up on reconnect (`State::events_since`) exists but the WebSocket doesn't use it yet (stage 2).
