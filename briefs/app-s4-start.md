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
