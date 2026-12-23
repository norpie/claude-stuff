# Brief: the machine's orchestrator session in the hub (`orchestrator` stage 6)

Role: worker. Branch: `worktree-orchestrator-hub` from `main`. Files it may touch: `crates/hub-protocol/`,
`crates/claude-hub/` (not `src/tui*` or other clients), `plugins/hub/` only if the mod must report something new,
`nix/` only for a hub module option, this brief. The clients' row is stage 7, a later brief; `claude-tui` and
`claude-app` are off limits here (another worker is in `claude-tui`).

## Where it stands

Built, reviewed and run live (12-23): steps 1 to 3 are done, on `worktree-orchestrator-hub`. For stage 7, read "For the
clients" under Findings. The lead agreed to one line, `role: None,`, in four test fixtures of `claude-tui` and
`claude-app`; nothing else changed there.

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

## Steps

**1. Protocol, the mark, `watch`.** Files: `crates/hub-protocol/src/lib.rs`, `crates/claude-hub/src/state.rs`,
`src/server/start.rs`, `src/server/clients.rs`, `src/server/mod.rs`, `src/watch.rs`; and one line
`role: None,` in the `SessionInfo` fixtures of `crates/claude-tui/src/{board,sessions,notices}.rs` and
`crates/claude-app/src/board.rs` (nothing else there).

- `enum SessionRole { Orchestrator, #[serde(other)] Other }`, snake_case, `Copy` (`Role` is taken by rows).
  `SessionInfo.role: Option<SessionRole>`, `#[serde(default, skip_serializing_if = "Option::is_none")]`.
- `ClientMsg::StartOrchestrator { start_id: String }`, answered with `ServerMsg::Start`. Doc: only for a hub with
  feature `orchestrator`; an older one ignores it. Add it to the two exhaustive matches in `clients.rs` (login refusal
  and `resume`). Until step 2 its handler may answer `failed`/`off`.
- `StartInfo.reason` doc gains `running`: an orchestrator runs already, and `session_id` is that session's.
- `StartConfig.orchestrator_dir: Option<PathBuf>`, default `None`. `State::set_orchestrator_dir`, called in `serve_with`
  beside `set_session_models`.
- `State::hello` sets `info.role` after `cwd`, `agent_type` and `backend` are merged: `Orchestrator` when the backend is
  `claude`, `agent_type` is `orchestrator` and `cwd` is the directory or inside it. Compare as given first, then both
  canonicalized; look at the disk only when the agent type matches. Otherwise `None`.
- Feature `orchestrator` in `HubInfo.features` when `orchestrator_dir` is set and `roots` isn't empty.
- `watch`: verb `orchestrator` (no arguments) sends `StartOrchestrator`; `session_summary` says `orchestrator` for a
  marked session.
- Tests: protocol (a `SessionInfo` without `role` parses to `None` and `None` isn't written; an unknown role parses to
  `Other`; a struct lacking the field, as an old client has, reads a marked one; the message's JSON). State (marked in the
  directory, in a subfolder and through a symlink; not with another agent, another directory, another backend or no
  directory set). Watch (the verb, the summary).

Check: the lint command and `cargo nextest run -p hub-protocol -p claude-hub`.

**2. The start.** Files: `crates/claude-hub/src/server/{start,clients,config,mod,locks}.rs`,
`server/backend/{mod,claude}.rs`, `src/main.rs`, `tests/{serve,codex,little_coder}.rs`, `nix/home-manager-hub.nix`,
`nix/module-checks.nix`.

- Config key `orchestrator_dir` (absolute or `~/`, default `~/.claude/orchestrator` under `home`; no home and no key:
  `None`). Nix option `orchestratorDir` (null: the default), in the module check's full case.
- `StartConfig.sessions_dir: Option<PathBuf>` (default `None`), set in `main.rs` from `locks::default_sessions_dir()`.
- `start::request` serves both messages (the same `start_id` handling); the orchestrator's `StartInfo` has `root` = the
  directory, empty `path`, `agent` = `orchestrator`, no model.
- Its run: `off` when there are no roots or no directory. Then, holding an async mutex in `Shared` until the launch has
  ended (ready or failed): look for a running one; if found, fail with `running` and set `session_id` to its id. Else
  create the directory (`ensure_private_dir` only when it is missing: an existing one keeps its mode) and launch Claude
  with folder = root = the canonical directory. A second request thus stays `starting` until the first has settled, then
  gets `running`, or starts one itself if the first failed.
- "Running": a session on the board with the role, connected and not ended; else a live process in `sessions_dir`
  (`<pid>.json`: `sessionId`, `procStart` equal to `locks::start_ticks(pid)`) whose `/proc/<pid>/cmdline` has
  `--agent orchestrator` or `--agent=orchestrator`, whose `cwd` is in the directory (the same comparison as the mark),
  and whose session the board doesn't show as ended. The second part covers a hub that has just restarted (a mod may
  take up to a minute to say hello again), a session that lost its connection, and one that came up after `no_hello`.
- `Launch.agent_model: bool`: no `--model` at all, so the hub's `default_model` doesn't replace the agent's own model.
  `true` only for the orchestrator.
- Tests in `serve.rs` with the fake tmux: the tmux line and directory (created, no `--model` though a default is set),
  the hello marking the session and the start `ready`; a second refused with the id; two at once give one tmux window
  and one session; after its end another may start; a hub restarted on the same state directory marks the session again
  at its hello, and a live process alone (a child with the right arguments and a `sessions_dir` file) is refused before
  any hello; `off` without roots, and the feature then absent. Config: the key and its default.

Check: the lint command, `cargo nextest run --workspace`, `workflow-land --check`.

**3. Live run** as "What to build" 4 says.

Steps 1 and 2 go to a `coder`, as they are code to a written spec; step 3 stays with the worker, being a run.

## Findings

- **Protocol: a message of its own.** An old hub ignores a message it doesn't know (`clients.rs` `handle`), whereas it
  would read a `Start` with an unknown marker as an ordinary start. A client also never needs to name the directory.
- **Recognised by folder and agent type, not by a recorded id.** Both are in every hello, so the mark survives a hub
  restart and a `/clear` (which changes the id), and a session started by hand gets it too.
- `SessionInfo` is built field by field in test fixtures of `claude-tui` and `claude-app`, so a new field needs a line
  there. The lead agreed to those four lines.

### For the clients (stage 7)

- **Show the row** when `HubInfo.features` has `orchestrator` (from `Welcome` or `Snapshot`). An older hub, or one with
  no `roots`, lacks it.
- **The session** is the one with `SessionInfo.role == Some(SessionRole::Orchestrator)`, `ended` empty and `connected`.
  An ended one keeps its mark until the hub drops it an hour later, so there can be several marked: take the running
  one. A role from a newer hub parses to `Other`: treat it as an ordinary session.
- **Start it** with `ClientMsg::StartOrchestrator { start_id }`. The answer is the usual `ServerMsg::Start`, with `root`
  the directory, an empty `path` and `agent` `orchestrator`. The same `start_id` again gives that start's state, so a
  second try needs a new id.
- **`failed` with `running`**: `session_id` is the one that runs; open it. It may not be on the board yet, just after a
  hub restart. A request made while another client's start is under way stays `starting` until that one has settled (up
  to 90 s), then gets `running`, or starts one itself if the first failed.
- `unknown_agent` means the machine has no `~/.claude/agents/orchestrator.md`; `off`, no roots.

### Choices and limits

- The hub's `default_model` isn't given to the orchestrator, so the model in its agent file holds.
- A start left at claude's trust dialog (`untrusted`) isn't counted as running: a second start then makes a second
  pane, and answering both dialogs would give two orchestrators. The hub answers the dialog itself by default.
- Inside "running", a live process counts only with `--agent orchestrator` in its arguments. One resumed by hand
  without it is known only once its hello has reached the hub.

### Live run (14:40 to 14:42)

A temp hub of the debug build with its own config, port, socket, tmux server and data directory, driven by
`claude-hub watch`:

- The start made the directory (0700), answered the trust dialog and was `ready` in 4 s; the session was marked
  `orchestrator` and ran the agent's Opus 5.6, though the hub's `default_model` was haiku.
- A second request failed with `running` and the session's id.
- The hub restarted: a request 1 s before the session's hello was refused with the same id, from its process alone; the
  session was then marked again.
- Ended with `stop`. One prompt was sent ("ok"), 0.004% of the week.
- Found and fixed: `watch` didn't advance its id after `orchestrator`, so a second one repeated the first's id.

Removed afterwards: the processes, the temp directory and the session's transcript folder. Left: the trust entry
`/tmp/orch-hub.FQ1m/data` in `~/.claude.json`, since running sessions write that file and an edit could lose theirs.

Not in this brief's files: `docs/code.md` doesn't list the `watch` verb `orchestrator`, the feature or the new types.
