# Brief: a headless little-coder session the hub can drive (`aihub` stage 3)

Role: worker. Branch: `worktree-aihub-little-coder` from `main`. Files it may touch: a new crate
`crates/agent-pi/` (in the workspace, following the project's Rust rules), `Cargo.toml`/`Cargo.lock` for it,
`docs/code.md` (its lines), `briefs/aihub-little-coder.md`, log lines in `plans/aihub.md`. Not `crates/claude-hub/`
and not `crates/agent-codex/`: read them only. Nothing in `~/repos/little-coder` or `~/repos/pi`.

## Where it stands

Built, 04:27 to 05:05: `crates/agent-pi` with 37 tests, and a real session passed all 16 stages of `examples/session.rs`. The corrected
table and what stage 2 should know are at the end of Findings. Open, and outside this branch: a fault in the user's
`llama-server-progress` extension ends pi when `/clear` comes within 3 s of a start (Findings, "`/clear` soon after a start").

The lead, 04:49: stage 2's protocol crate lands with the rest of stage 2, later. `agent-pi` keeps depending on `claude-hub` for
`protocol`. It is to fit the trait of `worktree-aihub-backend:briefs/aihub-backend.md`, steps 2 and 3; what that needs is under step 2.
The lead agreed to these changes to that trait and passed them to its worker, so `agent-pi` counts on them: a session's own slash commands are
merged with the driver's and a listed `/word` is sent as a prompt; `AgentEvent::Replaced { session_id }`; an abort and answers overtake a
command under way; `interrupt` says `NotBusy` or `Stopped { dropped }`, with the texts as the hub sent them. They are specced in that
brief's step 3, not built yet.

## What has to exist

Read `plans/aihub.md`, `briefs/aihub-survey.md` section 3, `briefs/done/aihub-codex.md` (the trait and its table, the
Steps for the conventions of row ids, conversion and the fixtures), then `crates/agent-codex/src/` and
`crates/claude-hub/src/protocol.rs`.

Decided (user, 12-23): little-coder runs headless, driven by the hub; the terminal is only a fallback.

1. **The adapter.** A library crate, `agent-pi` (pi is what both little-coder and plain `pi` run), shaped like
   `agent-codex` so stage 2 can put both behind the same `AgentSession`: it runs `little-coder --mode rpc` (or
   the bundled pi with little-coder's extensions, whichever the launcher allows; find out from
   `~/repos/little-coder/bin/little-coder.mjs`) in a directory and gives start, resume by session id, a prompt, a
   prompt during a turn (steer and follow-up), interrupt, model and thinking level, compaction, history (open:
   `get_entries`; closed: the session file's tree along its current branch), token and context counts, and
   `extension_ui_request` dialogs (confirm, select, input, editor) with a way to answer them. Its events map onto
   the hub's row and block types with the same conventions as `agent-codex` (a conversion function tested on
   recorded `--mode rpc` output and on a real session file).
2. **Versions.** little-coder bundles pi 1.10.0; the `pi` command is 1.4.0. Record in Findings what differs in
   the RPC and session format between the two. The adapter targets little-coder's; note what 1.4.0 would need.
3. **Fill in the trait's table.** The little-coder column in `briefs/done/aihub-codex.md` is from pi's docs only; copy
   the table here and correct it from what really happened. Say whether the trait needs a change.

A real session runs on a local model. Find out from little-coder's config which endpoint it uses. If it is the
user's engine on `localhost:5005`, every run goes through `workflow-lock --need hearth-engine` and stays short. If
it needs a model loaded on the GPU, take `--need gpu`. If no local model is reachable, record the fixtures from a
stub provider if pi has one, and say so. Count the real runs in Findings. Run it in a scratch directory under the
worktree, not in `/tmp` itself, and remove what it writes outside that directory (check `~/.pi/agent/sessions/`
for the session files a run leaves, and list them in Findings rather than deleting the user's own).

Write your Steps before code; coders build them. `workflow-land --check` before reporting.

## Steps

The crate is `crates/agent-pi` (library `agent_pi`), version 0.1.0, `edition.workspace`, `[lints] workspace = true`. Like
`crates/agent-codex` (read it first: the style, the naming and the tests follow it) it depends on `claude-hub` with
`default-features = false`, for `protocol`. Paths below are in the crate unless they name the root. A coder doesn't run
`little-coder` or `pi`, and doesn't change the fixtures. Fixture lines are `{"dir":"in|out","msg":…}`; `session-*.jsonl` are
session files. `session-stop.jsonl` is the session recorded in `stop.jsonl`; `session-main.jsonl` the one of `main.jsonl` and,
resumed, `steer.jsonl` (its lines 17-20 fall between the two and are in neither).

1. **Wire types, conversion and session files.** Files: `Cargo.toml`, `src/lib.rs`, `src/wire.rs`, `src/convert.rs`,
   `src/files.rs`, `tests/convert.rs`, `tests/files.rs`, the root `Cargo.lock`. No process, no async. `jiff` for the ISO times.
   - `wire.rs`: serde types for what is read (camelCase, `default` where a field may be missing, unknown fields ignored):
     `Entry` (`id`, `parentId`, `timestamp`, and a kind by `type`: `message`, `custom_message`, `compaction`,
     `branch_summary`, `model_change`, `session_info`, anything else `Other`), `Message` (by `role`: `system`, `user`,
     `assistant`, `toolResult`, `bashExecution`, `custom`, anything else keeps its name), content that may be a string or a
     list of blocks (`text`, `thinking`, `toolCall`, `image`, anything else ignored), `Usage`, `Header`, `Model`
     (`provider`, `id`, `name`, `reasoning`, `input`, `contextWindow`), `State` (`get_state`), `Stats`
     (`get_session_stats`). An entry that doesn't parse is `Other`, never an error for the whole reply.
   - Row ids: `<entry id>`; `<entry id>/result` for a `bashExecution`'s result; `<entry id>/unrun` and `<entry id>/end` below.
   - `entry_rows(entry, door) -> Vec<Row>`. `at_ms` is the entry's `timestamp`. `agent_id` and `name` are `None`, `is_meta` false.

     | Entry | Rows |
     | --- | --- |
     | `user` message | user, `Text`: the text parts joined by newlines, then a line `[Image]` per image |
     | `assistant` message | assistant, one block per part in order: `text` (blank ones left out) `Text`; `thinking` `Thinking { summary: None }`; `toolCall` `ToolUse` (below). No row without blocks. Then, when `stopReason` is `aborted` or `error`: a user row `/unrun` with a `ToolResult` `Not run`, `is_error`, for each tool call in it (pi never gives those a result), if any; and a user row `/end`, `[Request interrupted by user]` for `aborted`, `<local-command-stderr>errorMessage</local-command-stderr>` for `error` |
     | `toolResult` message | user, `ToolResult` with `toolCallId`, `isError`, the text parts joined by newlines, a `ResultImage` per image (media type, decoded size) |
     | `bashExecution` message | assistant, `Bash` `{command}` with the entry's id as the call's; user `/result`: the output, after `Exit code N` when N isn't 0; `is_error` for a non-zero code or `cancelled` |
     | `custom_message` entry, `custom` message | only when `display` is true: user, `Text` `<local-command-stdout>content</local-command-stdout>` (clients show it as a notice) |
     | `compaction` | user, `Text`: `This session is being continued from a previous conversation` |
     | `branch_summary` | user, `Text`: `<local-command-stdout>Went back to an earlier message</local-command-stdout>` |
     | `system` message, every other entry | nothing |
     | a message of an unknown role | assistant, `Other { kind: role }` |

   - `tool_use(name, arguments) -> (String, Value)`, names and inputs as the clients know them; `_rawJson` is dropped, other
     arguments are kept as they are; arguments that aren't an object pass through:
     `bash` → `Bash`; `read` → `Read`, `path` renamed `file_path`; `write` → `Write`, the same; `edit` → `Edit`
     `{file_path, old_string, new_string}` from `edits[].oldText`/`newText` joined by newlines, or from a top-level
     `oldText`/`newText`; `grep` → `Grep`; `find`, `glob` → `Glob`; `ls` → `LS`; `websearch` → `WebSearch`, `prompt` renamed
     `query`; `webfetch` → `WebFetch`; any other name as it is.
   - Cuts as in `agent-codex`: texts at 8000 UTF-16 units (`truncated`), strings in inputs at 2000.
   - `slash_commands(get_commands' data) -> Vec<SlashCommand>`: `name`, `description`, `source`, `skill` for `source` `skill`.
   - `files.rs`: `SessionFiles::new(agent_dir)`, reading `<agent_dir>/sessions/<folder>/<time>_<id>.jsonl`; `agent_dir()` gives the
     default: `$PI_CODING_AGENT_DIR` with a leading `~` expanded, else `~/.pi/agent`. Synchronous; the caller moves it off its
     runtime. Lines that don't parse, a half-written last one among them, are skipped.
     - `list(cwd: Option<&Path>, limit) -> Vec<PastSession { id, title, cwd, model, created_ms, updated_ms, path }>`, newest
       modified first. With a `cwd`, only its folder: the path without the leading `/`, each of `/`, `\`, `:` as `-`, between `--` and
       `--`; and only files whose header has that `cwd`, since the name is ambiguous. Files are read only until `limit` is met.
       `title`: the last `session_info`'s `name`, else the first user message's first line (cut at 200 characters), else empty.
       `model`: `provider/modelId` of the last `model_change`. The files run to 33 MB: parse in full only the lines that can matter.
     - `find(id) -> Option<PathBuf>` by the file name's end, the header's id checked. An id holding anything but letters, digits, `.`,
       `_` and `-` isn't looked for.
     - `history(path, leaf: Option<&str>, before: Option<&str>, limit) -> Result<Page { rows, start }, HistoryError>`: the rows, oldest
       first, of the branch that ends at `leaf`, by default the file's last entry: from there along `parentId` to a root (a visited
       set guards against a loop). Entries on other branches are left out; those before a compaction stay. `before` names a row, which
       may be any of its entry's; the page ends just before it. `start` is true when no row comes before the first. Unknown `before`:
       `HistoryError::UnknownRow`. Door `history`. Index the file with a light parse first and convert only the entries the page needs.
     - `tool_image(path, call_id, index) -> Option<Image { media_type, data }>`: the image as base64, from that call's result.
   - `tests/convert.rs`: in full (ids, roles, blocks, order) the rows of `session-main.jsonl`'s first prompt and its declined command,
     and of `session-stop.jsonl` (interrupts, the compaction). The entries of `stop.jsonl`'s last `get_entries` give the same rows as
     its session file. Unit cases for what the fixtures lack: every tool name, a legacy edit, images, an error with an unrun call, a
     `bashExecution`, a displayed custom message, a branch summary, string content, an unknown role and entry type, the cuts.
   - `tests/files.rs`, in temp directories: paging `session-stop.jsonl` two rows at a time gives the same rows as one page, with
     `start` only on the last; a branched file (written by the test) gives the last entry's branch, and another with `leaf`; a bad
     and a half-written line; an unknown `before`; `list` with the ambiguous folder name, titles by name and by prompt, the order
     and the limit; `find`; `tool_image`.

   Check: `workflow-lock --build nix develop -c cargo nextest run -p agent-pi`, then the lint.

   Done: f8e01c7, 20 tests, reviewed. A `leaf` the file doesn't hold is `HistoryError::UnknownRow`.

2. **The connection and the session.** Files: `Cargo.toml`, `src/lib.rs`, `src/wire.rs`, `src/rpc.rs`, `src/session.rs`,
   `src/pi.rs`, `tests/session.rs`, the root `Cargo.lock`. Tokio, `base64`.
   - `rpc.rs`: over any `AsyncRead`/`AsyncWrite`: commands `{"id":"<n>","type":…}`, matched to `{"type":"response","id",…}` by id;
     `success: false` is `RpcError::Refused { command, message }`. One writer, one reader task handing every other object to a handler
     in arrival order; a reply's `then` runs in the reader task before the next line is read (as `call_then` does in
     `agent-codex`), and the handler and those `then`s can send further commands. Lines end at `\n` only. A line that isn't JSON is
     skipped with a `tracing` warning (the `pi` wrapper prints a path first). A closed stream fails every pending call.
   - `pi.rs`: `Pi::new(Config { program, args, env, agent_dir })`; the default is `little-coder`, `["--mode", "rpc"]`, no extra
     variables, `agent_dir` `None`; when set it is passed on as `PI_CODING_AGENT_DIR`. One process per session, `kill_on_drop`,
     stderr to `tracing` with its last 10 lines kept for the error when the process ends early.
     - `start(StartOptions { cwd, session_id, model, effort, name })` → `(Session, UnboundedReceiver<Event>)`: `--session-id`,
       `--model`, `--thinking`, `--name` for what is set; then `get_state` and `get_commands`.
     - `resume(session_id, StartOptions)`: finds the file (`Error::UnknownSession` without one) and passes `--session <path>`, in the
       header's `cwd` unless the options give one. Not `--session-id`: in another folder that makes a new, empty session. The entries
       it already has are fetched to know the last one, and give no rows.
     - `models()`: a short-lived process with `--no-session`, `get_available_models`.
     - `sessions(cwd, limit)`, `history(session_id, before, limit)`, `tool_image(session_id, call, index)`: `SessionFiles` on
       `spawn_blocking`.
     - `Session::connect(reader, writer, …)` or the like, for the tests.
   - `Event`: `Hub(ModEvent)` (rows, `TurnStart`, `TurnEnd`, `SlashCommands`), `Context(ContextInfo)`, `Settings { model, effort }` (model as
     `provider/id`), `Name(Option<String>)`, `Approval(Approval)`, `Question { id, question }`, `RequestClosed { id }`,
     `Queue { steering, follow_up }`, `Notice { level, message }`, `Replaced { session_id }`, `Closed { reason }`.
   - **Rows come from entries.** `message_end` has no entry id, and pi stores the entry just after it. So on each `message_end` (but
     a `system` one), `entry_appended`, `compaction_end` and `agent_settled`, and after a `set_model`, ask `get_entries` with `since` the last
     entry seen, and turn the reply into rows (door `little-coder`). Replies may overlap: skip up to and including the last entry
     seen. Events keep their order: an outbox of slots, where a slot is either events or a reply still to come, and only the ready
     front is sent on. So a call's row comes before its approval, and the last row before the `TurnEnd`.
     `model_change` entries also give `Settings`.
   - **Turns**: `TurnStart` at the first `agent_start` while none runs, `TurnEnd` at `agent_settled` (not `agent_end`, which retries and
     queued messages can follow). Its reason: `aborted` when the event says so, else `failed` when the last assistant message ended with
     `error`, else `completed`. A compaction outside a turn is one of its own, `compaction_start` to `compaction_end`; one that fails
     gives a `Notice` too. Times are the clock's.
   - **Context**: after each `turn_end`, from `get_session_stats`' `contextUsage`, whose `tokens` is null after a compaction: then
     from `compaction_end`'s `estimatedTokensAfter`.
   - **Dialogs** (`extension_ui_request`): `confirm` → `Approval { id, item_id, title, message, decisions: [Accept, Decline, Cancel] }`, `item_id`
     being the running tool call when exactly one runs (`tool_execution_start` comes before the dialog). `select`, `input`, `editor` →
     `Question` with the hub's `Question`: the title; the options for `select`; `placeholder`, `prefill` and `kind` (the method) in `extra`.
     `notify` → `Notice`; `extension_error` → a `Notice` of level error; `setStatus`, `setWidget`, `setTitle`, `set_editor_text` are dropped.
     Pi says nothing when a dialog's `timeout` passes, so a timer here gives `RequestClosed`.
   - `Session` (clone): `session_id()`; `prompt(text, images: &[PathBuf], When::Steer | When::FollowUp) -> Prompted::{Started, Queued,
     Handled}` from `disposition`, always sending `streamingBehavior` (ignored when idle, so there is no race); images are read and sent
     as base64 with the type by extension (png, jpg/jpeg, webp, gif; another is an error). During a compaction pi refuses prompts:
     `Error::Compacting`. `interrupt() -> Interrupted { stopped, dropped }`: `clear_queue` (its texts are `dropped`), then `abort`, and
     **without waiting for its reply** every open dialog answered `cancelled` with a `RequestClosed`, as is any that opens until the
     reply comes: pi's `abort` waits for the run, which waits for its dialog. `set_model(name)`: `provider/id` split at the first `/`,
     checked against `get_available_models`; `set_effort(level)`: checked against `get_available_thinking_levels`, since pi quietly
     takes the nearest for an unknown one; both errors list the known. `compact()`: `Error::Busy` during a turn, since pi would abort
     the turn; it returns when the compaction is done. `rename`, `stats() -> Stats`, `efforts()`, `models()`,
     `answer(id, Answer::{Decision, Answers})`: `Accept`/`Decline` → `confirmed`; `Cancel` → `confirmed: false`, then `interrupt`;
     `Answers` → `value`, or `cancelled` when it has no answer; a `select`'s answer that isn't one of its options is
     `Error::WrongAnswer`; an unknown id `Error::UnknownRequest`. `history(before, limit)`: the current leaf from `get_entries`, then the
     file; the entries themselves while there is no file (pi writes it at the first assistant message) or when it doesn't hold the leaf. No
     leaf (`null`) is an empty history. `close()`: closes stdin, waits 5 s,
     then kills.
   - **A replaced session**: `/clear` answers `handled`, and the process then holds another session, with no event for it. After each
     `Handled`, and when `get_entries` doesn't know the entry asked for, ask `get_state`; another `sessionId` gives `Replaced`, then the
     new session's `SlashCommands`, and its entries from the start.
   - **To fit the hub's trait** (the hub wraps this crate; nothing here implements it):
     - The first events of a start or a resume are `Settings`, `Name` when the session has one, then `SlashCommands`, as `agent-codex` sends
       its `Settings`: the hub's `Held` is filled from them.
     - The hub gives each command but a prompt 60 s, so it will stop waiting for a `compact` that takes long, and it calls `interrupt` and
       `answer` while a prompt is under way. Calls must work side by side, and each can be dropped midway: what has to follow a reply (the `get_state` after `handled`, the
       sync after `set_model`, the end of the auto-cancelling of dialogs after `abort`) happens in the reader task, not in the caller's future.
       Test it: a prompt answered `handled` after its caller gave up still gives `Replaced`.
     - `Replaced` starts the session afresh in the hub: before it, each open dialog gets its `RequestClosed`; after it come the new
       session's `Settings`, `Name` when it has one and `SlashCommands`, then its rows. The turn state starts anew too.
     - `interrupt() -> Interrupted::{NotBusy, Stopped { dropped: Vec<String> }}`, in place of the struct above; a compaction counts as
       busy. The `dropped` texts are the ones `prompt` was given, since the hub matches them with its prompts, while `clear_queue` returns
       what pi queued: a skill or template is expanded in it. So when a prompt is answered `queued`, pair its text with the last text of its list in
       the `queue_update` that came just before the reply; on `clear_queue`, give the paired text. A returned text without a pair
       (an extension's own) is left out. The pairs are dropped at `agent_settled`, not at a `queue_update`: `clear_queue` sends an empty one
       before its reply. Test it with an expanded text and with the same text queued twice.
   - `tests/session.rs`: a fake pi on `tokio::io::duplex`. It plays a recording's events; at each played `message_end` (and
     `compaction_end`) the next entry of the session file is stored after the event is sent, and `get_entries` answers from what is
     stored. Cases: `main.jsonl` with its approvals, the write's `select` among them, one accepted, one declined, giving the rows
     `history` gives and the order above; `steer.jsonl` (queued prompts, `Queue`, one `TurnEnd`); `stop.jsonl` (the interrupt with a
     dialog open, whose `abort` the fake answers only after the `cancelled`; the compaction and its context); the dialogs of
     `dialogs.jsonl` with each answer, a timed-out one, a wrong one; `/clear`; an unknown model and effort with nothing set; `compact` in
     a turn; a prompt during a compaction; the stream closing mid-call; a line that isn't JSON; a resume that gives no old rows.

   Check: as step 1.

   Done: f306b78, 36 tests (the coder's run), reviewed. As built: `get_entries` is also asked at a fresh start, since `--session-id` may name
   an existing session; a `Context` can come after the next response's row; a dialog the new session opens before a `/clear` is noticed is
   closed with the old ones. `session.rs` has its own paging over entries in memory, beside the one in `files.rs`.

3. **A real session.** Files: `Cargo.toml`, `examples/session.rs`, `src/session.rs` and `tests/session.rs` for the first item, the root
   `Cargo.lock`.
   - First, a commit of its own: `interrupt` counts an open dialog as busy too. An extension command holds its prompt's reply until its
     dialog is answered, with no turn running, and the user's stop must end that. Test: an idle session with a dialog open gives
     `Stopped`, and the dialog is `cancelled`.
   - The example also calls `Pi::models`, `sessions` (in the directory), `history` of the closed session (the same rows as the live
     ones) before the resume, and ends with a `/clear`, which must give `Replaced`. No old row may come after the resume.

   `session <dir> [--agent-dir D]`, with
   `LITTLE_CODER_PERMISSION_MODE=manual` and `PI_OFFLINE=1`: a prompt that writes a file and runs a command, both approved; one refused; a steer and
   a follow-up during a `sleep 4`; an interrupt with a dialog open and one of a running command; the effort set to another of `efforts()`
   and back; a compaction; the history two rows at a time compared with the live rows; the stats; `close` in the middle of a `sleep 60`;
   a resume in a new process and a last prompt. It prints each event as a line and exits non-zero when a stage doesn't give what it should,
   as `agent-codex`'s does. The coder builds it and does **not** run it; the worker runs it through
   `workflow-lock --need hearth-engine` with a scratch agent directory. Check: it compiles, the lint.

   Done: fc2f4a6 (the busy dialog), 2925e8f, and the worker's change to the example: a failed stage prints what pi said last, and `/clear`
   waits 4 s before and after, then asks for the stats. 37 tests (the coder's run). Three runs: the first failed at `/clear`, the
   second passed only because it closed pi at once, the third passed with the waits.

4. **Notes** (the worker): the trait's table, `docs/code.md`, the log line in `plans/aihub.md`. Done.

Who builds: a `coder` builds 1, 2 and 3's example, each a settled spec with fixtures to test against. The recordings, the real run and 4
stay with the worker, being runs and judgment.

## Findings

The endpoint is the user's engine, `jupiter.local:5005` (this machine; `~/.config/little-coder/models.json`), so model runs go through
`workflow-lock --need hearth-engine`. **Real runs on it: 40 sessions.** Seven were longer: the recordings `main-1`, `main`, `steer`, `stop` (the
first two stopped early on a fault of the probe) and the example three times, 28 to 39 s each. The other 33 were one-word prompts to
find the `/clear` fault: 13 with the probe, 20 with the adapter. One of the probe's waited 2 minutes on an approval it didn't answer, with
the lock held. The recording `dialogs` and the timer test needed no model.

Scratch files are in `target/aihub-pi/` of this worktree: `tools/probe.py` (records), `tools/clean.py` (makes the fixtures),
`tools/dialogs.ts` (an extension with one command per dialog), `rec/`, `agent/` and `work/`. The runs set `PI_CODING_AGENT_DIR` to
`agent/`, so nothing went to `~/.pi/agent`: no session files, no settings. What a run does leave outside: the `checkpoint` extension makes
`~/.little-coder/checkpoints/<session file>/`; those of these runs were deleted. The launcher also patches its bundled pi and merges two
keys into the agent directory's `settings.json` at each start, as every start by the user does.

**Launching.** `little-coder --mode rpc` works as it is: the launcher passes unknown arguments on and hands pi its stdin and stdout.
It is ready 0.4 to 0.6 s after the start. `~/.local/bin/little-coder` is a wrapper that also sets `LITTLE_CODER_PERMISSION_MODE=accept-all` unless it is
set already, so the user's sessions ask for nothing; with `manual` the gate asks. Closing stdin ends it with exit 0 within 0.03 s when idle.

**What pi 1.10.0 did:**

- **Ids.** `message_end` has no entry id, and the entry is stored right after the event is sent, in the same step
  (`agent-session.js:829-843`), so a `get_entries` sent on receiving the event finds it. The entries are the same in memory and in the
  file, so rows named after them are the same live and in history. The file appears with the first assistant message.
- **Turn.** `agent_start`, then per response `turn_start` … `turn_end`; `agent_settled` closes it, after queued messages too.
- **Prompt.** `streamingBehavior` may always be sent: `disposition` says `started`, `queued` or `handled` (an extension's command,
  answered when the command is over, dialogs included). `steer` is delivered after the running tool call, `followUp` when the run would
  end, both in the same run.
- **`prompt` and `clear_queue` sent together** are carried out in the other order. The prompt then lands in the aborted run: its row
  appears and gets no answer. A client sees it as interrupted.
- **Abort** kills a running command (`Command aborted`), unlike Codex and Claude, and ends with an empty assistant message, `stopReason`
  `aborted`. **With a dialog open it waits for the dialog** (5 s in the recording, until the probe cancelled it), so the adapter has to
  cancel dialogs itself.
- **Tool calls in an aborted or failed message** never get a result (89 of 89 in the user's sessions); a client would show them as running.
- **Dialogs** have no tool call id, but `tool_execution_start` comes first. The gate in `manual` mode asks with `confirm` for commands and
  with a `select` (`Apply`, `Deny`, `Apply all (this session)`) for writes. A dialog that times out is closed without a word.
- **Plan mode asks nothing here** (read, not run): little-coder counts every mode but the terminal's as unattended (`plan-mode/index.ts`
  `isBatchRun`) and writes its assumptions into the plan instead. Its questions would need a change in little-coder.
- **Effort**: an unknown level is accepted and turned into another (`nonsense` gave `off`, `medium` gave `high`). **Model**: an unknown one
  is refused. Neither saves a default over RPC (`persist` isn't set); a model switch has no event of its own, only a `model_change` entry.
- **Compaction** is no turn. The command answers when it is done (5 s here), aborts a running turn first, and prompts are refused
  meanwhile. A refused one (`Nothing to compact`) still sends `compaction_start` and `compaction_end`. `contextUsage.tokens` is null until
  the next response.
- **`/clear`** replaces the session inside the process: `handled`, a new `sessionId`, no event.
- **History**: a session's branch is its last entry's chain of parents; 175 of the user's 421 files have branches. The largest file is
  33 MB, so `get_entries` without `since` is best kept for sessions without a file.
- **Subagents** (`dispatch`) are child processes; only the call and its result show (read, not run).
- Thinking is sent without its text, as Claude's is: the clients show a `summary` as text in the transcript, and the user hides pi's
  thinking (`hideThinkingBlock`).

**pi 1.4.0 (the `pi` command) against 1.10.0.** `rpc-types.d.ts` and `json-event.js` are identical, and so is the session version (3). What
differs, from the two builds and the changelog, not run: a SIGTERM during 1.4.0's shutdown cuts it short; it leaves tool calls
that hadn't started when a turn was aborted without a result; two prompts at once on an idle session can fail one of them; new sessions and
forks from a session opened by path are stored beside that file. The adapter should work with it given `program` `pi`, whose wrapper prints a
path and a version on stdout first; lines that aren't JSON are skipped. Without little-coder's extensions there is no permission gate, so no
approvals.

**`/clear` soon after a start ends pi.** `~/repos/little-coder-extensions/extensions/llama-server-progress/index.ts:169-175` registers its provider again
0, 0.5 and 3 s after it loads and after each `model_select`. `/clear` makes the old handle invalid, so the next timer throws `This extension ctx is
stale`, uncaught, and the process exits with code 1. Tested without a model, twice each, watching 5 s: `/clear` 0 s after the start, dead 0.5 s
later; after 1 s, dead 2.0 s later; after 4 s, alive. The same must hold within 3 s of a model change (read, not run). It comes from the
extension, not from the adapter or RPC mode, so the terminal should have it too (not tried). The hub sees `Closed` with that error in its
reason, perhaps just after `Replaced`. The fix is the extension's: catch the error in the timer, or clear the timers on
`session_shutdown`. Not changed here, since it is the user's and outside this brief.

**Closing during a command**: `close` ended pi and its `sleep 60` too. Pi writes the call's result (`Command aborted`) and the empty aborted
message as it ends; those rows are in the file and were not sent live, so a client that kept the live rows lacks them until it reads the history.

**Times on the user's files** (421 files, read only, a debug build): `list` 20 in 0.05 s, all in 0.9 s; the last 50 rows of the largest, 33 MB,
in 0.25 s. The hub's 10 s for `past` is ample.

**The trait's table**, the little-coder column from what happened (the other two as in `briefs/done/aihub-codex.md`):

| Point | Claude (mod) | Codex (recorded) | little-coder (recorded) |
| --- | --- | --- | --- |
| Who names the session | the hub, before launch | Codex, in `thread/start`'s reply | either: `--session-id`, or `get_state`. **`/clear` changes the id while the process runs** |
| Processes | one per session, in tmux | one `app-server` for all sessions, and for `models`, `past`, `history` with none open | one per session, ready in about 0.5 s; `past` and history of a closed one read the session files; `models` starts one with `--no-session` |
| Prompt during a turn | queued | `turn/start` steers; `thread/queue/add` queues | `prompt` with `streamingBehavior`, which may always be sent; the reply says `started`, `queued` or `handled`; refused during a compaction |
| Interrupt | `$.turn.abort` | `turn/interrupt` with the turn's id | `clear_queue`, then `abort`, with open dialogs cancelled, since `abort` waits for them; kills the command |
| Model | the `commands` milestone's work | by name; an unknown one is accepted and fails the next turn | `set_model` with provider and id, refused when unknown; no event, only a `model_change` entry |
| Effort | the same | one list per model | `set_thinking_level`; an unknown one is **silently changed**, so the adapter checks it against the list |
| Turn's end | `turn_end` | `turn/completed` | `agent_settled`; a compaction outside a turn has only its own two events |
| Row ids | the transcript's uuid | item ids, the same live and in history | entry ids, from `get_entries` after each `message_end`; the same live and in history |
| History | JSONL, read backwards | `thread/turns/list`, by cursor | the file, along the parents of the current leaf; `get_entries` until there is a file |
| Approvals | none | server requests, answered by id | `confirm`, for commands, in `manual` mode only: the user's wrapper sets `accept-all`; no call id |
| Questions | `AskUserQuestion` | `item/tool/requestUserInput` (behind a flag) | `select` (also the approval of a write), `input`, `editor`; a timeout closes one without a word |
| Subagents | agents with transcripts | threads of their own on the same connection; history works by their id | child processes; only the call and its result (read, not run) |
| Limits | `claude-usage` | percent and reset time, 5 hours and weekly | none (local models) |
| Spend per session | percent of the weekly limits | tokens only | tokens and cost, in `get_session_stats` |
| notify, ask, review | the plugin's tools | `dynamicTools` at `thread/start` only; an MCP server also covers resumed threads | an extension (not tried) |

**Does the trait need a change?** Yes, the four that `briefs/aihub-backend.md` step 3 now has: `Replaced`, `Interrupted` with the dropped texts, a session's own slash
commands, and aborts and answers that overtake a prompt. Nothing more came up in the real runs. Two things for the wrapper: the hub must set
`LITTLE_CODER_PERMISSION_MODE` itself in `Config::env` if it wants approvals, and a write's approval arrives as a `Question`, not as an `Approval`.
