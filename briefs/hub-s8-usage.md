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

Worker log, 2026-12-03, from 21:30. Not marked large: the worker writes the code itself.

### What is there (21:40)

- `claude_usage::view::View` is `Serialize` only (no `Deserialize`), and its `state` is the whole
  `daemon::State` (snapshot, forecasts, resets, factors, ingest, shared). A typed copy in the protocol
  would be a second copy of that shape and drift; the app is Tauri with a JS UI, as is the desktop
  window, so the JSON is what both draw from.
- The desktop window (`claude-usage-app/src/data.rs`) loads `view::load(dir, 4, now)` and says
  "unavailable" in words when `state.json` or `usage.db` is missing; `watch.rs` watches the directory
  (the daemon replaces `state.json` by a rename), debounces (300 ms quiet, 3 s at most), and reloads
  every 60 s anyway.
- The trust dialog (claude 2.1.332, from `/tmp/hub-s7/watch.log`): "Quick safety check: Is this a
  project you created or one you trust?", then `❯ No, exit` / `  Yes, I trust this folder`, "Enter to
  confirm · Esc to cancel". **The cursor starts on "No, exit"**: a bare Enter would end claude.
- `claude-app` calls `serve_with_projects(config, ..)` in its tests and builds no `Options` or
  `StartInfo` literal; the other worker's tree (`worktree-app-s4-start`) has no `StartInfo` use yet.

### Design (21:40)

- **Usage in the protocol**: `ServerMsg::Usage(UsageInfo { available, view, reason, updated_ms })`,
  `view` a `serde_json::Value` holding exactly the JSON `claude_usage::view::View` serializes to (what
  the desktop window draws). The client library gets no new dependency. `reason` when unavailable:
  `off` (the hub reads no usage dir), `no_daemon` (no `state.json` or `usage.db` there), `read_failed`.
  Sent after the login's catch-up, and to every client when it changes; `ClientMsg::Usage` asks for it
  again. `updated_ms` is when the hub read it.
- **In the hub**: `src/server/usage.rs` (server feature, which now takes `claude-usage` as a
  dependency): a task watching the usage dir with `notify` (the directory, for the rename), debounced
  like the desktop's, plus a 60 s tick that also retries the watch for a directory made later; each
  reload runs `view::load` on a blocking thread and is sent only when it differs from the last
  (`generated_at` left out of the comparison). The latest is in a `tokio::sync::watch`, so a client
  always gets the newest and a slow one skips stale ones.
- **Config**: `usage_dir` (default `claude_usage::store::default_state_dir()`, the daemon's own
  default), `usage_windows` (weekly windows of history, default 4 like the desktop). `serve` and
  `serve_with_projects` read none (`off`), so tests never read the user's data. Module: `usageDir`.
- **Auto-trust**: in the start's watch loop, on the dialog: if the line with `❯` is "Yes, I trust this
  folder", send Enter; if it is "No, exit", send Down, look again, and send Enter only once the cursor
  is on Yes. Never Enter with the cursor anywhere else. Up to 3 tries, then `untrusted` as before.
  On success the start is published with `trusted: true` (a new `#[serde(default)]` field on
  `StartInfo`, an addition; still `launched`) and then turns `ready` on the hello. Chosen over writing
  `~/.claude.json` because every running claude rewrites that file (a lost update would be silent),
  its format is claude's own, and the keys act only on the pane the hub made for this start. Config
  `auto_trust` (default true, decision 14) to turn it off. Only starts the hub made reach this code,
  and `check` already confines them to a folder under a root (canonical, symlinks out refused).
