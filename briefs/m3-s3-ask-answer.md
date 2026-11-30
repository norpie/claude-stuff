# Brief: milestone 3 stage 3, `ask`, `answer` and answers back into the session

Role: worker. Branch: `worktree-m3-ask` from `main`. Files it may touch: everything under
`crates/claude-notify/`, the root `Cargo.toml` only to add workspace dependencies, `Cargo.lock`, and this
brief. Not any Claude Code config outside temporary files passed with `--settings`/`--mcp-config`.

## The symptom

What has to exist at the end: a session asks the user a question on the phone and keeps working; the answer
reaches the session without Claude having to poll for it, by its next tool call, or at the end of the turn;
Claude can also choose to wait for it. Context is in `plans/MILESTONE3.md`: decisions 5–7, the Design section
(ntfy messages, state, session link, MCP tools), stage 3, and the log entries for stages 1 and 2.

## The evidence

- Stages 1 and 2 are on `main`: `src/config.rs`, `src/ntfy.rs` (with `Action::Http`), `src/reachability.rs`,
  `src/hook.rs`, `src/mcp.rs`, `src/origin.rs`. Findings in `briefs/done/m3-s1-ntfy-client.md` and
  `briefs/done/m3-s2-hooks-notify.md`, including real hook inputs from Claude Code 2.1.332 under
  `crates/claude-notify/tests/fixtures/hooks/`.
- Hook output: https://code.claude.com/docs/en/hooks.md. PostToolUse, UserPromptSubmit and Stop accept
  `hookSpecificOutput.additionalContext` (check the exact JSON for each); Stop blocks with
  `{"decision": "block", "reason": ...}`, and `stop_hook_active` is true when the turn is already continuing
  because of a Stop hook. After 8 blocks in a row Claude Code ends the turn anyway; the count resets on a
  tool call.
- Answers were checked by hand on the temporary ntfy (`jupiter.tail9cc75d.ts.net:2586`, log at 15:07): a
  message to topic `claude` with three `http` actions, each posting its option to `claude-reply-test1` with
  `Authorization: Bearer <reply token>`, came back as a message on that topic when the user tapped one. The
  reply token belongs to user `replier` with write-only access to `claude-reply-*`; it's in
  `/tmp/claude-1000/-home-norpie-repos-claude/7505f234-e1ea-4d0f-847f-5236f071705f/scratchpad/ntfy/reply-token`
  and the full-access one in `.../ntfy/token` next to it. ntfy allows at most 3 actions per message.
- For your own runs use topic `claude-test` and reply topics `claude-reply-test-*` (the phone is subscribed to
  `claude` only), and simulate a tap by POSTing the option to the reply topic with the reply token, as the
  phone does. Don't stop or restart the server on port 2586, and don't write into its directory.
- Which session a question belongs to: hooks get `session_id`, the MCP server doesn't. The plan's first
  candidate is the Claude Code process both descend from. Check first whether Claude Code passes the session
  id to an MCP server or a hook in some simpler way (an environment variable; look at `/proc/<pid>/environ`
  of a running `claude-notify mcp`), and say in Findings which you used and why.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- A SQLite store under the state dir (`rusqlite` is a workspace dependency) with the questions of the plan's
  Design section, shared by the MCP server and the hooks. Hooks that read it must stay fast (no network) and
  must not fail the session when it's missing or locked.
- Config: `reply_token_file` (the write-only token the buttons carry). The full token stays the one that
  reads replies.
- MCP tools:
  - `ask(question, options, timeout_secs?)`: 1–3 options (ntfy's action limit), timeout default 1800. When
    the phone is offline or unknown, it sends nothing and returns `unreachable` with the reason, so Claude
    goes on with its default. Otherwise it publishes the question with one button per option and returns
    the id at once.
  - `answer(id, wait_secs?)`: the answer, `pending`, or `timed out`; `wait_secs` (capped at 300) waits for
    it. Returning an answer here marks it delivered so the hooks don't repeat it.
  - The server listens on the reply topics of its open questions while it runs, and on start catches up on
    replies it missed (ntfy's `since`). A reply that isn't one of the options is ignored.
- Hooks:
  - PostToolUse and UserPromptSubmit add every answer (and every timeout) not yet delivered for this session
    as `additionalContext`, naming the question and its id, and mark them delivered.
  - Stop: undelivered answers block the turn with them as the reason. Otherwise, open questions block it once
    (not when `stop_hook_active`), naming them and saying Claude can wait with `answer` or end the turn. Only
    a turn that really ends sends stage 2's "turn finished".
  - Skipped events log one line to stderr (stage 2's silent skips made a broken run hard to diagnose).
- Tests: the store; `ask` with a stub server (the published JSON with its actions, unreachable sends
  nothing); `answer` pending, answered, timed out, waiting; each hook's output on fixtures with and without
  pending answers; Stop's block and its `stop_hook_active` case; a reply that isn't an option. Lint and
  `nix develop -c cargo nextest run --workspace` pass.
- In Findings: one real session (`claude -p` with `--settings` and `--mcp-config`, topic `claude-test`) that
  asks, keeps working on something else, receives a simulated tap, and mentions the answer after its next
  tool call; and one where it waits with `answer`. Stop every process you start, by PID, and check it's gone.
  The check on the real phone is the lead's.

## Findings

15:45, worker, branch `worktree-m3-ask` (from `main` at 63f8b19).

**What exists.** In `crates/claude-notify`:

- `src/store.rs`: SQLite `questions.db` in the state dir (WAL), one row per question: id, session, process,
  project, question, options (JSON), reply topic, asked at, timeout, answer, answered at, delivered at, held
  at (Unix seconds). Timed out isn't stored: it's `answer IS NULL` past `asked_at + timeout_secs`.
  `record_answer` takes only one of the options, only while open, first reply wins. The hooks'
  `take_undelivered` / `take_unheld` select and mark in one `BEGIN IMMEDIATE` transaction, so two hooks never
  pass on the same answer. `open_existing` (the hooks') doesn't create anything, waits at most 1 s on a lock,
  and treats a missing file or one without the table as no questions.
- `src/ask.rs`: checks a question (1-3 distinct non-empty options, timeout 1..43200 s, default 1800), makes
  the 12-character id from `/dev/urandom`, builds the message (title `<host> · <project>: question`, the
  question as body, priority 4, tag `question`, one `http` button per option posting the option to
  `<reply_topic_prefix><id>` with `Authorization: Bearer <reply token>`, `clear: true`), and `sync` reads the
  reply topics with `ntfy::poll` (`GET /<t1>,<t2>/json?poll=1&since=<oldest asked_at>`, full token). A reply
  that isn't an option logs one line to stderr and is ignored.
- MCP (`src/mcp.rs`): `ask(question, options, timeout_secs?)` checks reachability first: offline or unknown
  returns `unreachable: <reason>. Nothing was sent; go on with your default.` and stores nothing. Otherwise
  it publishes, stores, and returns `asked (id X); phone online. Keep working: ...`. No `reply_token_file` is a
  tool error naming the key. `answer(id, wait_secs?)` returns the answer, `Your question X (...) timed out
  after 30m ...`, or `pending: no answer yet to X (...)`; it reads ntfy itself each second while waiting
  (`wait_secs` capped at 300) and marks what it returns delivered. A background thread polls the reply topics
  of every open question in the store every 3 s while the server runs; its first pass is the catch-up after a
  restart (`since` is the question's ask time). `claude-notify mcp` takes `--state-dir`.
- Hooks (`src/hook.rs`): PostToolUse and UserPromptSubmit return
  `{"hookSpecificOutput": {"hookEventName": ..., "additionalContext": ...}}` with every settled question not
  yet delivered (`The user answered your question X ("...") on the phone: "blue".` or the timeout sentence).
  Stop, before stage 2's logic: undelivered answers continue the turn with them (also when
  `stop_hook_active`); otherwise open questions not yet held continue it once, listing them and saying Claude
  can wait with `answer` or end the turn (not when `stop_hook_active`). Only a Stop that lets the turn end
  removes the start record and may send "turn finished". Skipped events log `claude-notify hook: skipped:
  <why>` to stderr; Claude Code doesn't show a 0-exit hook's stderr to Claude.
- Config: `reply_token_file` (the write-only token for the buttons; relative to the config's directory like
  `token_file`) and `reply_topic_prefix` (default `claude-reply-`; the runs used `claude-reply-test-`). The
  prefix wasn't in the brief; it let the runs stay off `claude-reply-*` names the phone might use.

**Which session a question belongs to.** Claude Code 2.1.332 sets `CLAUDE_CODE_SESSION_ID` in the
environment of the MCP servers it starts (seen in `/proc/<pid>/environ` of `claude-usage mcp` and of the
test `claude-notify mcp`), equal to the hooks' `session_id`; hooks get it in their environment too. That is
the first key. It goes stale on `/clear`: checked in an interactive session (tmux, own socket) that the hooks'
`session_id` changes (`6fe7dcd2...` to `174c4d00...`) while the MCP server keeps running, same PID, with the
old value. So a question also stores its server's parent process (`<pid>:<start time>` from
`/proc/<pid>/stat`, so a reused pid doesn't match), and a hook takes the questions of its `session_id` or of
any of its ancestors (`src/process.rs`). The session covers `--resume` (a new process, same id); the process
covers `/clear` (same process, new id). Checked live after `/clear` (run 6 below).

**Stop: `additionalContext`, not `decision: "block"`.** The first Stop run used `{"decision": "block"}`; it
worked, but Claude Code showed the user `stop hook problem · ctrl+o to see` (`stop-hook-error` in the
stream). The hooks reference says Stop also takes `hookSpecificOutput.additionalContext`: it continues the
turn with the same loop limits (`stop_hook_active`, the 8-continuation cap that resets on a tool call), and is
labelled "Stop hook feedback" with no error notice. The hook uses that now; run 4 shows the turn still
continues.

**Free text.** ntfy's action types are `view`, `broadcast`, `http` and `copy`, at most three
(https://docs.ntfy.sh/publish/); none takes typed input, so answers are options only.

**Tests.** 30 new (99 in the crate, 252 in the workspace): `tests/store.rs` (round trip, open until the
deadline, only an option and only while open, first reply wins, take once per session, held once, the
process match and a reused pid, no store / a file without the table, the texts), `tests/ask.rs` (through
`NotifyServer` against the stub, which now also answers `GET /<topics>/json` with replies a test adds: the
published JSON with its three buttons and the stored row, offline and unknown send nothing, bad questions,
no reply token, pending then answered with the poll's path and full-token auth, a reply that isn't an option,
timed out (a late reply doesn't count), waiting 1 s then a reply arriving mid-wait, unknown id, the catch-up
pass, no store), `tests/answers.rs` (PostToolUse passes each answer on once and then the timeout, another
session's answers stay, UserPromptSubmit records and passes on, Stop continues with answers whether or not
`stop_hook_active` and then sends "turn finished", Stop holds once for open questions and not while
continuing, no store behaves as before; the binary prints the JSON and logs skips, finds a question by its
ancestor process after a session change, and skips a locked store in under 3 s), `tests/process.rs`. The
PostToolUse fixture is a real input from run 1 (`/home/norpie` replaced by `/home/user`). Lint clean;
`nix develop -c cargo nextest run --workspace`: 252 passed.

**Live runs, 15:32-15:44**, the debug binary, config in the session scratchpad (`m3s3/config.toml`: topic
`claude-test`, the reply token, prefix `claude-reply-test-`, `long_turn_secs = 20`), hooks (UserPromptSubmit,
PostToolUse, Notification, Stop) from `--settings` through a wrapper saving each input and output, the
server from `--mcp-config --strict-mcp-config`. A tap was simulated by `m3s3/tap.py`, which waits for the
question in the store and POSTs the option to its reply topic with the reply token. The phone was online.

1. Asks, keeps working, answer after its next tool call (`claude -p`, run1): `ask` returned
   `asked (id kd2ddkhnxzwq); phone online...` at once; tap `blue` at 15:32:48 during a 12 s sleep; the
   PostToolUse at 15:32:54 injected it, and Claude said "Yes, the answer arrived after the first command:
   blue." without calling `answer`.
2. Waits with `answer` (run2): `answer(id, wait_secs 60)` returned `... on the phone: "no".` about a second
   after the tap at 15:34:11; the next PostToolUse didn't repeat it. The 18 s turn sent no "turn finished".
3. Stop holds, then a timeout (run3, `decision: "block"`; run4 again with `additionalContext`): ask with
   `timeout_secs 20`, Claude ends the turn; Stop listed the open question; Claude called `answer` with
   `wait_secs 40` and got `... timed out after 20s without an answer; go on with your default.` The
   following Stop (`stop_hook_active: true`) let the turn end and sent `turn finished` (`after 23s`). Run 4
   showed no `stop-hook-error`.
4. Unreachable (run5, `phone = "nosuchphone"`): `unreachable: phone reachability unknown (no tailscale peer
   named nosuchphone). Nothing was sent; go on with your default.`; nothing stored or published.
5. After `/clear` (run6, interactive in tmux in this worktree, with `--allowedTools`): the question was stored
   under the old session `50c2ca41...` with process `2788644:9741045` (the Claude Code process), the tap
   (`red`) was injected at the next PostToolUse of the new session `3cc30ffa...`, and Claude reported it.
   The interactive session was started in the worktree because the scratchpad directory needed accepting the
   trust dialog, which writes to `~/.claude.json`; I declined it.

On `claude-test`: four questions with two buttons each and three "turn finished" messages. Every process
started was stopped or exited and was checked gone by PID (`claude` and the tapper of each run, the tmux
servers and the Claude Code and `claude-notify mcp` under them); `pgrep -x claude-notify` finds nothing. The
ntfy server on 2586 and its directory weren't touched.

**Open.**
- The phone check (tapping a real button on `claude`) is the lead's. The buttons are built as in the 15:07
  hand check, but no button from this code has been tapped on the phone.
- An idle session isn't woken (stage 5). A Stop hold lasts one continuation; with no tool call Claude Code
  would end the turn after 8 continuations, but the hook only continues more than once when new answers
  arrive.
- Stage 4 registers the hooks: `PostToolUse` (no matcher, so every tool), `UserPromptSubmit`, `Notification`
  and `Stop`, all on `claude-notify hook` with a short timeout, and the server; the config needs
  `reply_token_file`. PostToolUse runs the binary on every tool call: one SQLite open and query, no network.
- Old questions are never removed from the store; a pruning pass (say, answered or timed out more than a week
  ago) would keep it small.
- The skip lines on stderr are seen only in debug logs; PostToolUse's `skipped: no answers to pass on` is
  logged on every tool call there.
