# Brief: the hub ends a session that stops at claude's exit dialog

Role: worker. Branch: `worktree-hub-exit` from `main`. Files it may touch: `crates/claude-hub/`, and
`docs/code.md`. Not `crates/claude-tui/` (stage 5b is working there), `crates/claude-app/`, `plans/` or
`STATUS.md`. Ask the lead (`SendMessage` to `main`) before changing the protocol in a way a client must follow.

## The symptom

From the `tui` stage 3 real run (`briefs/done/tui-s3-acting.md`, around line 360): ending a session from a
client (`E` in the TUI, `Action::Stop`/end in `crates/claude-hub/src/protocol.rs`) when claude has background
work running stops at claude's own dialog, `Background work is running ... 1. Exit and stop tasks`. The hub
neither answers nor reports it: the command ends `lost` ("the session never said what became of it") and the
session stays up until someone presses Enter in its tmux pane. The app (Android) and the TUI both hit this.

At the end: an end asked by a client gets the session ended even when that dialog appears. The client asked to
end, so answering "Exit and stop tasks" is the expected default, as the hub already answers claude's trust
dialog for sessions it starts (`auto_trust`, `src/server/config.rs`, `src/server/start.rs`). If the dialog
can't be recognised reliably, the fallback is reporting it to the client as a state with its choices; say why
in the findings before going that way.

## The evidence

- The hub: `crates/claude-hub/src/` (`protocol.rs` for the end action and its results, `server/` for how an end
  is carried out and how the trust dialog is seen and answered in the pane). `docs/code.md` maps the modules.
- How the hub drives the pane (tmux `send-keys`, `capture-pane` or the mod) is in `server/`; follow the trust
  dialog's path.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- An end on a session with a background task running ends it, and the client gets the normal ended result,
  not `lost`.
- A headless test against a temp hub in the existing style, with a claude stand-in that shows the dialog, if the
  test setup has one; otherwise a real check with a real claude in a scratch folder with a background
  `sleep 120`, on a temp hub on its own tmux session and port (not the user's running hub, not the
  `claude-hub` tmux session).
- Lint clean, workspace tests pass, the five nix packages build.
- The running hubs on jupiter and mars aren't restarted or redeployed: that's the user's deploy.

## Steps

How an end runs now: a client's `Action::Stop` is queued in `State::command`, the mod takes it on
`/mod/poll` (`take_commands`, status `delivered`) and runs `/exit` (`runStop` in
`plugins/hub/hooks/register.ts`). With background work claude stops at its exit dialog, so `session.end`
never fires, and the sweep settles the command `lost`/`no_result` after `COMMAND_RESULT_MS` (60 s). The
hub knows the session's pane from its hello (`tmux_pane`, and `tmux` = `$TMUX`, whose first field is the
tmux server's socket), so it can see and answer the dialog the way `start.rs` answers the trust dialog.

1. **The hub answers the exit dialog** (`src/server/start.rs`, `src/server/mod.rs`). `Tmux` takes an
   optional socket (the session's, from `$TMUX`) over the config's. `exit_dialog(pane)`: where the cursor is
   when the pane shows `Background work is running` with `Exit and stop tasks`, or `None`. `answer_exit`: when
   the mod takes a `Stop` on `/mod/poll`, a task looks at the session's pane every second while the command
   is unsettled and the session hasn't ended (at most `COMMAND_RESULT_MS`); on the dialog it moves the
   cursor Up to "Exit and stop tasks" if it is elsewhere and presses Enter only with it there (three
   rounds at most). A session with no `tmux_pane`/`tmux` is left as now. Unit tests for `exit_dialog` on the
   pane captured from claude 2.1.332. Check: lint, `cargo nextest run -p claude-hub`.
2. **Headless test** (`tests/serve.rs`). The fake tmux gets an exit-dialog mode; a session says hello with a
   pane and a `$TMUX`, a client sends `Stop`, the test's mod takes it, the hub presses Enter on the
   dialog with `-S <socket>`, the mod reports done and the end, and the client gets `done`. A second case:
   the cursor on "Stay" is moved Up before Enter. Check: lint, workspace tests.
3. **Real check and notes** (`docs/code.md`, this brief). A temp hub (own mod socket, state dir, port), a
   real claude with this worktree's mod in tmux server `-L hub-exit`, a background `sleep 300`, `stop` from
   `claude-hub watch`: the command ends `done`, the session ends, the sleep is gone. The five nix packages
   build. Check: the run's log in the findings.

Who builds: I do. Two steps write code and the rest is runs, under the three-step line for a coder.

## Findings

- 00:52, claude 2.1.332, a real session in `tmux -L hub-exit` with a background `sleep 300`, `/exit` typed:
  the pane shows (saved in `/tmp/hub-exit/dialog.txt` during the work)

  ```
  Background work is running
  The following will stop when you exit:
  shell · Sleep for 300 seconds in background
  ❯ 1. Exit and stop tasks
    2. Move to background and exit
    3. Stay
  Enter to confirm · Esc to cancel
  ```

  The cursor starts on 1. Enter there ends claude (`Resume this session with:` printed) and the `sleep` is
  gone. So the dialog can be recognised from the pane: the hub answers it, no fallback state needed.
