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
