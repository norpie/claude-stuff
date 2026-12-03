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

Worker log, 2026-12-03, from 20:16. Branch `worktree-app-s4-actions`. Not marked large: the worker writes the
code itself.

### Design (20:30)

- `src/commands.rs`: each session's commands by id (`Commands`): this app's own from the moment it sends one
  (`sending`, shown as `sending` until the hub's first word), and every client's from `ServerMsg::Command`. A
  word older than the one held (`updated_ms`) is ignored; a later one may change a settled command (the hub
  corrects a `lost`). `place` puts a conversation's commands among its items, each after the last item from no
  later than it was sent (the hub's clock, the same machine's as the rows'); prompts and aborts in the
  session's conversation, a note in its agent's. 64 kept per session, settled ones dropped first.
- **Reconnects**: the hub resends recent commands after each login's catch-up, so states carry on. On each
  `Connected`, this app sends again its commands the hub hasn't acknowledged (a repeated id is answered, not
  run again): the client library drops a message whose send fails on a dying connection. A snapshot from a new
  hub run (`run_id`) marks the unsettled commands it had heard `lost (hub_restarted)`.
- `Hubs::command` (Tauri `command`): refuses here when the machine is offline, the session ended or
  disconnected, the agent of a note finished or unknown, the text empty or over the hub's 100,000 bytes; ids
  `app-<ms>-<n>`. `TranscriptHead.waiting_prompts`: the session's prompts not yet started.
- The page: a composer under the transcript (fixed screen, so the keyboard shrinks the list, not the
  composer). In the session's transcript it sends a prompt; while a turn runs its hint says the prompt waits
  until the turn ends (and how many wait), and a stop button opens a confirmation ("can't be undone; a shell
  command the turn is running keeps going in the background"). In a running agent's transcript it sends a
  note, with the hint that the agent reads it at its next step and may set aside what goes beyond its task.
  Hidden for an ended session or a finished agent; disabled with the reason when the machine is offline or the
  session disconnected. Drafts kept per transcript while the app runs. Each command is an item in the
  transcript: the text in a dashed bubble, who sent it, and its state in words (refusal reasons spelt out).
- Found on the phone and changed (20:27): a prompt that started showed twice (the command's bubble, then its
  row as "You"). A started prompt now marks the first row after it with the same text (`Item::Prompt.via`:
  "You · from this phone") and its command item is left out; one still waiting, or whose row isn't kept,
  stays a command item. The list now follows the bottom when the composer grows (a `ResizeObserver` on the
  scroller: the abort confirmation hid the last item), and the composer has more bottom padding (it sat
  under the gesture bar).

### On the phone (20:23 to 20:29, Galaxy S24 Ultra)

Hub `serve --mod-socket /tmp/app-s4/mod.sock --state-dir /tmp/app-s4/state --listen 0.0.0.0:47940` (log
`/tmp/app-s4/hub.log`), one interactive haiku session in tmux session `app-s4` from `/tmp/app-s4/scratch`
(branch `actions`, `--name actions-demo`) with `--plugin-dir` this worktree's `plugins/hub` (mod 0.3.0),
`CLAUDE_HUB_SOCKET`, `--settings '{"enabledPlugins":{"hub@claude-stuff":false}}'` (only `hub@inline` in the
debug log), a no-op `claude-notify` on `PATH`; manual permission mode, Bash prompts approved in tmux. Paired
by paste beside the user's own hub (both named jupiter; told apart by port).

- **Prompt while idle: runs.** PINEAPPLE typed in the composer with the keyboard up (the composer and Send
  sat above the keyboard): pending, delivered, done in the same second; the terminal showed it and the model
  replied PINEAPPLE; the app showed it in the transcript.
- **Prompt mid-turn: queued, then runs.** During a 60 s `work.sh` turn the composer said "A turn is running:
  a prompt waits until it ends", with the stop button. GUAVA sent: "Queued: runs when the current turn ends",
  the hint added "1 prompt waiting"; at the turn's end it went to Started and the model replied GUAVA.
- **Abort: stops the turn.** The stop button opened the confirmation (can't be undone; a shell command keeps
  going in the background); "Stop turn": "Stop requested from this phone · The turn stopped", the session
  went idle. As stage 5 found, `work.sh` went on in the background and its completion started a turn later.
- **A note reaches a running background subagent.** In the general-purpose agent's transcript the composer
  became "Note to this agent" with the hint that it may set aside what goes beyond its task. "Also say how many
  lines work.sh printed in total." went to "Delivered: the agent sees it at its next step"; the subagent's
  transcript has it as "Note from the hub plugin, not from the user", and its report said "It printed 61
  lines in total: 60 tick lines and then all-done".
- **A refusal shows its reason.** An abort sent from a `watch` client while idle showed live in the
  transcript as "Stop requested from watch-test · Not carried out: nothing was running" (`not_busy`).
- **Survives a restart of the app** (the reinstall): the hub's catch-up brought the commands back; started
  prompts marked "You · from phone (SM-S928B)" (after a restart the app no longer knows they were its own),
  the abort's line kept. A prompt sent after: "You · from this phone".
- One tap on Send right after closing the keyboard with Back did nothing; the next tap sent. Likely the tap
  landed during the keyboard's closing animation under `adb input`; not seen with the keyboard up.
- Teardown: the test hub removed in the app (the user's 47810 hub left), the session ended with its tmux
  session, the watch client with it, the hub stopped by PID; nothing from `/tmp/app-s4` left running.

### What the user should try

On the real hub, once the main checkout's app is rebuilt: send a prompt to an idle session, and one while it
works (watch it go queued, then start); stop a turn from the phone; open a running background agent and send
it a note.

### Open

- Commands this app sent before a restart show as from "phone (model)", not "this phone" (the app keeps no
  list of its ids across restarts; matching `by` to the device name would mislabel a second phone of the same
  model).
- Abort leaves a running Bash going (stage 5's finding; the confirmation says so). The aborted Bash call shows
  as ok in the transcript, since its result says it moved to the background.
- Not tried live: a command sent as the connection drops (the resend of unacknowledged ones is unit-tested),
  and a hub restart with commands in flight (marked `lost (hub_restarted)`, unit-tested).

### Lines for `docs/code.md`

- `crates/claude-app/src/commands.rs`: each session's commands (this app's from sending, every client's from
  `ServerMsg::Command`), their place among a conversation's items, the resend of unacknowledged ones after a
  reconnect.
- `crates/claude-app/src/hubs.rs`: also `command` (a prompt, abort or note through the client's outbox).
- `crates/claude-app/src/lib.rs`: also the `command` command.
- `crates/claude-app/ui/transcript.js`: also the composer (prompt, note, abort with its confirmation) and the
  command items.
