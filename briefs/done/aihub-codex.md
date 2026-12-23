# Brief: a headless Codex session the hub can drive (`aihub` stage 1)

Role: worker. Branch: `worktree-aihub-codex` from `main`. Files it may touch: a new crate
`crates/agent-codex/` (in the workspace, following the project's Rust rules), `Cargo.toml`/`Cargo.lock` for it,
`docs/code.md` (its lines), `briefs/aihub-codex.md`, log lines in `plans/aihub.md`. Not `crates/claude-hub/src`:
the `commands` worker is changing it; read it only.

## Where it stands

Done, 04:05 (items 1 and 2): the adapter is `crates/agent-codex`, 25 tests, and a real session passed every stage of
`examples/session.rs`. The trait for stage 2 is below. Item 3 (little-coder) isn't started: its mapping is in the
trait's table, from pi's docs only.

## What has to exist

Read `plans/aihub.md`, then `briefs/aihub-survey.md` whole, then `crates/claude-hub/src/protocol.rs` (the rows
and actions the clients see).

Decided (user, 12-23): Codex and little-coder run headless, driven by the hub; the terminal is only a fallback.

1. **The adapter.** A library crate that runs `codex app-server` (the installed `codex-cli 0.174.0`) and gives:
   start in a directory, resume, a prompt, a prompt during a turn, interrupt, the model and effort, compaction,
   history, usage, and approval requests with a way to answer them. Its events map onto the hub's row and
   block types (a conversion function, tested on recorded `app-server` output). A small binary or test that
   runs one real short session in a scratch directory proves it.
2. **The trait, on paper.** In this brief, the `Backend` (host side: launch, history, spend) and session
   adapter split the survey suggests, checked against what Codex really did in 1 and what little-coder's pi
   `--mode rpc` offers. The hub's side of it is stage 2, after `commands` lands.
3. If time is left: the same adapter for little-coder (`~/repos/little-coder`; it bundles pi 1.10.0).

A real Codex session spends the user's OpenAI plan: keep runs short and few, and count them in Findings.

Write your Steps before code; coders build them.

## Findings

Real runs that spent the plan: **4**, all on `gpt-6-luna` at `low` and `medium`: two recordings with a probe, then
the example twice (the first failed at its history stage, below). Both limit windows still read 0% after the last.
Their threads were deleted from Codex's history afterwards. The probes and raw recordings are in
`/tmp/aihub-codex/` (`probe.py`, `probe2.py`, `rec/`), the fixtures made from them in
`crates/agent-codex/tests/fixtures/` (`session.jsonl`, `agents.jsonl`: lines `{"dir":"in|out","msg":…}`, account
data and noise removed). The user's `rea` MCP server was
switched off for them with `-c mcp_servers.rea.enabled=false`.

What Codex did (0.174.0, stdio, one JSON object per line, no `"jsonrpc"` field):

- **Handshake**: `initialize` with `capabilities.experimentalApi`, then the notification `initialized`. Closing
  stdin ends the server with exit 0.
- **A turn**: `turn/start` answers at once with the turn's id; then `turn/started`, `item/started` and
  `item/completed` per item, `thread/tokenUsage/updated` after each response, `turn/completed` with `status`
  `completed`, `interrupted` or `failed`.
- **A prompt during a turn**: `turn/start` itself steers a running turn and answers with the running turn's id.
  `turn/steer` needs the turn's id and fails with `no active turn to steer` (-32600) when it has just ended, so
  the adapter uses `turn/start` for both and has no race.
- **Interrupt**: `turn/interrupt` answers once the turn is stopped; with none running it fails with `no active
  turn to interrupt`. A command waiting for approval at that moment ends `declined`. One that is **running goes on
  in the background**, as Claude's does: its `item/completed` comes when the process ends (`failed`, code -1, when the
  server's shutdown ended it), and history leaves the item out until then. The example's first run failed on that
  difference between live rows and history; its comparison was wrong, not the adapter.
- **Items**: the ids are the same live and in history, so a row can be named after its item. A tool call is one
  item that starts and completes, where the hub has two rows (`tool_use`, `tool_result`). Commands arrive wrapped
  in `<shell> -lc '<command>'`. An added file's `diff` is its whole content; an updated file's is unified hunks.
- **Approvals** (`item/commandExecution/requestApproval`, `item/fileChange/requestApproval`) carry `itemId` but,
  for a file change, not the change: that is in the `item/started` just before. `availableDecisions` listed
  `accept`, a rule amendment and `cancel`; `decline` wasn't listed and worked. `serverRequest/resolved` follows
  every answer.
- **Subagents**: no `thread/started` for them. The parent gets a `subAgentActivity` item (`started`, later
  `completed`, with `agentThreadId` and `agentPath` `/root/run_ls`), and the child thread's events and approval
  requests come on the same connection under its own thread id. The child's prompt isn't shown.
- **Model**: an unknown model is accepted by `turn/start` and fails the turn with `modelNotFound`. The setting is
  documented as holding for later turns too, so the adapter checks names against `model/list` first.
- **Compaction** is a turn of its own with one `contextCompaction` item; the usage after it has the new size in
  `last.totalTokens`.
- **Resume** works in the same process and in a new one, and keeps model and effort. An unknown id fails with
  `no rollout found for thread id …`.
- **Usage**: `account/rateLimits/read` gives percent used and reset time for a 5-hour and a weekly window. For
  spend there are tokens per thread and percent per account, nothing that ties the two.
- **Trust**: `thread/start` with `cwd` and a `sandbox` can add the folder to `~/.codex/config.toml` as trusted. It did
  in two starts and not in two others; why is unknown. Without `sandbox`, and on a resume, it didn't. The entry
  the runs left was removed; the file is as it was.
- **Stray directories**: while a command runs in the `workspace-write` sandbox, Codex makes empty `.git`, `.agents`,
  `.codex` (and in the cwd `.aws`) in each writable root that lacks them. They stayed behind after the command that was
  interrupted while running (04:00:50, the example's first run). `/tmp` is a writable root by default whatever the cwd,
  so `/tmp/.git` was made too, and it broke a `claude-notify` test in another landing. The cwd was
  `/tmp/aihub-codex/scratch2`. Run the example with `--config sandbox_workspace_write.exclude_slash_tmp=true` (not
  tried yet) and a directory outside `/tmp`. For stage 2: an interrupt in a folder that isn't a git repo can leave an
  empty `.git` there.
- Reasoning items, questions, permission requests and MCP calls weren't seen; their conversion follows the schema
  (`codex app-server generate-ts --experimental --out <dir>`; a copy is in `/tmp/aihub-codex/ts`).

## The trait, on paper (for stage 2)

Two seams, as the survey suggested. The hub's state keeps taking `ModEvent`s, whoever makes them.

```rust
/// Host side, one per kind of agent: works without a running session.
#[async_trait]
trait Backend {
    fn id(&self) -> &'static str;                 // "claude", "codex", "little-coder"
    fn capabilities(&self) -> Capabilities;       // what clients show or hide
    async fn choices(&self, folder: &Path) -> Result<Choices>;        // models, efforts, agents
    async fn launch(&self, start: Launch) -> Result<Launched>;        // new, or resume by id
    async fn past(&self, folder: Option<&Path>, limit: usize) -> Result<Vec<PastSession>>;
    async fn history(&self, conversation: &Conversation, before: Option<&str>, limit: usize)
        -> Result<Page, HistoryError>;
    async fn tool_image(&self, conversation: &Conversation, call: &str, index: u32) -> Result<Image>;
    async fn limits(&self) -> Result<Option<Limits>>;                 // None: no plan limits
    async fn spend(&self, session: &str) -> Result<Option<SpendInfo>>; // None: not known
}

enum Launched {
    /// The session will say hello on /mod by itself (Claude's mod, in tmux).
    Announces { session_id: String, pane: String },
    /// The hub holds the session: its events come here and its commands go to the handle.
    Held { session_id: String, session: Box<dyn AgentSession>, events: UnboundedReceiver<AgentEvent> },
}

/// Per session, for the ones the hub holds. The Claude mod is the other implementation, over /mod/*.
#[async_trait]
trait AgentSession {
    async fn prompt(&self, text: &str, images: &[PathBuf]) -> Result<Prompted>; // Started, Steered, Queued
    async fn interrupt(&self) -> Result<bool>;
    async fn note(&self, agent: &str, text: &str) -> Result<()>;    // capability
    async fn set_model(&self, model: &str) -> Result<()>;
    async fn set_effort(&self, effort: &str) -> Result<()>;
    async fn compact(&self) -> Result<()>;
    async fn rename(&self, name: &str) -> Result<()>;
    async fn answer(&self, request: &str, answer: Answer) -> Result<()>;
    async fn close(&self) -> Result<()>;
}
```

Checked against the three:

| Point | Claude (mod) | Codex (recorded) | little-coder (pi's docs and types, not run) |
| --- | --- | --- | --- |
| Who names the session | the hub, before launch | Codex, in `thread/start`'s reply | either: `--session-id`, or `get_state` |
| Processes | one per session, in tmux | one `app-server` for all sessions, and for `models`, `past`, `history` with none open | one per session; `past` and history of a closed one need the session files |
| Prompt during a turn | queued | `turn/start` steers; `thread/queue/add` queues | `prompt` with `streamingBehavior` `steer` or `followUp`, an error without it |
| Interrupt | `$.turn.abort` | `turn/interrupt` with the turn's id | `abort`; queued messages then go on unless `clear_queue` goes first |
| Model | the `commands` milestone's work | by name; an unknown one is accepted and fails the next turn | `set_model` with provider **and** id, refused when unknown |
| Effort | the same | one list per model | `set_thinking_level`, `get_available_thinking_levels` |
| Turn's end | `turn_end` | `turn/completed` | `agent_settled`, not `agent_end` or `turn_end` |
| Row ids | the transcript's uuid | item ids, the same live and in history | `message_end` carries no entry id: read `get_entries` `since` the last one |
| History | JSONL, read backwards | `thread/turns/list`, by cursor | `get_entries` when open, else the tree in the file, along the current branch |
| Approvals | none | server requests, answered by id | `extension_ui_request` `confirm`/`select`; may time out by itself |
| Questions | `AskUserQuestion` | `item/tool/requestUserInput` (behind a flag) | `select`, `input`, `editor`: one question each |
| Subagents | agents with transcripts | threads of their own on the same connection; history works by their id | child processes, not visible |
| Limits | `claude-usage` | percent and reset time, 5 hours and weekly | none (local models) |
| Spend per session | percent of the weekly limits | tokens only | tokens and cost |
| notify, ask, review | the plugin's tools | `dynamicTools` at `thread/start` only; an MCP server also covers resumed threads | an extension |

What follows for stage 2:

1. `claude-hub` can't depend on `agent-codex` while that depends on `claude-hub` for `protocol`: cargo refuses the
   cycle. The first step is to move `protocol.rs` to a crate of its own, which `claude-hub` re-exports.
2. The session id must be allowed to come after the launch: `StartInfo.session_id` is set from `Launched`.
3. `SessionInfo` and `Hello` need `backend`, `capabilities` and `effort`; and the clients a view for an approval,
   which today has no wire type. An approval can go over the wire as an `OpenQuestion` with its decisions as options
   until then.
4. Interrupts, errors and compaction have no row of their own. The adapter sends the marker texts Claude writes, which
   the clients already turn into notices; an explicit row kind would replace them.
5. A held session dies with the hub's process, so a hub restart (each deploy) would end a running turn. `codex
   app-server --listen unix://PATH` in its own unit, reached through `codex app-server proxy --sock PATH`, would keep it
   alive; whether a client that comes back gets the running turn and its open approvals isn't tested.
6. Defaults for approvals and sandbox come from the user's Codex config when the start leaves them out. Leaving the
   sandbox out also keeps Codex from writing trust entries there (Findings).
7. An interrupt can leave a command running. Codex lists and ends those with `thread/backgroundTerminals/list` and
   `/terminate`, which fit the hub's `BackgroundTask`; the adapter doesn't call them yet.

## Steps

The crate is `crates/agent-codex` (library `agent_codex`), with `edition.workspace` and `[lints] workspace`. It
depends on `claude-hub` with `default-features = false`, for `protocol`. All paths below are in the crate unless
they name the root.

1. **Wire types and conversion.** Files: `Cargo.toml`, `src/lib.rs`, `src/wire.rs`, `src/convert.rs`,
   `tests/convert.rs`, the root `Cargo.lock`. No process, no async.
   - `wire.rs`: serde types for the parts read (camelCase, `default` on every field that may be missing, unknown
     fields ignored): `Thread`, `Turn`, `TurnError`, `Item` (the flat object: `id`, `startedAtMs`,
     `completedAtMs` and a kind by `type`, with an `Unknown` fallback that keeps the type's name), `TokenUsage`,
     `RateLimits`, `Model`, and the params of the notifications used below.
   - Row ids: `<turn id>/<item id>` for a message or a call, `<turn id>/<item id>/result` for its result,
     `<turn id>/end` for the notice of an interrupted or failed turn. History and live give the same ids.
   - `item_rows(item, turn_id, agent_id, phase, door) -> Vec<Row>`, `phase` being `Started`, `Completed` or
     `Whole` (history: call and result together). Messages and reasoning give a row only at `Completed`/`Whole`; a
     call gives its `tool_use` row (assistant) at `Started` and its `tool_result` row (user) at `Completed`.
     `at_ms`: the item's start for a message or call, its completion for a result.

     | Item | Row |
     | --- | --- |
     | `userMessage` | user, `Text`: the text parts joined by newlines, then a line `[Image: <path>]` per `localImage`, `[Image]` for other images |
     | `agentMessage`, `plan` | assistant, `Text` |
     | `reasoning` | assistant, `Thinking` with the summary parts joined by a blank line, `None` when empty |
     | `commandExecution` | `Bash` `{command}`, unwrapped. Result: the output, after a line `Exit code N` when N isn't 0; `Declined` for a declined one; `is_error` for `failed`, `declined` or a non-zero code |
     | `fileChange` | a `tool_use` block per change, in one row, ids `<item id>`, then `<item id>#1`…: `add` is `Write` `{file_path, content}`; `update` is `Edit` `{file_path, old_string, new_string}` from the hunks' removed and added lines (no context lines, hunks joined by newlines), with `move_path` when set; `delete` is `Delete` `{file_path}`. A result block per call, all in one row: empty text, or `Declined`/`Failed` with `is_error` |
     | `mcpToolCall` | `mcp__<server>__<tool>` with `arguments`. Result: the text parts of `result.content`, images as `ResultImage` (media type, decoded size), or the error's message with `is_error` |
     | `dynamicToolCall` | `<namespace>__<tool>` or `<tool>` with `arguments`. Result: `contentItems`' text; `is_error` when `success` is false |
     | `webSearch` | `WebSearch` `{query}`, an empty result |
     | `imageView` | `Read` `{file_path}`, an empty result |
     | `subAgentActivity` `started` | `Agent` `{description, subagent_type: "default", run_in_background: true}`, the description being the last part of `agentPath`; the result `Async agent launched`. Other kinds: no row |
     | `collabAgentToolCall` | the tool's name with `{prompt, agents}` where present; an empty result, `is_error` when failed |
     | `contextCompaction` | user, `Text`: `This session is being continued from a previous conversation` (the clients show it as "Compacted") |
     | `hookPrompt` | nothing |
     | anything else | assistant, `Other {kind}`, at `Completed`/`Whole` |

   - Texts are cut at 8000 UTF-16 units (`truncated` set) and strings in inputs at 2000, as the hub's
     `history.rs` does.
   - `unwrap_shell(command)`: the script of `<path>/<sh|bash|zsh|fish> -lc <one shell-quoted word>` (or `-c`),
     else the command as it is. It handles single quotes, double quotes, backslashes and `'\''`.
   - `turn_end_rows(turn, agent_id, door)`: for `interrupted` a user row `[Request interrupted by user]`; for
     `failed` a user row `<local-command-stderr>message</local-command-stderr>`. The clients show both as notices.
   - `agent_info(item, parent)`: an `AgentInfo` from `subAgentActivity`: the id is the child's thread, `agent_type`
     `default`, name and description as above, the model, and the status: `started` and `interacted` give
     `running`, `completed` gives `completed`, `interrupted` gives `killed`.
   - `context(usage) -> ContextInfo` from `last.totalTokens` and `modelContextWindow`.
   - `turn_reason(status)`: `completed`, `aborted` (the hub sends no turn notice for that word) or `failed`.
   - `tests/convert.rs` runs both fixtures' items through it. In full (ids, roles, blocks, order): the first turn
     of `session.jsonl`; the `Edit`, the agent and the refused command of `agents.jsonl`; the interrupted, failed
     and compaction turns. `thread/turns/list`'s reply in `session.jsonl`, converted as `Whole` in time order,
     gives the same rows as the live items (door and `at_ms` aside; compare as sets, since a call's result can come
     after a later item live). Unit cases for each kind the fixtures lack, `unwrap_shell`, and the cuts.

   Check: `workflow-lock --build nix develop -c cargo nextest run -p agent-codex`, then the lint.

   Done: 8a5c040, 12 tests, reviewed.

2. **The connection and the session.** Files: `Cargo.toml`, `src/lib.rs`, `src/wire.rs` (more params), `src/rpc.rs`, `src/server.rs`,
   `src/session.rs`, `tests/session.rs`, the root `Cargo.lock`. Tokio.
   - `rpc.rs`: a client over any `AsyncRead`/`AsyncWrite`: numbered calls, one writer, and one reader task that
     hands replies to their callers and everything else to a handler, in arrival order. A closed stream fails every
     pending call. A line that isn't JSON is skipped with a `tracing` warning. Errors keep the server's code and
     message.
   - `server.rs`: `AppServer`, cheap to clone.
     - `spawn(&ServerConfig { program, args })`, by default `codex` and `["app-server"]`, with `kill_on_drop` and
       stderr to `tracing`; `connect(reader, writer)` for tests. Both do the handshake, as client `agent-codex`.
     - `start(StartOptions { cwd, model, effort, approvals, sandbox })` and `resume(thread_id, StartOptions)` give
       `(Session, mpsc::UnboundedReceiver<Event>)`. An option left `None` isn't sent, so the user's config holds.
       The effort goes in `config.model_reasoning_effort`. Resume sends `excludeTurns: true`. The reader task
       registers the thread's route as it handles the reply, before the next line, so no event is lost.
     - `models()` (all pages), `limits()`, `threads(cwd, limit)` (id, title: `name`, else `preview`; cwd, model,
       times), `history(thread_id, before: Option<&str>, limit) -> Page { rows, start }`, and `shutdown()`, which
       closes stdin and waits 5 s for the exit, then kills.
     - `history` reads `thread/turns/list` with `itemsView: "full"`, newest first, 20 turns a page. Rows come back
       oldest first with door `history`. `before` names a row; its turn is the part before the first `/`. The
       cursor of the page each turn was seen in is kept, so the next page starts there; a turn not kept is looked
       for from the newest page. An unknown row is `HistoryError::UnknownRow`. In a turn still `inProgress`, an item
       without `completedAtMs` is converted as `Started`, so a running call has no result yet; the other items as
       `Whole`. A turn's `turn_end_rows` follow its items. `start` is true when no row comes before the first.
     - Routing is by `threadId`. A `subAgentActivity` item adds a route for `agentThreadId` to the same session,
       with that thread as the rows' `agent_id`. Notifications for a thread with no route are dropped; a server
       request for one, or of a kind not handled, gets the error -32601.
   - `session.rs`: `Session` (clone), with `thread_id()`; `prompt(text, images: &[PathBuf]) -> Prompted { turn_id,
     steered }` (`turn/start`; `steered` when the id is the running turn's); `interrupt() -> bool` (false when
     nothing ran); `set_model` and `set_effort` (`thread/settings/update` after checking `model/list`; an unknown
     name is an error that lists the known ones); `compact()`; `rename()`; `answer(request_id, Answer)`; `close()`
     (`thread/unsubscribe`).
   - `Event`: `Hub(ModEvent)` (rows, agents, turns, agent reports), `Context { agent_id, context }`,
     `Settings { model, effort }`, `Name(Option<String>)`, `Approval(Approval)`, `Question { id, agent_id,
     questions }`, `RequestClosed { id }` (settled without our answer), `Limits(Limits)`, `Closed { reason }` (the
     server went away). A finished subagent gives an `AgentReport` as well as its `Agent`.
   - `Approval { id, agent_id, item_id, reason, what, decisions }`. `what` is `Command { command, cwd }`,
     `FileChange { changes }` (from the item that started) or `Permissions { permissions }`. `decisions` are of
     `Accept`, `AcceptForSession`, `Decline` and `Cancel` (decline and stop the turn), the session one only when
     offered, or for a file change or permissions. Accepted permissions are granted as asked, for the turn or the
     session; declined ones get `{}`. `item/tool/requestUserInput` becomes `Question` with the hub's `Question`
     type and is answered with the hub's `Answers`, keyed back to Codex's question ids.
     `mcpServer/elicitation/request` is answered with `decline`.
   - `tests/session.rs`: a fake server on `tokio::io::duplex` that plays fixture lines: start, prompt, an approval
     accepted and one declined, a steer, an interrupt with and without a turn, an approval closed by the server, a
     subagent's rows and approval, an unknown model refused with no settings call sent, history over three pages
     using the kept cursor, an unknown row, an unknown request answered -32601, the stream closing mid-call.

   Check: as step 1.

   Done: 9f15076, 24 tests, reviewed. `history` leaves `agent_id` empty on a subagent's rows too; the hub's backend
   fills it in, since it knows whose thread it asked for.

3. **A real session.** Files: `Cargo.toml`, `examples/session.rs`, the root `Cargo.lock`; and first, in a commit of
   its own, `src/session.rs`, `src/server.rs`, `src/wire.rs`, `tests/session.rs`: `Cancel` on a permission request
   interrupts the turn the request came from (its `threadId` and `turnId`), which may be a subagent's, not the
   session's own turn. Test it with a subagent's request. The example: `session <dir>
   [--model M]` starts in the directory with approvals `untrusted`, prompts a command that needs approval and
   accepts it, steers a running turn, interrupts one, sets the effort, compacts, pages the history two rows at a
   time and compares it with the live rows, reads the limits, shuts down, resumes in a new process and prompts once
   more. It prints each event as a line and exits non-zero when a stage doesn't give what it should. The coder
   builds it and does **not** run it. Check: it compiles, the lint. The worker then runs it once in a scratch
   directory on `gpt-6-luna`.

   Done: 7324437 (the cancel), 71a4aa9 (the example), then its history check corrected by the worker. The second run
   passed all 12 stages.

4. **Notes** (the worker): the trait on paper (below), `docs/code.md`, the log line in `plans/aihub.md`.

5. **little-coder**, if time is left, after a spec of its own here.

Who builds: a `coder` builds 1, 2 and the example of 3, since each is a settled spec. The real run and 4 stay
with the worker, being runs and judgment.
