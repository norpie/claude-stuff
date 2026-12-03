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

Worker log, 2026-12-03, from 20:57. Not marked large: the worker writes the code itself.

### What is there (20:57)

- `claude` 2.1.332 has `--session-id <uuid>`: the hub picks the session id itself, so the client gets it at
  once and the new session's hello is matched by id, not by tmux pane. `--agent <name>` and `--model <alias>`
  exist.
- The user manager's PATH (`systemctl --user show-environment`, and the running hub's `/proc/<pid>/environ`)
  has `/run/current-system/sw/bin`, where `claude` and `tmux` 3.8 are. So on this machine both resolve under
  systemd as things are; config keys for the commands cover a machine where they don't.
- `~/.claude/agents/` is empty here; this repo has six in `.claude/agents/`. None of the enabled plugins
  (self-compact, hub) has agents.
- `~/.claude/settings.json` has `permissions.defaultMode: default` and `skipDangerousModePermissionPrompt`:
  bypass mode isn't in the settings, so it comes from how the user starts `claude`. A config key for extra
  arguments (`claude_args`) covers it; the default is none.
- `serve(Config)` is called by the app's tests (`crates/claude-app/tests/hubs.rs`), so `Config` gets no new
  field: the start options go in through a new `serve_with(config, Options)`.

### Design (20:57)

- **Config** (`config.toml`, all optional): `roots` (paths, `~/` expanded; none: starting is off), `models`
  (default `opus`, `sonnet`, `haiku`), `default_model` (none: claude's own, from the settings),
  `tmux_session` (default `claude-hub`), `tmux_socket` (a path for `tmux -S`; none: the user's default
  server), `tmux` and `claude` (the commands, default from PATH), `claude_args` (extra arguments).
- **Paths**: a client names a root as the hub gave it and a path under it, `/`-separated. Every component must
  be a plain name (no empty, `.`, `..`, NUL); the result is canonicalized and must still be under the
  canonical root (a symlink out is refused). New folder names: one plain component, no leading `.`, at most
  255 bytes; `create_dir`, so an existing name is refused, never overwritten.
- **Listing**: folders only, hidden ones left out, sorted; each with whether it has a `.git` and its branch
  (read from `HEAD`, following a worktree's `gitdir:`); the folder's own git state; and the agents for it:
  `.claude/agents/*.md` from the folder up to the root, then the user's (`$CLAUDE_CONFIG_DIR` or
  `~/.claude/agents`), the nearer one winning a name; name and description from the front matter.
- **Starting**: the hub makes the session id, creates the tmux session when missing (its first window is
  used), else a new window, in the folder (`-c`), named after it; the window runs the user's login shell, and
  the hub types the `claude` line into it (`send-keys -l`, then Enter), so the session gets the user's
  normal environment as if started by hand and the shell stays when claude exits. Arguments are single-quoted
  where needed; ones with `'` or `\` are refused. Status: `starting` → `launched` (pane known) → `ready`
  (the mod's hello for that session id) or `failed` (reason; after 90 s with no hello, `no_hello` with the
  pane's last lines). A late hello still makes it `ready`.
- **Under systemd**: a tmux server the hub starts is in the service's cgroup, and stopping the service would
  kill it and every session in it. The module sets `KillMode=process`. (Superseded: that wasn't enough;
  see "Under systemd" below.)

### Code (21:12)

- 75dfd35 `feat(hub)`: protocol additions, `src/server/folders.rs` (roots, path checks, listing, git
  state, creation, agents), `src/server/start.rs` (the start config and options, the starts kept, the
  tmux launch, the hello wait), the config keys, `serve_with(Config, Options)`, the client loop's new
  arms, `watch` commands `roots`, `ls`, `mkdir`, `start`. Tests: unit tests for the path checks
  (`..`, `.`, empty parts, absolute, symlinks out, missing, files), listing, git state (detached,
  worktree file), creation (existing names, files, links, bad names), agents (nearest wins, folded
  descriptions, no front matter, above the root ignored), the shell quoting, the line, the starts kept;
  `tests/serve.rs` drives a hub with a stand-in tmux script: list and create over the WebSocket with
  refusals; a start's tmux calls, `launched`, `ready` on the hello, a repeated id, refusals that run no
  tmux, `no_hello` with the pane's lines, a late hello, `untrusted`; starting off with no roots.
- ecaabb5: the trust dialog (below) is reported at once as `untrusted`.
- 96d28a9: a start's `ready` and the session's `SessionUpdated` go out on two channels and a client can get
  them in either order (seen live); the doc says so and the test takes either.

### Live run, from 21:06

Hub from this worktree's debug build: `serve --mod-socket /tmp/hub-s7/mod.sock --state-dir
/tmp/hub-s7/state --listen 127.0.0.1:47917 --config /tmp/hub-s7/config.toml` (log `/tmp/hub-s7/hub.log`):
root `/tmp/hub-s7/root`, models haiku and sonnet, tmux session `hub-s7` on its own server
`/tmp/hub-s7/tmux.sock`, `claude = /tmp/hub-s7/bin/claude-s7` (a wrapper setting `CLAUDE_HUB_SOCKET` and a
no-op `claude-notify` first on PATH), `claude_args` = `--plugin-dir` this worktree's `plugins/hub`,
`--settings '{"enabledPlugins":{"hub@claude-stuff":false},"remoteControlAtStartup":false}'`, `--debug-file`.
`watch` paired from `pair`'s payload, in a tmux server of its own (`/tmp/hub-s7/watch.sock`), log
`/tmp/hub-s7/watch.log`.

- **Listing and creating**: `ls` of the root showed `existing/ @feat-x` (a `.git` with only `HEAD`); of
  `existing`, its agent `pirate (project)`. `ls 1 escape` (a link to `/tmp/hub-s7/outside`) and `ls 1 ..`:
  `bad_path`; `/tmp/hub-s7/outside` as a root: `unknown_root`. `mkdir 1 - newproj` created it; again:
  `exists`; `../x`: `bad_name`; under `escape`: `bad_path`. Nothing appeared in `outside`.
- **Starting: the trust dialog.** The first start, in the new `newproj`, typed the line into pane `%0`, and
  claude stopped at "Is this a project you created or one you trust?": no hello, so after 90 s `no_hello`
  with the dialog in `output`. Claude asks for every folder not trusted in `~/.claude.json`. Trusting
  `/tmp/hub-s7/root` once (a start there, answered Yes in the pane) made later starts in `newproj` come up
  with no dialog: **a plain folder is trusted through a trusted parent; a git repo isn't** (a fresh
  `git init` repo under the trusted root, `realrepo`, got the dialog; so did `existing`). The user's
  `~/repos` is trusted, so a folder made by the hub there starts at once, but a repo the user has never
  opened by hand stops at the dialog. After ecaabb5 the hub sees the dialog in the pane within 2 s and
  says `untrusted` with it; answering Yes in the pane brought the hello and `ready` 10 s later.
- **Starting: the rest.** At the root: `launched` in `%1`, hello and `ready` 15 s later (after the dialog),
  on the board as `/tmp/hub-s7/root %1 connected`. A prompt sent to it (stage 5) ran: PINEAPPLE. In
  `newproj` (trusted through the root) the hello came within a second of `launched`. With `agent pirate`
  (from `/tmp/hub-s7/root/.claude/agents/`): ready in a second, and a prompt "Say hello in one short
  sentence." got "Ahoy, matey, good to have ye aboard!". Refused with no tmux run: agent `nobody`
  (`unknown_agent`), model `opus` (not in the list: `unknown_model`), `../outside` (`bad_path`), a root
  not configured (`unknown_root`).
- The sessions run in claude's default permission mode ("manual mode on" in the status line): bypass mode
  isn't in the user's settings (above), so it takes `claude_args = ["--dangerously-skip-permissions"]` (or
  `--permission-mode bypassPermissions`) to match the user's own sessions. Not set by default: the
  user's call.
- The shell in these panes was bash: a tmux server takes its `default-shell` from `$SHELL`, and the hub
  here ran from the agent's bash. Under systemd `$SHELL` is fish (next run).
- Killing the hub left the tmux server and its sessions running; they said hello to the next hub.

### Under systemd, from the nix build (21:14–21:22)

`nix build .#claude-hub`, run as transient user units (`systemd-run --user --unit=claude-hub-s7-test<n>`,
the user manager's environment, as the module's service gets) on `/tmp/hub-s7/mod-sd.sock`, port 47918,
`/tmp/hub-s7/config-sd.toml` (tmux server `/tmp/hub-s7/tmux-sd.sock`, session `hub-s7sd`, `claude` a
wrapper that runs `claude` from the shell's PATH and records the shell's environment in
`/tmp/hub-s7/env-sd.txt`). A second `watch` paired with it (`/tmp/hub-s7/watch-sd.log`).

- **PATH**: `tmux` (from the hub) and `claude` (in the pane's shell) both resolve: the user manager's PATH
  has `/run/current-system/sw/bin`. The pane's shell was fish (`$SHELL` under the user manager), the typed
  line with its single-quoted JSON ran in fish, and the session said hello a second after `launched`. No
  `path` option needed on NixOS; a machine whose user manager lacks them has the `tmux` and `claude`
  config keys.
- **TERM**: the panes had an empty `TERM`: the user's `tmux.conf` sets `default-terminal "$TERM"`, and a
  service has no `TERM`, so a server the hub starts gets an empty one. Fixed in 04817e1: when the hub has no
  `TERM` it runs tmux with `TERM=tmux-256color`; the pane then had `TERM=tmux-256color`. A server the user
  started from a terminal is unaffected.
- **Stopping the hub killed every session it started, and `KillMode=process` didn't help.** With the
  default kill mode the tmux server (in the service's cgroup) died with the hub, and its claude with it.
  With `KillMode=process` systemd left the server running ("remains running after unit stopped" in the
  journal), yet it was gone a moment later and the session's debug log showed its terminal closing
  (`EIO`) at the same millisecond. Cause: tmux (3.8, built with systemd) puts each pane in a scope
  `tmux-spawn-*.scope` with `PartOf=` the unit its server runs in (`systemctl --user show <scope> -p
  PartOf` gave `PartOf=claude-hub-s7-test3.service`), so stopping the service stops every pane, and the
  emptied server exits. Fixed in 05e3ba1: under systemd (`INVOCATION_ID` set) the hub runs `new-session`
  through `systemd-run --user --scope --collect`, so a server it starts lives in a scope of its own
  (`run-p…scope`) and the panes are `PartOf` that. Then: with the default kill mode, `systemctl --user
  stop` left the pane running claude; the next hub got its hello and a prompt sent through it ran
  (GUAVA); a second start went into a new window of the same tmux session. The module keeps the default
  kill mode. When the user's default tmux server is already running, `new-session` only talks to it and
  the scope ends at once.
- Each tmux server started here also started the user's tmux-autoreload helper (`bash
  tmux-autoreload.tmux -f` and an `entr`), which outlives its server; a server the hub starts on the
  user's default socket would do the same, as one the user starts does. Mine were killed by PID.

### Lint, tests, checks

- Lint clean; `cargo nextest run --workspace`: 486 passed before the last two fixes, `-p claude-hub` 157
  passed after each; `nix flake check`: all checks passed (with the module's new options in the full
  evaluation).

### New protocol messages (additions only; no new `Event` variant, no `SessionInfo`/`SessionState` field)

- Client → hub after login: `ClientMsg::Roots`; `Folder { root, path }`; `CreateFolder { root, path, name
  }`; `Start { start_id, root, path, model, agent }`. Before the login each is refused `bad_message`.
- Hub → client: `ServerMsg::Roots(StartOptions { roots, models, default_model })`,
  `Folder(FolderListing { root, path, folders: [FolderEntry { name, git, branch }], git, branch, agents:
  [AgentChoice { name, description, source }], reason })` and `FolderCreated(FolderCreated { root, path,
  name, reason })` to the sender; `Start(StartInfo { start_id, root, path, model, agent, status:
  starting|launched|ready|failed, session_id, tmux_pane, reason, output, by, sent_ms, updated_ms })` to
  every client on each change, to the sender alone for a repeated id or a malformed one. Starts aren't
  replayed after a reconnect (send the same `start_id` again). Reasons: listing `unknown_root`,
  `bad_path`, `not_found`, `not_a_folder`, `read_failed`; creating those and `bad_name`, `exists`,
  `create_failed`; starting `off`, `unknown_root`, `bad_path`, `not_found`, `not_a_folder`,
  `unknown_model`, `unknown_agent`, `bad_start`, `tmux_failed`, `untrusted`, `no_hello`.
- The app matches `ServerMsg` with a `_` arm, so it builds unchanged.

### Config options

`config.toml`: `roots` (absolute or `~/`; none: starting is off), `models` (default `opus`, `sonnet`,
`haiku`), `default_model` (unset: claude's own), `tmux_session` (default `claude-hub`), `tmux_socket`
(unset: the user's default server), `tmux` and `claude` (the commands; default from PATH), `claude_args`.
The module `services.claude-hub`: `roots`, `models`, `defaultModel`, `tmuxSession`, `claudeArgs`.
`serve_with(Config, Options { projects_dir, start })` beside `serve` (unchanged, starting off).

### Open

- **Bypass mode**: sessions the hub starts run in claude's default permission mode, because bypass isn't in
  the user's settings. `claudeArgs = [ "--dangerously-skip-permissions" ]` would match their own sessions;
  the user's call, unset meanwhile.
- **Trust**: a git repo the user hasn't opened by hand stops at claude's trust dialog; the hub says
  `untrusted` with the dialog's text, and the start turns `ready` once it is answered in the pane. Whether
  the hub should answer it (keys into the pane, or writing `~/.claude.json`, which every running claude
  rewrites) is for the user to decide. A folder the hub creates under a trusted root (the user's `~/repos`
  is) needs no answer.
- The trust check reads the dialog's wording ("Yes, I trust this folder", claude 2.1.332); a new wording
  falls back to `no_hello` after 90 s.
- Plugin agents aren't listed (none of the user's enabled plugins has any); built-in agents aren't offered.
- Starts live in memory (the last 64): a hub restart forgets them; the sessions themselves come back by
  their hellos.
- Not tried live: a start on the user's default tmux server (by design: the tests used their own servers),
  and two hubs' worth of clients starting at once (starts are serialized in the hub).

### Lines for `docs/code.md`

Under `crates/claude-hub/`:

- `src/server/folders.rs`: folders under the roots: `resolve` (a client's path, each step checked to stay
  under the root), `list` (subfolders with their git state), `create` (one plain name, never over
  anything), `git_state` (branch from `HEAD`, worktree `gitdir:` files), `agents` (`.claude/agents/*.md`
  from the folder up to the root, then the user's).
- `src/server/start.rs`: starting sessions: `StartConfig` (roots, models, tmux, the `claude` line), the
  folder listing and creation answers, `request` and `run` (session id made by the hub, a window in the
  hub's tmux session, the line typed into the user's shell, then waiting for the hello: `ready`,
  `untrusted` from the trust dialog, or `no_hello`), `Starts` (the last 64). Under systemd the tmux
  server is started in a scope of its own (tmux makes panes `PartOf` the server's unit).

And amend: `src/protocol.rs` also has the start types (`StartOptions`, `FolderListing`, `FolderCreated`,
`StartInfo`); `src/server/mod.rs` `serve_with(Config, Options)`; `src/server/clients.rs` answers `roots`,
`folder`, `create_folder` (on blocking threads) and `start`, and forwards start changes;
`src/server/config.rs` the start keys (`FileConfig::start_config`); `src/watch.rs` `roots`, `ls <root>
[<path>]`, `mkdir <root> <path>|- <name>`, `start <root> <path>|- [<model>|-] [<agent>]` (a root by its
number from `roots`); `tests/serve.rs` the start tests with a stand-in tmux script. `nix/home-manager-hub.nix`
options `roots`, `models`, `defaultModel`, `tmuxSession`, `claudeArgs`.
