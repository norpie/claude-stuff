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

### Code (21:45)

- f9c6d40 `feat(hub)`: `ServerMsg::Usage(UsageInfo)`, `ClientMsg::Usage`, `StartInfo.trusted`;
  `src/server/usage.rs` (`UsageConfig`, `load`, `same`, `first`, `run`), the hub's `server` feature
  takes `claude-usage` and `notify`; `serve_with`'s `Options` gets `usage`; every client gets the
  usage after its catch-up and on each change (a `tokio::sync::watch`); config keys `usage_dir`,
  `usage_windows`, `auto_trust`; the trust dialog answered in `start.rs` (`trust_dialog` reads the
  cursor, `Tmux::trust` sends Down, looks again, and Enter only with the cursor on Yes); `watch`
  prints usage and has a `usage` command, and shows "trusted by the hub" on a start.
- 15c9cb2 `fix(hub)`: found live (below): after `state.json` went away the watch was dropped and only
  made again on the 60 s tick, so its return was seen up to a minute late. Now the watch is made
  again at once (on the parent while the directory is missing), and files that came before it are
  read without waiting.
- ed1bb04 `feat(nix)`: module options `autoTrust`, `usageDir`, `usageWindows`; `sqlite` in the
  package's `buildInputs` (rusqlite's bundled build still links `-lsqlite3` under nix, as for
  claude-usage).
- Tests: `usage.rs` unit tests (no daemon, a broken state file, `same` ignoring `generated_at`);
  `start.rs` `the_trust_dialogs_cursor_is_read_from_the_pane`; config tests for the new keys;
  `tests/serve.rs`: `usage_reaches_clients_on_login_and_on_each_change_of_state_json` (no daemon,
  then the store and state appear, a change, a late client, `ClientMsg::Usage`, state removed and
  back, the directory removed and made again), `a_hub_reading_no_usage_says_it_is_off`,
  `the_hub_answers_the_trust_dialog_of_its_own_start` (the stand-in tmux now draws the dialog with
  its cursor; the keys sent are the line's Enter, Down, Enter), and
  `a_trust_dialog_whose_cursor_wont_reach_yes_is_never_confirmed` (three Downs, no Enter, then
  `untrusted`; a path outside the root refused). The serve tests' `next_msg` skips `Usage`, which
  every client now gets after its login; the ping test expects it.

### Live run (21:39–21:45)

Hub from this worktree's debug build on `/tmp/hub-s8/mod.sock`, `127.0.0.1:47927`, config
`/tmp/hub-s8/config.toml` (root `/tmp/hub-s8/root`, tmux server `/tmp/hub-s8/tmux.sock` session
`hub-s8`, `claude` wrapper `/tmp/hub-s8/bin/claude-s8`, the user's mod off by `--settings` and this
worktree's `plugins/hub` by `--plugin-dir`), `usage_dir = /tmp/hub-s8/usage`: a copy of the user's
`state.json` and a backup of `usage.db` taken through Python's sqlite3 opened `mode=ro`. `watch` paired
in its own tmux server (`/tmp/hub-s8/watch.sock`), log `/tmp/hub-s8/watch.log`; hub log
`/tmp/hub-s8/hub.log`.

- **Usage on login**: "usage ok, 4 windows of history, 6 models, 109817 bytes", weekly all 20% (113%
  expected at the reset), Fable 21% (92%). About 110 KB per message with 4 weeks of history.
- **On change**: the percent rewritten to 33 through a temp file and a rename, as the daemon does:
  the clients had it in under a second. A `touch` read the file again and sent nothing (unchanged).
  The `usage` command answered at once.
- **Unavailable**: `state.json` moved away: "usage unavailable: no_daemon" within a second. Moved back:
  with f9c6d40 it came back only on the 60 s tick (fixed in 15c9cb2); after the fix, moving the file
  away and back, and then the whole directory away and back, each showed within a second
  (21:42:51 no_daemon, :52 ok, :54 no_daemon, :55 ok).
- **Auto-trust**: `start 1 fresh-repo haiku` (a `git init` repo never opened): launched 21:43:01 in
  `%0`, "trusted by the hub" at :03, hello and `ready` at :04, nobody touching the pane. The pane
  then showed claude's prompt, and claude itself recorded the folder in `~/.claude.json`
  (`/tmp/hub-s8/root/fresh-repo` `hasTrustDialogAccepted: true`), as when the user answers by hand.
  A prompt sent to it ran (PEAR).
- **Outside the roots**: `start 1 ../outside/repo` refused `bad_path` before any tmux call; the repo
  there was left alone.
- **Turned off**: with `auto_trust = false` a start in `other-repo` failed `untrusted` at +2 s with the
  dialog in `output`, cursor on "No, exit", as in stage 7.
- Under the user manager `XDG_STATE_HOME` is `~/.local/state`, so the service's default usage dir is
  the daemon's (`~/.local/state/claude-usage`); no module option is needed on this machine.
- Stopped by PID: the hub, the `hub-s8` and watch tmux servers, and the tmux-autoreload helper (and
  its `entr`) the `hub-s8` server started. A helper with `TMUX=/tmp/app-s4s/...` belongs to the other
  worker and was left alone.

### New protocol messages (additions only; no new `Event` variant, no `SessionInfo`/`SessionState` field)

- Hub → client: `ServerMsg::Usage(UsageInfo { available, view, reason, updated_ms })`, after the
  login's catch-up (snapshot or replay, then recent commands), to every client when the figures
  change, and to the sender for `ClientMsg::Usage`. `view` is the JSON of `claude_usage::view::View`
  (`generated_at`, `state` as in `state.json`, `history` with `windows`, `models`, `readings`), the
  payload the desktop window draws. `reason`: `off`, `no_daemon`, `read_failed`.
- Client → hub after login: `ClientMsg::Usage` (refused `bad_message` as a first message).
- `StartInfo.trusted: bool` (`#[serde(default)]`): the hub answered the trust dialog; published while
  `launched` and kept through `ready`. A new field on a struct: code that builds a `StartInfo`
  literal (none in `claude-app` at 9cb0da0) needs `trusted: false`.
- The app matches `ServerMsg` with `_`, so it builds unchanged; a client that waits for a specific
  message right after login must now let a `Usage` through (the hub's own tests had to).

### Config options

`config.toml`: `auto_trust` (default true), `usage_dir` (default the daemon's own state dir),
`usage_windows` (default 4, at least 1). Module `services.claude-hub`: `autoTrust`, `usageDir`,
`usageWindows` (all null by default: the hub's defaults). `serve` and `serve_with_projects` read no
usage (`off`), so the app's tests never read the user's data.

### Open

- The trust check reads claude 2.1.332's wording and cursor (`❯`); a new wording falls back to
  `no_hello` after 90 s, a new cursor glyph to `untrusted` after three tries, and in neither case is
  Enter sent.
- About 110 KB per usage message, sent to every client on each daemon poll (every 5 minutes) that
  changes anything. Fine on the LAN and Tailscale; `usage_windows` cuts it.
- Not run under systemd from the nix build this time (stage 7 settled PATH and scopes; this stage
  adds no process). `nix flake check` builds the package and runs its tests.

### Lines for `docs/code.md`

Under `crates/claude-hub/`:

- `src/server/usage.rs`: the `claude-usage` daemon's figures for clients: `UsageConfig` (dir,
  windows, timing), `load` (`claude_usage::view::load` into JSON, or `no_daemon`/`read_failed`),
  `run` (watches the directory for `state.json`, its parent while it is missing, debounced, plus a
  60 s tick; sends a reading only when it differs, `same` leaving out `generated_at`).

And amend: `src/protocol.rs` also has `UsageInfo` (`ServerMsg::Usage`, `ClientMsg::Usage`) and
`StartInfo.trusted`; `src/server/mod.rs` `Options.usage` and the latest reading in a `watch` channel;
`src/server/clients.rs` sends the usage after the catch-up and on each change, and answers `usage`;
`src/server/start.rs` answers claude's trust dialog in its own starts (`auto_trust`: Down, look again,
Enter only on Yes); `src/server/config.rs` `auto_trust`, `usage_dir`, `usage_windows`
(`FileConfig::usage_config`); `src/watch.rs` prints usage and has `usage`. `nix/home-manager-hub.nix`
options `autoTrust`, `usageDir`, `usageWindows`; `nix/claude-hub.nix` takes `sqlite`.

### Lint, tests, checks (21:50)

Lint clean; `cargo nextest run --workspace`: 499 passed (claude-hub 165); the usage and trust tests
passed 8 runs in a row; `nix flake check` (at ed1bb04): all checks passed, the package building with
`claude-usage` and running the hub's tests; `nix develop .#android -c cargo check -p claude-hub --lib
--no-default-features --target aarch64-linux-android` passes, and `cargo tree` without the `server`
feature has no `claude-usage`, `notify` or `rusqlite`.
