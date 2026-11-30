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

15:18, worker, branch `worktree-m3-hooks` (from `main` at 48241ba).

**What exists.** In `crates/claude-notify`:

- `src/hook.rs`: `run(input, &Env, config)` dispatches on `hook_event_name`. `UserPromptSubmit` writes the
  turn's start (RFC 3339) to `<state>/turns/<session_id>` and prunes records older than 48 h; it never loads
  the config. `Notification` sends title `<host> · <project>: waiting for you` with Claude Code's `message`,
  priority 4 (3 for `idle_prompt`), tag `hourglass`; only for `permission_prompt`, `idle_prompt`,
  `elicitation_dialog`, `elicitation_url_dialog`, `agent_needs_input` (or no type); `auth_success` and the
  rest send nothing. `Stop` reads and removes the start record, and sends `... turn finished` with
  `after 5m 07s` and the first 300 characters of `last_assistant_message` when the turn ran at least
  `long_turn_secs`. No record (a session started before the hook existed) sends nothing. Other events are
  ignored. A `session_id` that isn't `[A-Za-z0-9_-]+` is refused, since it becomes a file name.
- `claude-notify hook [--state-dir D]` (default `$XDG_STATE_HOME/claude-notify`): reads stdin, always exits
  0, prints nothing on stdout, logs any failure as one `claude-notify hook: ...` line on stderr. The publish
  times out after 4 s (`ntfy::publish_with_timeout`; `publish` keeps 15 s).
- `src/origin.rs`: `project_name(cwd)` is the git root's directory name, with `/.claude/worktrees/<name>`
  stripped first (as `claude-usage`'s `project_of`), else `cwd`'s own name; `host_name()` is the short name
  from `/proc/sys/kernel/hostname`.
- `src/mcp.rs`: `Notifier` (logic, reachability check injectable) behind `NotifyServer` (rmcp, as in
  `claude-usage`). `notify(title, body, priority?, tags?)` returns `sent (id X); phone online`,
  `sent (id X); phone offline since 14:02; it arrives when the phone reconnects, if within ntfy's cache time
  (12h by default)` (a date as well when not today), or `... phone reachability unknown (<reason>)`.
  `reachable()` returns the second half alone. The config is loaded on each call, so a missing or broken
  config is a tool error naming the file, not a failed server start; a publish failure is a tool error
  `not sent: <reason>`. Publishing runs on `spawn_blocking`. The project is the server's working directory.
  `ServerHandler` is one type, so stage 3 adds `ask` and `answer` to the same `#[tool_router]` impl.
- Config: `long_turn_secs` (top level, default 120) and `[hooks]` with `notification` and `stop` (default
  true); unknown keys in `[hooks]` are errors too. `--help` lists them.
- `Cargo.lock` changed (rmcp, schemars, tokio for this crate); no new workspace dependencies.

**From the docs (hooks reference, 2026-11-30) and the real inputs.**
- Plain stdout from a `UserPromptSubmit` hook that exits 0 is added to Claude's context, so the hook must stay
  silent on stdout (it does; a test checks it). Exit codes other than 0 and 2 show a "hook error" notice;
  exit 2 on Stop would keep Claude going. Default command timeout is 600 s (30 s on UserPromptSubmit).
- Notification input: `message`, optional `title`, `notification_type`. `permission_prompt` fires only after
  the prompt has waited about 6 s, and in a terminal only when you seem to be away. The message for a
  permission prompt is just `Claude needs your permission`, without the tool.
- Stop input has `stop_hook_active`, `last_assistant_message`, `background_tasks`, `session_crons`. An
  interrupted turn (Esc) gets no Stop, which is why stale start records are pruned.
- Fixtures in `tests/fixtures/hooks/` are the real inputs from the runs below with `/home/norpie` replaced by
  `/home/user`.

**Tests.** 40 new (69 in the crate): `tests/hook.rs` (each event on the fixtures against a stub ntfy in
`tests/common/mod.rs`: what is sent, the threshold at 119 s / 120 s / `long_turn_secs = 20`, no record,
each event turned off, non-waiting notification types, unknown events, excerpt cut, the id check, pruning;
the binary's exit 0 with empty stdout for ntfy down (under 6 s), ntfy 403, missing config, bad input,
unwritable state dir), `tests/origin.rs` (repo, worktree with its own `.git` file, `.git` file, no repo),
`tests/mcp.rs` (tools through `NotifyServer` against the stub: text, request JSON, offline wording, failed
publish and 403 as tool errors, bad priority, missing config; the binary over stdio: initialize,
tools/list, tools/call `notify` with the project from its working dir), and config keys. Lint clean;
`cargo nextest run --workspace`: 222 passed.

**Live runs, 15:12-15:18**, the debug binary with a copy of the temporary server's config set to
`topic = "claude-test"` and `long_turn_secs = 20`, hooks from `--settings` (scratchpad
`m3s2/settings.json`, through a wrapper that saved each input), no Claude Code config touched:

- `claude -p --settings ...` with a turn that ran a 30 s Python sleep (`sleep 25` itself was refused by
  Claude Code's own foreground-sleep block): UserPromptSubmit recorded, Stop sent
  `jupiter · claude: turn finished` / `after 32s\n\nThe wait finished.` (id `lgkVAif64Ugt`). An earlier
  short turn sent nothing and cleared its record.
- Interactive `claude --settings ...` in a detached tmux (own socket), a Bash command needing permission:
  Notification `permission_prompt` sent `jupiter · claude: waiting for you` / `Claude needs your permission`,
  priority 4 (id `HztyeCVuVFzA`). Notification does fire for a detached terminal session.
- `claude -p --mcp-config m3s2/mcp.json --strict-mcp-config`: the session called `notify` and `reachable`
  and got back `sent (id KYkHKbuBasam); phone online` and `phone online`; the message arrived on
  `claude-test` titled `jupiter · claude: stage 2 MCP test`.
- All hook runs exited 0 with nothing on stderr. The tmux server (PID 2010685) and Claude in it (2010706)
  were ended with `/exit` and checked gone; no `claude-notify` process is left (`ps`). The ntfy server on
  2586 wasn't touched.

**Open.**
- On the phone itself: these went to `claude-test`; a message on `claude` arriving on the phone is for the
  lead with the user (the phone showed online at 15:18).
- The permission message doesn't name the tool. The transcript's last `tool_use` would, but the docs say the
  transcript can lag; left for later if wanted.
- For stage 3: Stop now removes the start record whatever happens; when stage 3's Stop blocks the end of a
  turn, it should decide before this sends "turn finished" (same binary, so it can order them), or the
  phone gets "turn finished" for a turn that goes on. `stop_hook_active` is in the input for that.
- Registering the hooks (`UserPromptSubmit`, `Notification`, `Stop` all on `claude-notify hook`) and the
  server is stage 4's. A hook `timeout` of 10 s is plenty.
