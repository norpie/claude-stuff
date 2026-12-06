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

- Step 1 (ced818a): `src/server/exit.rs` (`exit_dialog`, `answer`, `confirm`), spawned from `/mod/poll` in
  `src/server/mod.rs` for each `Stop` the mod takes; `start.rs`'s `Tmux` takes the session's socket
  (`socket`, over `tmux_socket`); `State::command_status`. The dialog is read only below its last title
  line, so the words in the transcript don't count; a cursor not on "Exit and stop tasks" is moved Up, and
  Enter goes only with it there (three rounds, then left to the user). Without a `tmux_pane` nothing changes
  (the end ends `lost` as before). No protocol change: the client sees `done` and the session's end.
- Step 2 (da02c17): `tests/serve.rs` `end_at_exit_dialog`, with the fake tmux's exit-dialog mode:
  `the_hub_answers_claudes_exit_dialog_when_a_client_ends_the_session` (Enter alone, with `-S <socket>`)
  and `the_exit_dialogs_cursor_is_moved_up_to_exit_before_enter` (Up, Up, Enter). With the spawn taken out
  the first fails ("the dialog wasn't answered"), so it tests the change.
- Checks: lint clean; the five nix packages build (`nix build .#claude-usage .#claude-notify .#claude-hub .#claude-workflow .#claude-tui`, exit 0); `cargo nextest run --workspace`: one run stopped at a claude-app test
  (`an_unreachable_hub_is_marked_and_its_sessions_go_stale`, 6.7 s, right after a full clippy build); it
  passed alone, and the rerun with `--no-fail-fast` was 935/935.
- Step 3, real run 01:00 to 01:02: temp hub from this worktree's debug build (`--mod-socket
  /tmp/hub-exit/mod.sock --state-dir /tmp/hub-exit/state --listen 127.0.0.1:47961`, an empty config), a
  `watch` client paired to it, claude 2.1.332 (haiku) in `tmux -L hub-exit` with this worktree's mod
  (`--plugin-dir`, `CLAUDE_HUB_SOCKET`, `hub@claude-stuff` off) in a scratch git folder.
  - With a background `sleep 300` running, `stop <session>` from watch: hub log `Pending`, `Delivered`,
    `stop w…-1: answered the exit dialog of e59fd16c in %0`, `Done`, `end e59fd16c (prompt_input_exit)`;
    watch showed `stop done` and the session `ended` two seconds after the stop; the pane printed
    `Resume this session with:` and the `sleep 300` was gone.
  - A second session with no background work: `stop` went `Done` and the session ended, as before.
  - Everything from the run stopped (hub, watch, the tmux server) and `/tmp/hub-exit` and the scratch's
    `~/.claude/projects/-tmp-hub-exit-scratch` removed. Trusting the scratch folder left its entry in
    `~/.claude.json`, as earlier runs' scratch folders did.
- Open: a session not in tmux (no `tmux_pane`) still ends `lost` at this dialog; reporting the dialog to
  the client as a state would need a protocol change (not made). The mod's `runStop` could also stop every
  background task before `/exit`, but it only tracks the running turn's tasks, and the mod isn't in this
  brief's files.
