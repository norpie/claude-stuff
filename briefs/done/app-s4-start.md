# Brief: `app` stage 4, starting a session from the phone

Role: worker. Branch: `worktree-app-s4-start` from `main`. Files it may touch: `crates/claude-app/`. Not
`crates/claude-hub/`, `plugins/hub/` or `nix/` (another worker is on `hub` stage 8 there; message the lead if
the library needs a change), not `docs/code.md`, `STATUS.md` or `plans/`.

## The symptom

The app's side of hub stage 7 (`plans/hub.md` decisions 8, 9, 14). From the home screen, "New session": pick a
machine, browse its roots and folders (with which are git repos and their branch), or create a new folder for
a new project, pick the model (the hub's list, its default preselected) and an agent (optional; the folder's
and the user's), and start. The start's progress shows (starting, launched, ready, failed with its reason and
output; `untrusted` will soon be accepted by the hub itself, so show it as a passing state), and on `ready` the
app opens the new session's transcript, where the stage 4 composer is ready for the first prompt.

## The evidence

- The protocol: `briefs/done/hub-s7-start.md` (`ClientMsg::Roots`, `Folder`, `CreateFolder`, `Start` with a
  client-chosen `start_id`, repeat-safe; `Roots`, `Folder`, `FolderCreated` to the sender; `Start(StartInfo)`
  to every client on each change; starts aren't replayed after a reconnect; `ready` can arrive just before the
  session's own `SessionUpdated`), `crates/claude-hub/src/protocol.rs`.
- The app: `crates/claude-app/` (`docs/code.md`), stage 3–4 findings in `briefs/done/app-s*.md`.
- The user's hub runs as a systemd user service with real hubs paired in the app: test against a temp hub
  on its own socket and port with a scratch root, a temp tmux session name, and the user's copy of the mod
  switched off in what you start (`briefs/done/hub-s5-actions.md`, `briefs/done/hub-s7-start.md`); kill what
  you start, remove any test hub you pair, and don't touch the user's service, sessions or folders.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

On the phone against a test hub: browse a scratch root, create a folder, start a session there with a chosen
model and agent, watch the progress, land in its transcript and send the first prompt; a refused path or
name shows the hub's reason. Tests for the new-session state in the app's model. Lint and tests pass.
Findings: what you ran and saw, what the user should try, the lines for `docs/code.md`.

## Findings

Worker log, 2026-12-03, from 21:31. Branch `worktree-app-s4-start`. Not marked large: the worker writes the
code itself.

### Design (21:39)

- `src/starts.rs`: `Waiting`, the requests the hub answers to this app alone and with no id (`Roots`,
  `Folder`, `CreateFolder`), matched to their replies by what the reply echoes (root, path, name); a dropped
  connection ends every wait. `Starts`, this app's starts on one hub (16 kept, settled ones dropped first):
  `sending` until the hub's first word, then its `StartStatus`; an older word (`updated_ms`) is ignored.
  Starts aren't replayed after a reconnect, so on each `Welcome` the unsettled ones are sent again with the
  same id (the hub answers with the state and starts nothing). One sent to an earlier hub run is marked
  `lost` instead: the new run doesn't know its id and would start a second session. Unsettled: not ready,
  not lost, and not failed, except `untrusted` and `no_hello`, which still turn ready. A start's view has
  `on_board` once its session id is on the board.
- `Hubs`: `start_options`, `list_folder`, `create_folder` (async, 20 s each, then "the hub didn't answer";
  a hub older than stage 7 ignores the messages), `start_session` (id `app-start-<ms>-<n>`); `BoardView.starts`.
  The run id comes from each `Welcome`, and from the pairing's connection for a fresh pairing (no `Welcome`).
- The page (`ui/start.js`): "New session" in the board card's head (and "Start a session" on an empty
  board). `#new` the machines (skipped with one hub online), `#new/<hub>` the roots (skipped with one),
  `#new/<hub>/<root index>/<path>` a folder: "Start in <folder>" with its branch, the model as chips (the
  hub's default preselected and kept across folders; "Default" when the hub names none), the agent as chips
  (None preselected, the folder's and the user's, with the description), Start; then the subfolders with
  their branches, and "New folder" (a name field; created, it opens). Each folder is a history entry, so
  back goes up. `#start/<hub>/<id>`: the steps (asked the hub, tmux window with its pane, waiting for
  Claude, opening the transcript), `untrusted` as a passing step ("Claude asks whether to trust the
  folder"), a failure's reason in words with the pane's output, `no_hello` as not yet failed. Once its
  session is on the board (not just `ready`, which can come before the `SessionUpdated`) the app goes back
  to where the flow began and opens the transcript, so back from it is home. Unsettled starts of the last
  ten minutes show on the board as "starting" items that open their progress.

### Code (lint clean; `cargo nextest run --workspace` 505 passed after the rebase onto stage 8)

- `bfca3ed` `feat(app)`: `src/starts.rs` (`Waiting`, `Starts`, `StartView`), `Hubs::start_options`,
  `list_folder`, `create_folder`, `start_session`, `BoardView.starts`, the Tauri commands. Unit tests:
  replies matched by what they echo (two listings out at once, another root, a dropped connection, a
  waiter the page gave up on), a start following the hub's word (an older word and another client's start
  ignored), unsettled starts sent again to the same run and lost after a restart, a start not handed over
  forgotten, settled ones dropped first. `tests/hubs.rs` `browse_create_and_start_a_session` against a real
  hub with a stand-in tmux: roots and models, two listings at once, `bad_path`, a folder made, `exists`,
  `bad_name`, a start launched then ready on the hello and on the board, a reconnect mid-start that starts
  nothing more (one `new-session` in the tmux log), `unknown_model`.
- `40e17d3` `fix(app)`: a session just started has no transcript file until its first prompt, so its
  first history request got `unknown_session` and the transcript said "Earlier messages can't be loaded".
  With no rows kept either, that is now the start ("Nothing in this session yet"). Only for
  `unknown_session`: an agent with no file still shows the refusal (`older_pages_through_the_hub` checks it).
- `0827144` `feat(app)`: `ui/start.js` and the screens in `index.html`, `app.js`, `style.css`.
- `e8e51ae` `feat(app)`: after hub stage 8 (`StartInfo.trusted`, auto-trust): `StartView.trusted`, shown
  as "the hub trusted the folder" on the waiting step; `untrusted` now says to answer it in the terminal
  (the hub only reports it when auto-trust is off or failed); a refusal before tmux marks the first step
  ("The hub turned it down").
- Rebased onto `main` after hub stage 8: the test's `Options` takes `usage: Default::default()` and the
  unit test's `StartInfo` `trusted: false` (folded into `bfca3ed`).

### On the phone (21:42 to 21:54, Galaxy S24 Ultra)

Hub from this worktree's debug build: `serve --mod-socket /tmp/app-s4s/mod.sock --state-dir
/tmp/app-s4s/state --listen 0.0.0.0:47941 --config /tmp/app-s4s/config.toml` (logs `/tmp/app-s4s/hub*.log`):
root `/tmp/app-s4s/root` (a `pirate` agent in its `.claude/agents/`, a git repo `existing-repo` on
`feature-x`), models haiku and sonnet with haiku the default, tmux session `app-s4s` on its own server
`/tmp/app-s4s/tmux.sock`, `claude` the wrapper `/tmp/app-s4s/bin/claude-s4s` (sets `CLAUDE_HUB_SOCKET`, a
no-op `claude-notify` first on PATH), `claude_args` `--plugin-dir` this worktree's `plugins/hub` and
`--settings '{"enabledPlugins":{"hub@claude-stuff":false},"remoteControlAtStartup":false}'`. Paired by paste
beside the user's own hub (both "jupiter").

- **Machines**: both showed as "jupiter" with nothing to tell them apart; the picker now shows each one's
  status line ("connected via 192.168.1.94:47941"). With one hub it is skipped.
- **Browsing**: the root (one, so the roots step was skipped) listed `existing-repo feature-x`; the model
  chips had haiku (default) picked, the agent chips None and `pirate project`.
- **Making a folder**: `.hidden` showed "Use one plain name: no slashes, and not starting with a dot"
  (`bad_name` from the hub), `existing-repo` "Something with that name is already there" (`exists`),
  `newproj` was made and opened, `/tmp/app-s4s/root/newproj` on disk.
- **Starting, before stage 8**: with pirate, in `newproj`: asked, tmux window `%0`, then "Claude asks
  whether to trust the folder" as the current step (not a failure) with the pane's text under "What the
  pane shows". Enter in the pane picked "No, exit" (the dialog's default) and claude quit; that start
  stays at the trust step, since nothing reports the exit (on the board it now stops showing after two
  minutes). A second start, answered Yes in the pane: hello 10 s later, and the app went straight to the
  new session's transcript with the composer. "Say hello in one short sentence." ran: "Ahoy, matey, hello
  to ye!", shown as "You · from this phone". Back from the transcript went home.
- **A plain folder under a trusted one** (`newproj/sub`, made in the app, sonnet): launched, ready and in
  the transcript within about 5 s, "Nothing in this session yet." (after `40e17d3`).
- **A refusal**: a folder made in the app, then removed on the host before Start: "That folder isn't
  there any more." (`not_found`) with Back to the folder.
- **A hub restart mid-start**: a start in `existing-repo` (a git repo, so the trust dialog), then the hub
  restarted: the app showed "The hub restarted before the session came up. If it started, it shows on the
  board." and sent nothing again (the new hub's log has no start). Answering Yes in the pane brought the
  session's hello to the new hub, and the progress screen opened its transcript by itself.
- **After hub stage 8** (rebuilt from `main` with auto-trust): a start in a fresh `git init` repo `repo2`:
  the hub answered the dialog ("trusted the folder in %4"), and the app was in the transcript about 3 s
  after Start. The "the hub trusted the folder" note was not caught on screen (it shows only while
  waiting, about a second).
- Teardown: the test hub removed in the app (the user's 47810 hub left), the tmux server killed with its
  sessions, its tmux-autoreload helper and `entr` (started with it at 21:44:14) killed by PID, the hub
  stopped by PID. The user's hub service and tmux untouched. Accepting the dialog (by hand, and stage 8's
  hub) adds the `/tmp/app-s4s/root/...` folders to the trusted projects in `~/.claude.json`, as stage 7's
  runs did for theirs.

### What the user should try

Once the main checkout's app is rebuilt and the hub has `roots` set: New session on the board, pick the
machine, go into a folder under `~/repos` (or make one), pick a model and an agent, Start, and send the
first prompt from the transcript it lands in.

### Open

- A start whose claude exits at the trust dialog (answered No) or never says hello can't be told from one
  still coming up; the progress screen waits, and the board drops it after two minutes.
- Starts live in the app's memory: after an app restart a start's progress screen says it isn't known any
  more (the session still shows on the board once up).
- The agent picked resets on going back to a folder (the model is kept).
- The machines' names are the same when two hubs run on one machine; the picker shows the address to
  tell them apart, the rest of the app doesn't.
- Not tried live: a hub with several roots (the roots step), a hub with no roots ("Starting sessions is
  off"), a hub older than stage 7 (20 s, then "didn't answer"), the board's "starting" items.

### Lines for `docs/code.md`

- `crates/claude-app/src/starts.rs`: starting sessions: `Waiting` (requests the hub answers to this app
  alone, matched to replies by what they echo), `Starts` (this app's starts on one hub, sent again on a
  login to the same hub run, `lost` after a restart), `StartView` (with `on_board`).
- `crates/claude-app/src/hubs.rs`: also `start_options`, `list_folder`, `create_folder`, `start_session`,
  and `BoardView.starts`.
- `crates/claude-app/src/lib.rs`: also the `start_options`, `list_folder`, `create_folder` and
  `start_session` commands.
- `crates/claude-app/src/transcript.rs`: a conversation with no rows whose session has no file yet
  (`unknown_session`) is at its start.
- `crates/claude-app/ui/start.js`: the new-session screens (`#new` machines, roots, a folder with the
  model, agent, start and new-folder forms; `#start/<hub>/<id>` a start's steps), back to where the flow
  began before the new transcript opens.
- `crates/claude-app/tests/hubs.rs`: also browsing, a folder and a start against a hub with a stand-in tmux.
