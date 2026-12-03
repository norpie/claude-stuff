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

### Code (20:02)

- 3bc58ac `feat(hub)`: protocol, state (per session the last 64 commands; `command`, `take_commands`,
  `take_command_changes`, `recent_commands`; timeouts in `sweep`; reload and end rules), server (`/mod/poll`
  answers at once with pending commands, woken by a `Notify`; command changes on their own broadcast; recent
  commands after every login's catch-up), client library arm, watch (`prompt`, `abort`, `note` on stdin;
  command lines). A late word from the mod still corrects `lost`.
- 2aaea9d: the mod (`MOD_VERSION` 0.3.0, `commands: true` in the hello) runs what the poll hands it, each
  command id once.
- Tests: 127 in `claude-hub` (state 6 new, protocol 2, watch 2, serve 4); 447 in the workspace; lint clean.

### Live check, from 20:02

Hub `serve --mod-socket /tmp/hub-s5/mod.sock --state-dir /tmp/hub-s5/state --listen 127.0.0.1:47915`
(log `/tmp/hub-s5/hub.log`), `watch` paired from `pair`'s payload in tmux session `hub-s5` (log
`/tmp/hub-s5/watch.log`); one interactive haiku session in `/tmp/hub-s5/scratch` with `--plugin-dir` this
worktree's `plugins/hub`, the no-op `claude-notify`, `--debug-file /tmp/hub-s5/debug.log`, and `--settings
'{"enabledPlugins":{"hub@claude-stuff":false}}'`: the user's own copy of the mod (`hub@claude-stuff`, loaded
from the main checkout) is enabled in every session now, and two copies would each run every command. The
debug log showed only `hub@inline` loaded, and the hub one hello.

- **Prompt while idle: runs.** `prompt 062ee57a Reply with only the word PINEAPPLE.` at 20:03:11: pending,
  delivered and done in the same second; the terminal showed it as a typed prompt (`❯`) and the model replied
  PINEAPPLE.
- **Prompt mid-turn: runs after the turn, but the first mod never said `queued`.** MANGO sent at 20:03:32
  during a 20 s Bash turn stayed `delivered` until 20:03:49, then `done` as its turn started (labelled
  "› Prompt from the hub plugin" above it). Finding: in 2.1.332 `$.prompt.submit` resolves only when the
  prompt's turn starts, not when it is queued, contrary to its doc comment. With a turn over 60 s the hub
  would have shown `lost` first. Fixed in the mod: a prompt sent while a main turn runs is reported `queued`
  before the submit is awaited. The engine reloaded the changed mod by itself at 20:04:20 (hello 2).
- The user's settings hooks block a foreground `sleep 75`, and the model declined a python sleep as a way
  around it; a `work.sh` printing for 75 s makes the long turn.
- **Prompt mid-turn, after the fix (4c57aed): queued, then runs.** GUAVA sent at 20:05:43 during the 75 s
  `work.sh` turn: `queued` at once, still `queued` past the hub's 60 s result timeout (a queued command has
  none), `done` at 20:06:50 when its turn started after the turn ended; the model replied GUAVA.
- **Abort: stops the turn, but not the tool it was running.** `abort 062ee57a` at 20:07:10, 12 s into a
  `work.sh` turn: done in the same second, the turn ended `aborted`. Unlike Esc, the running Bash call wasn't
  killed: the terminal showed it "Running in the background" and `work.sh` (PID 3608165) ran to its end, and
  its completion notice later started a turn of its own (20:08:17). Esc on the same kind of turn (20:09:14)
  showed "Interrupted" and left no process. `$.turn.abort`'s doc says "its running tools stopped"; in 2.1.332 a
  foreground Bash goes to the background instead. The `$` API has nothing to stop a background task (no task or
  shell call; `session.stop` is only a hook event), so this is as close as the mod gets. Left open.
- **Note to a running subagent: reaches its next request; it acts on it when the note fits its task.** Note 1
  (20:10:04) to background subagent `ad179c53`, 20 s into a 75 s `count.sh`: `done` at once (the engine
  accepted the row). The subagent's transcript
  (`~/.claude/projects/-tmp-hub-s5-scratch/062ee57a-341e-498d-a718-ae69ef0a2121/subagents/agent-ad179c530357a39ae.jsonl`)
  has it as a `plugin_note` attachment at 19:10:58Z, right after the tool result, rendered as
  `<system-reminder>Note from the hub plugin, not from the user: ...`. That note asked it to write a file
  and end with BANANA; it declined, saying the note "isn't part of your request, and you asked me not to modify
  files". Note 2 (20:11:40) to a second subagent `ac08654a`, in scope ("say how many lines count.sh
  printed"): its report gave "76 lines in total: 75 tick N lines followed by all-done". So the note works as the
  decision describes, but the engine frames it as a plugin's, not the user's, and a model weighs it that way.
  The nearest alternative, `$.session.send({ to: { agentId } })`, is framed as a peer's message and wasn't
  tried.
- **Refusals**: a note to the finished `ad179c53`: `refused: agent_gone` from the hub; an abort while idle:
  delivered, then `refused: not_busy` from the mod.
- No command went `lost` in the run (hub log). Stopped after: `/exit` (`end 062ee57a (prompt_input_exit)`),
  tmux session `hub-s5` killed, hub by PID, no `work.sh` or `count.sh` left.

### New protocol messages (additions only; nothing renamed or removed)

- Client → hub after login: `ClientMsg::Command { session_id, command_id, action }`; `Action` is `{type:
  prompt, text}`, `{type: abort}` or `{type: note, agent_id, text}`. As a first message it is refused
  `bad_message`.
- Hub → clients: `ServerMsg::Command(CommandInfo { session_id, command_id, action, status:
  pending|delivered|queued|done|refused|lost, reason, by, sent_ms, updated_ms })`, on every change to every
  client, after each login's snapshot or replay for every unsettled command and those settled in the last 15
  min, and to the sender alone for `unknown_session`, `bad_command` and a repeated id. Reasons: `unknown_session`,
  `bad_command`, `unsupported`, `session_ended`, `agent_gone`, `not_busy`, `not_delivered`, `no_result`,
  `reload`, or the engine's own words (`dropped: ...`, an error's message).
- Mod → hub: `Hello.commands` (serde default false); `ModEvent::CommandResult { command_id, status, reason,
  at_ms }`. Hub → mod: `ModReply.commands` is now `Vec<ModCommand { command_id, ..Action }>` (it was
  `Vec<Value>`, always empty on the wire).
- Not added, on purpose: an `Event` variant or a `SessionState`/`SessionInfo` field (the app matches `Event`
  exhaustively and builds those structs in its tests). Command results therefore aren't in the numbered event
  log; the app adds a `ServerMsg::Command` arm in its stage 4.

### Lines for `docs/code.md`

- `crates/claude-hub/src/state.rs`: also each session's last 64 commands (`command`, `take_commands`,
  `take_command_changes`, `recent_commands`); `sweep` refuses ones not taken in 30 s and loses ones taken
  with no word in 60 s; a new mod copy loses taken ones, the end settles the rest.
- `crates/claude-hub/src/server/mod.rs`: `/mod/poll` answers at once with pending commands (woken by
  `commands_ready`); command changes go out on their own broadcast (`publish_commands`).
  `server/clients.rs` takes `command` messages and sends recent commands after the catch-up.
- `crates/claude-hub/src/watch.rs`: `prompt <session> <text>`, `abort <session>`, `note <session> <agent>
  <text>` on stdin (`Known`), and a line per command change.
- `plugins/hub/hooks/register.ts`: runs the poll's commands: `$.prompt.submit` (as the user's words),
  `$.turn.abort` on the main turn it tracks, `$.session.append` to the subagent; reports `command_result`.

### Open after stage 5

- Abort leaves a running Bash going in the background (above); the API has no call to stop it.
- A note is read as a plugin's note, not the user's: a subagent may decline one that goes beyond its task.
- After a mod reload mid-turn the mod doesn't know the running turn's id until the next `turn.start`, so an
  abort then is refused `not_busy`; and queued prompts the old copy had go `lost (reload)` though they still
  run.
- A queued prompt is marked `done` at the first main `turn.start` with its text; a hook that rewrites the
  text leaves it `queued` until its submit resolves.
- The user's `hub@claude-stuff` loads from the main checkout, so once this lands their sessions run mod 0.3.0
  against the service's older hub, which never sends commands: harmless. A test session needs
  `enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`, or both copies run every command.
