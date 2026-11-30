# Brief: milestone 3 stage 2, hook mode and the MCP `notify` tool

Role: worker. Branch: `worktree-m3-hooks` from `main`. Files it may touch: everything under
`crates/claude-notify/`, the root `Cargo.toml` only to add workspace dependencies, and this brief. Not
`~/.claude/settings.json`, `~/.claude.json` or any other Claude Code config: registering the hooks and the
server is stage 4's, through nix.

## The symptom

What has to exist at the end: `claude-notify hook`, run by Claude Code's hooks, pings the phone when a session
waits on the user and when a long turn finishes; `claude-notify mcp` serves `notify` and `reachable` over
stdio. Context is in `plans/MILESTONE3.md` (decisions 4 and 6, the Design section, stage 2). Stage 3 adds
`ask`, `answer` and the answer injection to the same hook and server code, so leave room for them: one
`hook` entry that dispatches on `hook_event_name`, and one MCP server type.

## The evidence

- Stage 1 is on `main`: `src/config.rs`, `src/ntfy.rs` (`publish`, `Message`), `src/reachability.rs`
  (`check`). Its findings are in `briefs/done/m3-s1-ntfy-client.md`.
- `crates/claude-usage/src/mcp.rs` is a working `rmcp` stdio server in this workspace (`tool_router`,
  `Parameters`, `ServerHandler`); follow its pattern. `rmcp`, `schemars` and `tokio` are workspace
  dependencies.
- Hook input is JSON on stdin with `session_id`, `transcript_path`, `cwd` and `hook_event_name`, plus
  per-event fields (Notification has `message`; Stop has `stop_hook_active` and possibly the last assistant
  message). Check https://code.claude.com/docs/en/hooks.md for the exact fields in Claude Code 2.1.332 and
  for how a hook's exit code and output are treated; save a real sample of each event's input as a fixture if
  you can capture one.
- Stop's input says nothing about how long the turn ran. A UserPromptSubmit hook can record when the turn
  started, per `session_id`, under `$XDG_STATE_HOME/claude-notify/`.
- A temporary ntfy runs on jupiter: `server = "http://jupiter.tail9cc75d.ts.net:2586"`. A config with a token
  that can publish is at
  `/tmp/claude-1000/-home-norpie-repos-claude/7505f234-e1ea-4d0f-847f-5236f071705f/scratchpad/ntfy/config.toml`.
  The user's phone is subscribed to topic `claude`, so for your own runs copy that config and set
  `topic = "claude-test"`; read messages back with
  `curl -H "Authorization: Bearer <token>" 'http://jupiter.tail9cc75d.ts.net:2586/claude-test/json?poll=1'`.
  Don't stop or restart that server, and don't write into its directory.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- `claude-notify hook`:
  - Notification: sends "waiting for you" with the hook's message.
  - UserPromptSubmit: records the turn's start; sends nothing.
  - Stop: sends "turn finished" only when the turn ran at least the threshold (config `long_turn_secs`,
    default 120), with the start of the last assistant message if the input has it. Removes the start record.
  - Every message names the host and the project (the git root's directory name of `cwd`, a worktree under
    `.claude/worktrees/` mapped to its repo), e.g. title `jupiter · claude: waiting for you`.
  - A hook must never break the session: it exits 0 and prints nothing on stdout whatever fails (no config,
    ntfy down, bad input), logs the failure to stderr, and returns within a few seconds (keep the publish
    timeout short here). Unknown events are ignored.
  - Config can turn each event off (`[hooks] notification = true`, `stop = true`).
- `claude-notify mcp`: `notify(title, body, priority?, tags?)` publishes with the host and project added, and
  returns the message id and the reachability as text, e.g. `sent; phone online` or
  `sent; phone offline since 14:02, it arrives when it reconnects (cached 12h)`; `reachable()` returns the
  reachability alone. The project comes from the server's working directory. A publish failure is a tool
  error with the reason, not a crash.
- Tests: each hook event on fixture input, against a stub HTTP server (what is sent, and that nothing is sent
  below the threshold or for a disabled event); the hook's exit code and empty stdout on failures; the
  project name for a repo and a worktree; the MCP tools called through `rmcp` against the stub. Lint and
  `nix develop -c cargo nextest run --workspace` pass.
- In Findings: one real run of each hook event with Claude Code (for example
  `claude -p --settings <file with the hooks> ...` with the config pointing at `claude-test`) and one real
  session calling `notify` through `--mcp-config`, with what arrived on `claude-test`. Stop the processes
  you start, by PID, and check they are gone.

## Findings
