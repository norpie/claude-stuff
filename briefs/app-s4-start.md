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
