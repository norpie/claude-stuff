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

(The worker writes these before any code.)

## Findings
