# Brief: `hub` stage 7, starting sessions from a folder

Role: worker. Branch: `worktree-hub-s7-start` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`, `nix/home-manager-hub.nix` and `nix/module-checks.nix` (for new config options). Not
`crates/claude-app/` (another worker is on the app's history paging at the same time and reads the protocol:
additions only, no new `Event` variant or `SessionState`/`SessionInfo` field), not `docs/code.md`, `STATUS.md`
or `plans/`.

## The symptom

What has to exist at the end: stage 7 of `plans/hub.md`, decisions 8 and 9 there.

- The hub's config names roots (such as `~/repos`); a client lists the folders under a root (one level at a
  time, with which are git repos and their current branch), can create a new folder under a root for a new
  project (name checked: no escaping the root, no overwriting), and starts a session in a folder with a chosen
  model and agent (the agents defined for that folder and the user's, listed for the client to pick; the
  models offered as a short list in config with a sensible default).
- The hub starts `claude` in a new window of a tmux session of its own (created when missing), in that folder,
  and the new session shows on the board like any other once its mod says hello; the client gets the result
  of the start (the tmux pane, and the session id once it's known, or the error).
- Nothing reaches outside the roots. The service runs under systemd: make sure `claude` and `tmux` resolve
  there (the module may need a `path` option or the user's profile PATH) and that the started session gets the
  user's normal environment (the user's sessions run in bypass-permissions mode from their settings).

## The evidence

- The hub: `crates/claude-hub/` (`docs/code.md`), config in `src/server/config.rs`, the module
  `nix/home-manager-hub.nix`; stages 1–6 findings in `briefs/done/hub-s*.md`. The mod already reports the tmux
  pane (`$TMUX_PANE`) in its hello.
- Agents: `~/.claude/agents/` and a project's `.claude/agents/` (this repo has some), plus plugin agents.
- The user's hub runs as a systemd user service and the mod is enabled in every session: test on a temp socket
  and port with a temp tmux session name and a temp root (a scratch folder), switch off the user's copy of the
  mod in sessions you start for tests (`--settings`, `briefs/done/hub-s5-actions.md`), and kill what you start.
  Don't touch the user's service, tmux sessions or folders outside your scratch root.

## What was ruled out, and how

- Ending a session from a client: not wanted (decision 6).

## What a good answer looks like

From the test client: list a scratch root, create a folder in it, start a session there with a chosen model,
see it appear on the board with its tmux pane, send it a prompt (stage 5) and see it run; a path outside the
root and a name like `../x` are refused. Run once from the nix-built hub under a systemd user unit (temp
names) so the PATH question is settled. Tests for the root checks and the folder listing. Lint, tests and
`nix flake check` pass. Findings: what you ran and saw, the new protocol messages and config options, the
lines for `docs/code.md`.

## Findings
