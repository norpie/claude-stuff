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
  kill it and every session in it. The module sets `KillMode=process`.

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
