# Brief: `hub` stage 8, usage figures to clients, and auto-trust for started sessions

Role: worker. Branch: `worktree-hub-s8-usage` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`, `nix/home-manager-hub.nix`, `nix/claude-hub.nix`, `nix/module-checks.nix`, and in the root
`Cargo.toml` only new entries under `[workspace.dependencies]`, plus `Cargo.lock`. Read-only:
`crates/claude-usage/` (if its library needs a change, say so to the lead). Not `crates/claude-app/` (another
worker builds the app's new-session screen at the same time and reads the protocol: additions only, no new
`Event` variant or `SessionState`/`SessionInfo` field), not `docs/code.md`, `STATUS.md` or `plans/`.

## The symptom

What has to exist at the end: stage 8 of `plans/hub.md` (decision 10), and decision 14.

- **Usage.** When the local `claude-usage` daemon runs, the hub forwards its figures to clients: the limits,
  their forecasts and the history the desktop window shows (`claude_usage::view` builds that window's payload;
  reuse it rather than a second copy of the logic), on login and whenever the daemon's `state.json` changes
  (the desktop app watches it the same way, `crates/claude-usage-app/src/watch.rs`). When the daemon isn't
  there, clients are told usage is unavailable, and nothing breaks. Keep the client library free of the usage
  crate's dependencies (the `server` feature only, and the app must still build for Android): the protocol
  carries plain serde types.
- **Auto-trust (decision 14).** A session the hub starts under one of its roots stops at Claude's trust dialog
  when the folder is a git repo never opened by hand; stage 7 detects it (`untrusted`). The hub accepts it
  itself, only for its own starts under its roots, and reports that it did. Prefer acting on the pane the hub
  already watches (the keys the dialog takes) over writing Claude's own config file, which running sessions
  also write; say in Findings what you chose and why.

## The evidence

- The hub: `crates/claude-hub/` (`docs/code.md`), `src/server/start.rs` (the trust dialog detection), and
  stages 1–7 in `briefs/done/hub-s*.md`.
- `claude-usage`: `crates/claude-usage/src/view.rs` and where it reads from (`~/.local/state/claude-usage/`
  holds `state.json` and `usage.db` on this machine), the desktop window `crates/claude-usage-app/`, and
  `plans/usage.md`, `plans/desktop.md`.
- The user's hub runs as a systemd user service and the mod is enabled in every session: test on a temp
  socket, port, tmux session and scratch root, switch off the user's copy of the mod in sessions you start
  (`briefs/done/hub-s5-actions.md`), and kill what you start. Read the user's usage database only read-only
  (or a copy). Don't touch the user's service, tmux sessions, daemon, or folders outside your scratch root.

## What was ruled out, and how

- The hub running its own usage poller: it forwards the daemon's figures (decision 10).

## What a good answer looks like

From the test client: usage figures on login and an update when `state.json` changes (touch a copy), and
"unavailable" with no daemon state; a start in a scratch git repo that has never been opened goes to `ready`
without anyone touching the pane, and one outside the roots is never auto-trusted. Tests for both. Lint,
tests and `nix flake check` pass; the client library still checks for Android. Findings: what you ran and
saw, the new protocol messages, the lines for `docs/code.md`.

## Findings
