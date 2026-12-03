# Brief: `hub` stage 5, actions: prompt, abort, a note to a subagent

Role: worker. Branch: `worktree-hub-s5-actions` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`. Not `crates/claude-app/` (app stage 4 adds the buttons after this), not `nix/`, `docs/code.md`,
`STATUS.md` or `plans/`.

## The symptom

What has to exist at the end: stage 5 of `plans/hub.md`, decision 6 there. A client can, on a session:

- **send a prompt**: submitted as if typed, queued until the session is idle when a turn is running;
- **abort the turn** that is running (as Esc does);
- **send a note to a running subagent**, which it reads at its next step.

Commands reach the mod through its long-poll (`/mod/poll`'s reply already has a `commands` list reserved for
this). Each command has an id and a result the client sees (done, queued, refused with a reason such as the
session or agent being gone). Not ending a session. Additions only to the protocol, as before.

## The evidence

- The mod API: the types in `/tmp/claude-1000/bundled-skills/2.1.332/*/plugin-authoring/types/claude-code.d.ts`
  (stage 1 read them there; if the path moved, find the current copy), and the probe's notes on `$.prompt.submit`
  and `$.turn.abort` in `investigations/APP_HUB.md` and `briefs/done/hub-probe.md`. Find what the API offers for
  a message to a running subagent; if nothing fits, say so and propose the nearest thing rather than faking it.
- The hub and mod as they are: `crates/claude-hub/`, `plugins/hub/hooks/register.ts`, and the findings of
  stages 1–4 in `briefs/done/hub-s*.md`. Every `$.http.fetch` is cut at 30 s; a reload kills in-flight fetches.
- The user's sessions run in bypass-permissions mode.
- The hub may be running as a user service on this machine (`systemctl --user status claude-hub`) and the mod
  is enabled in every session: test on a temp socket and port as earlier stages did, and don't stop or
  restart the user's service.

## What was ruled out, and how

- Ending a session from a client: not wanted (decision 6).

## What a good answer looks like

The stage's exit: from the test client (`watch` commands on stdin, as for answers), on a live interactive
session in tmux: a prompt sent while idle runs; one sent mid-turn runs after the turn ends; abort stops a
running turn; a note reaches a running background subagent and it acts on it. Unit tests for the command
queue and results, `tests/serve.rs` round trips without a live session. Lint and tests pass. Findings has what
you ran and saw, the new protocol messages, and the lines for `docs/code.md`.

## Findings

Worker log, 2026-12-03. Not marked large: the worker writes the code itself.

### The mod API (19:53)

From `/tmp/claude-1000/bundled-skills/2.1.332/82ba27f13d1b656f927f87df83c92570/plugin-authoring/types/claude-code.d.ts`
(Claude Code 2.1.332):

- **Prompt**: `$.prompt.submit({ text, asUser: true })` (l. 3870, `PromptSubmitArgs` l. 12606). A plugin's
  prompt is "a turn of its own, once the session is idle"; the promise resolves "once the prompt entered the
  session and its turn started, or it was queued behind the running one" (`PromptSubmitResult`, l. 12751), or
  to `{ drop: reason }`. `asUser: true` reads it bare, as typed, without the "plugin sent a message" frame. The
  result doesn't say whether it started or queued, so the mod tells by whether a main turn was running, and
  marks it started at the main `turn.start` whose `text` is the prompt's.
- **Abort**: `$.turn.abort({ turnId })` (l. 3862): the main loop's running turn, by the id its `turn.start`
  gave; rejects when it isn't the running turn. The mod keeps the main turn's id from `turn.start` to
  `turn.complete`.
- **Note to a running subagent**: `$.session.append({ agentId, message: { type: 'user', content: [text
  blocks] } })` (l. 3813, `SessionAppendArgs` l. 14917): the row "waits for the next request of its loop",
  goes out as a reminder under a line naming the plugin; an `agentId` "that names no running loop is
  refused". That is the decision's "note a running subagent reads at its next step", so it is used. The
  alternative, `$.session.send({ to: { agentId }, text })` (l. 3801, SendMessage's own delivery, framed as a
  peer's), resumes a finished subagent instead of refusing, which is more than a note; not used.

### Design (19:53)

- **Constraint found**: `crates/claude-app/src/board.rs` matches `Event` exhaustively and builds
  `SessionInfo`/`SessionState` by hand (tests), and this stage may not touch the app. So no new `Event`
  variant and no new field on `SessionInfo`/`SessionState`: command results travel as a new `ServerMsg`
  (which the app matches with a `_` arm), broadcast to every client outside the numbered event log, and re-sent
  after every login's catch-up so a reconnecting client has them.
- **Client → hub**: `ClientMsg::Command { session_id, command_id, action }`, `action` one of `{type: prompt,
  text}`, `{type: abort}`, `{type: note, agent_id, text}`. The client picks `command_id`; a repeat of a known
  id is answered with that command's current state, not run again (a safe retry after a drop).
- **Hub → clients**: `ServerMsg::Command(CommandInfo { session_id, command_id, action, status, reason, by,
  sent_ms, updated_ms })` on every change, to every client; refusals before the command exists (unknown
  session, bad command) to the sender only. `status`: `pending` (at the hub), `delivered` (the mod took it),
  `queued` (a prompt behind the running turn), `done` (the prompt's turn started; the turn aborted; the note
  accepted by the subagent's loop), `refused` (with `reason`), `lost` (the mod took it and never said: a reload
  or the session's end).
- **Hub → mod**: `/mod/poll` answers at once with `commands: [{command_id, type, ...}]` when any are pending
  (a held poll is woken). `Hello.commands: true` says the mod runs them; a session whose mod doesn't is refused
  `unsupported` (mod 0.2.0 ignores `commands`).
- **Mod → hub**: `ModEvent::CommandResult { command_id, status: queued|done|refused, reason, at_ms }` in
  `/mod/events`.
- **Timeouts at the hub**: pending and not taken in 30 s: `refused not_delivered` (a headless session doesn't
  poll); taken and no word in 60 s: `lost`. A new mod copy's hello makes `delivered` ones `lost`; the session's
  end makes pending ones `refused session_ended` and taken ones `lost`.
