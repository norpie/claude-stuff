# Brief: the machine's orchestrator session in the hub (`orchestrator` stage 6)

Role: worker. Branch: `worktree-orchestrator-hub` from `main`. Files it may touch: `crates/hub-protocol/`,
`crates/claude-hub/` (not `src/tui*` or other clients), `plugins/hub/` only if the mod must report something new,
`nix/` only for a hub module option, this brief. The clients' row is stage 7, a later brief; `claude-tui` and
`claude-app` are off limits here (another worker is in `claude-tui`).

## Where it stands

Not started.

## What the user wants (12-23)

The orchestrator becomes a permanent feature: on each machine (each hub) one orchestrator session, a singleton,
shown at the top of the session list in the app and the TUI, clearly apart from the other sessions. Decided:

- **Started from its row** in a client; the hub doesn't start it on its own or restart it. It stays until ended.
- **Its folder is its data directory**, `~/.claude/orchestrator/` (`workflow-projects --dir` prints it), with
  `--agent orchestrator` (`claude-config/agents/orchestrator.md`). That folder is outside the hub's `roots`.

## What to build

Read `plans/orchestrator.md` (decisions and stages 6-8), `workflow/ORCHESTRATOR.md`, then the start path:
`crates/claude-hub/src/server/start.rs`, `server/backend/claude.rs` (`launch`, `claude_line`), `server/config.rs`,
`server/folders.rs`, and `ClientMsg::Start` and `SessionInfo` in `crates/hub-protocol/src/lib.rs`.
`briefs/orchestrator-launcher.md` (Findings 1) walks through a start step by step.

1. **Protocol.** A way to ask for the orchestrator (a `ClientMsg` of its own, or `Start` with a marker; choose and
   say why in Findings), and a mark on its `SessionInfo` (for example `role: Option<Role>`), serde-compatible both
   ways with older clients and hubs: an old client sees an ordinary session, a new client of an old hub sees no
   orchestrator and no start for it. The hub's hello or start options say whether it supports one, so a client can
   leave the row out for an old hub.
2. **Hub.** Start it in the data directory (configurable, default `~/.claude/orchestrator/`, created if missing,
   trusted the way the hub trusts its roots), Claude backend only. Refuse a second while one runs (connected and
   not ended), answering with the running one's id; two clients asking at once get one session. Know which session
   is the orchestrator across a hub restart (by its id recorded in the hub's state, or by cwd plus agent type:
   choose). A session the user started by hand there with `--agent orchestrator` counts as the orchestrator too.
3. **Tests** in the hub's style: the start, the refusal of a second, the mark in the list, a restart, an old
   client's view (deserializing without the new fields).
4. **Live:** a temp hub (its own config, socket and port, its own tmux socket through the hub's test settings,
   never the user's hub or tmux), the orchestrator started through it from `claude-hub` test tooling or a small
   client, seen marked in the list, a second refused; then end it and remove what you made. Use a temp data
   directory, not the user's `~/.claude/orchestrator/`. Keep the session's prompt to one short line so it costs
   little.

Commit, run `workflow-land --check`, then report: the protocol you chose, for the stage 7 worker.

## Findings
