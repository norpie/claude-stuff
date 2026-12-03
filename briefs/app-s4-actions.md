# Brief: `app` stage 4, actions from the phone: prompt, abort, a note to a subagent

Role: worker. Branch: `worktree-app-s4-actions` from `main`. Files it may touch: `crates/claude-app/`. Not
`crates/claude-hub/` or `plugins/hub/` (another worker is on `hub` stage 6 there; message the lead if the
library needs a change), not `nix/`, `docs/code.md`, `STATUS.md` or `plans/`.

## The symptom

What has to exist at the end: the actions part of stage 4 of `plans/app.md` (new sessions and usage come
after their hub stages). From a session's transcript the user can send a prompt (a composer at the bottom,
which says when it will be queued because a turn is running), abort the running turn (with a confirmation
step, since it can't be undone), and from a running subagent's transcript send it a note. Each command's
status shows where it was sent (pending, delivered, queued, done, refused with its reason, lost), updated live
from `ServerMsg::Command`, and survives a reconnect (the hub resends recent commands after the catch-up).

## The evidence

- The protocol and its behaviour: `briefs/done/hub-s5-actions.md` (`ClientMsg::Command` with a client-chosen
  id, sending the same id again is safe; `ServerMsg::Command(CommandInfo)`), `crates/claude-hub/src/protocol.rs`.
  Commands aren't in the numbered event log, so the app needs its own `ServerMsg::Command` handling.
- What abort does and doesn't do: it ends the turn, but a running Bash goes on in the background (no API to
  stop it). Say so where the user aborts, briefly.
- A subagent may decline a note that goes beyond its task: the UI shouldn't promise more than delivery.
- The app: `crates/claude-app/` (`docs/code.md`), stage 3's findings `briefs/done/app-s3-transcripts.md`
  (build, install, the phone over adb, the composer must keep clear of the keyboard).
- The user's hub runs as a systemd user service with the mod enabled in every session: test against a temp
  hub on its own socket and port and a test session with the user's copy of the mod switched off in
  `--settings` (stage 5's findings say how). Don't touch the user's service, sessions, or the hubs paired in
  the app; remove any test hub you pair.

## What was ruled out, and how

- Ending a session from the phone: not wanted (`plans/hub.md` decision 6).

## What a good answer looks like

On the phone against a test hub: a prompt sent while idle runs and shows in the transcript; one sent mid-turn
shows queued, then runs; abort stops a running turn; a note reaches a running background subagent; a refused
command shows its reason. Tests for the command state in the app's model. Lint and tests pass. Findings: what
you ran and saw, what the user should try, the lines for `docs/code.md`.

## Findings
