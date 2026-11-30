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
