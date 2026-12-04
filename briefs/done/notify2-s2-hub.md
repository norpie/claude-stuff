# Brief: `notify2` stage 2: notifications in the hub

Role: worker. Branch: `worktree-notify2-s2` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`, and in `crates/claude-app/` only what the protocol change forces to compile (exhaustive
matches, test literals); the app's notifications are stage 3. Not `docs/code.md`, `STATUS.md`, `plans/` or
other briefs: list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

What has to exist (`plans/notify2.md` stage 2, decisions 3 and 4):

- A notification event in the protocol: id, session, kind, title, text, and for a question its options.
- Sent to clients by decision 3: an opened question, always; a turn ending, only in a session the user
  prompted from a client or marked to watch; anything Claude sends with the mod's `notify` tool.
- Withdrawn by decision 4: a question's once it is answered anywhere (terminal or any client); a turn's when
  its session is opened in a client (the client says so).
- A watch flag a client sets on a session, kept by the hub per device.
- The mod registers a `notify` tool (title, text) that reaches the hub as a notification; its description
  says it goes to the user's paired phone through the hub.
- A client that reconnects gets the notifications still standing (not withdrawn), so a phone that was away
  doesn't miss them; and none it has already seen twice as new.

Exit: a test client (`claude-hub watch`) receives and sees withdrawn each kind, against a live session on a
temp hub. Older apps and mods still talk to the new hub.

## The evidence

`plans/notify2.md` (decisions, stages, log), `briefs/done/notify2-s1-background.md` (the app's service),
`docs/code.md` (hub, mod, app), `plans/hub.md` (questions: stage 3; actions), `briefs/done/polish-hub.md`
(the latest mod and protocol changes, `HubInfo.features`), `crates/claude-notify/` (what its MCP tools do
today: `notify`, `ask`, `answer`, `reachable`; stage 4 replaces them, so keep the shapes close).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- No phone needed for this stage. If you use the Note20, take `flock /tmp/note20.lock` per check and set
  `ANDROID_SERIAL=R5CN807MWEY`; never the S24.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

Tests in `state.rs` style for each rule (question opened and answered in the terminal, a turn end in a
watched and an unwatched session, a `notify` call, a reconnect with standing ones), and one live run through
`watch` showing each kind arrive and go. Lint and all tests pass. Findings: the protocol as built, the
choices made where the decisions are silent, lines for `docs/code.md`, what stage 3 needs to know.

## Steps

Written 19:30 from the code at `a6ab52c`. The design, where the decisions are silent:

- **Numbered events.** A notification and its withdrawal are `Event`s in the numbered buffer, so a client
  that resumes gets exactly the ones it missed (nothing twice), and a client that gets a snapshot finds the
  standing ones in `SessionState.notifications` (state, not news: it tells shown from new by id). Older apps
  skip an `Event` or `ServerMsg` they can't parse and ignore unknown fields, so they keep working.
- **Ids** `<run_id>-n<counter>`: unique across hub restarts (a restart loses the standing ones anyway).
- **Targets.** A notification has `devices`: empty for every device, else the device ids it is for. Only
  the turn kind is targeted (the devices that prompted the turn or watch the session). The hub filters per
  connection (live, replay, snapshot); withdrawals go to everyone.
- **Turn rule.** A main-conversation turn end (`busy` to false, `agent_id` none), reason not `aborted`, in a
  session some device prompted since the last main turn end or watches. A prompt command accepted from a
  device marks it "prompted" for that session until the next main turn end. A new turn notification in a
  session replaces the standing one (withdrawn `replaced`). Title: the session's name, else the cwd's last
  part; text: the last main-conversation assistant text, cut to 300 chars, else `Turn ended (<reason>)`.
- **Question rule.** Each `QuestionOpened` makes one (all devices), title the session's title, text the first
  question's text (with ` (+N more)` for several); `question: {question_id, options (labels), multi_select}`,
  options only when there is exactly one question. Every `QuestionClosed` (any outcome) withdraws it
  (`settled`); a reopened question gets a new id.
- **Notify rule.** `POST /mod/notify {session_id, title, text}` makes one (all devices); title cut to 200
  chars, text to 4000. Reply `{known, notification_id, devices}`, `devices` the paired devices connected now.
- **Opened.** `ClientMsg::Opened {session_id}` withdraws the session's turn and notify ones (`opened`), not
  questions. Standing per session capped at 32 (oldest withdrawn `dropped`). A removed session's
  notifications go with its `SessionRemoved` (no withdrawals sent); its watches and prompts are dropped.
- **Watch.** `ClientMsg::Watch {session_id, watch}`; the hub keeps a set of session ids per device id, in
  memory only, and answers `ServerMsg::Watching {session_ids}` to the sender after each change and after the
  login's catch-up. An unknown session is ignored (the list sent back as it is).
- `HubInfo.features` gains `notifications`. Mod version 0.8.0.

1. **Protocol.** In `protocol.rs`: `Notification {id, session_id, kind, title, text, at_ms, question:
   Option<NotificationQuestion>, devices: Vec<String>}` (`question` and `devices` skipped when empty),
   `Notification::is_for(&self, device_id) -> bool`, `NotificationKind {Question, Turn, Notify, #[serde(other)]
   Other}` (snake_case), `NotificationQuestion {question_id, options: Vec<String>, multi_select}`,
   `Event::Notification(Notification)`, `Event::NotificationWithdrawn {session_id, notification_id, reason:
   String}`, `SessionState.notifications` (`serde(default)`, skipped when empty), `ClientMsg::Watch
   {session_id, watch: bool}`, `ClientMsg::Opened {session_id}`, `ServerMsg::Watching {session_ids}`,
   `NotifyRequest {session_id, title, text}`, `NotifyReply {known, notification_id: Option<String>, devices:
   usize}`. Only what compiling forces elsewhere: exhaustive matches in `server/clients.rs`, `watch.rs`
   (print nothing new yet), `crates/claude-app/src/board.rs` (the new events ignored; the app's
   notifications are stage 3), empty `notifications` in test literals. Tests in `protocol.rs`: round trips of
   each new type; a `SessionState` without `notifications` parses; an unknown kind reads as `Other`.
   Files: `crates/claude-hub/src/protocol.rs`, and only as forced `crates/claude-hub/src/{state.rs,watch.rs,
   server/clients.rs}`, `crates/claude-app/src/*.rs`. Check: lint, all tests.
2. **State rules.** In `state.rs`, the rules above: notifications per session, `prompted` per session,
   watches per device and the id counter in `State`; a question opened (`ask`) and closed (`close_question`
   and the abandon paths), the main turn end in `turn` (it needs the watchers and must clear `prompted`), and
   `pub fn prompted(&mut self, session_id, device_id)`, `pub fn notify(&mut self, session_id, title, text,
   now) -> Result<(String, Vec<Numbered>), Unknown>`, `pub fn opened(&mut self, session_id, now) ->
   Result<Vec<Numbered>, Unknown>`, `pub fn watch(&mut self, device_id, session_id, on) -> Vec<String>`,
   `pub fn watching(&self, device_id) -> Vec<String>`, `pub fn snapshot_for(&self, device_id) -> ServerMsg`
   (`snapshot` stays, unfiltered), the removal in `sweep`. Tests in `state.rs`'s style, one per rule: a
   question opened then answered in the terminal (notification, then withdrawn `settled`), answered by a
   client, abandoned; a turn end in an unwatched session (none), a watched one (targeted to the watcher), a
   prompted one (targeted to the prompter, once: the next turn end makes none), an `aborted` one (none), a
   second turn end replacing the first; `notify` (all devices, cut lengths, unknown session); `opened`
   withdrawing turn and notify but not a question; `snapshot_for` listing standing ones for that device only;
   a removed session dropping its watches; the cap. Files: `crates/claude-hub/src/state.rs` (and
   `protocol.rs` if a helper belongs there). Check: lint, all tests.
3. **Server.** `server/clients.rs`: pass the device id to `handle`; `Watch` (answers `Watching`) and
   `Opened` (publishes its events); `state.prompted` when a prompt command is accepted, on both command paths
   (with and without images); `Watching` after the catch-up; `snapshot_for(device_id)` for the catch-up and
   after a lag; `Event::Notification` not `is_for` this device skipped live and in a replay (the `last` seq
   still advances). `server/mod.rs`: `/mod/notify` (unknown session: `known: false`), `devices` from the
   connected map, features + `notifications`. `tests/serve.rs`: one or two tests over the wire: a device that
   watches a session gets the turn notification after a `turn_start`/`turn_end` batch and a second device
   doesn't; `/mod/notify` reaches both; `Opened` withdraws; a reconnect with resume gets no notification
   again, one with no resume gets the standing ones in its snapshot. Files: `crates/claude-hub/src/server/
   {clients.rs,mod.rs}`, `crates/claude-hub/tests/serve.rs`. Check: lint, all tests.
4. **`watch` client.** Stdin `watch <session> [off]` and `opened <session>`; `lines()` prints
   `notification <id> <kind> <session> "<title>": <text>` (with ` [a | b | c]` for options and ` for <n>
   devices` when targeted), `withdrawn <id> <reason>`, `watching <ids>`, and a snapshot's standing ones as
   `standing <id> <kind> <session> "<title>"`. Tests in `watch.rs`'s style for the lines and the parsing.
   Files: `crates/claude-hub/src/watch.rs`. Check: lint, all tests.
5. **Mod `notify` tool.** `register.ts`: on `session.start`, `$.tool.register({name: 'notify', ...,
   isDeferred: false})` with `title` and `text` (both required strings); description: sends a notification
   to the user's paired phone through the claude-hub on this machine, for something the user should know
   while away (a result, a blocker), and says whether a phone is connected now. `tool.run` for
   `mcp__hub__notify` posts `/mod/notify` with the current session id; result `Sent; <n> device(s)
   connected.` or `Sent; no device is connected now, it will see it when it connects.`; an error result when
   there is no hub socket or the hub answers 404 (an older hub) or `known: false`. `MOD_VERSION` 0.8.0.
   Files: `plugins/hub/hooks/register.ts`. Check: `tsc`-free; a live run (step 6).
6. **Live (me).** Temp hub `/tmp/notify2-s2` (own socket, port, state dir), `watch` paired, a haiku session
   with the worktree's mod (user's mod off): a question opened and answered in the terminal, and one answered
   from `watch`; a turn end unwatched (nothing), watched and prompted from `watch` (arrives, then `opened`
   withdraws it); a `notify` tool call (arrives, `opened` withdraws); `watch` killed and restarted (snapshot
   lists the standing ones), SIGUSR1 reconnect (resume: nothing twice). Older peers: `main`'s `watch` binary
   and a session with `main`'s mod (0.7.0) against the new hub.

Builders: steps 1 to 5 write code, so a `coder` builds them, resumed per step in one worktree; step 6 stays
with me (runs).

## Findings

### Step 1 (coder), 19:26

`2d0bef5`: the types as specified, five protocol tests; forced edits in `clients.rs`, `watch.rs`,
`state.rs`, `client.rs` (`note()`'s exhaustive `ServerMsg` match) and the app's `board.rs` (new events
ignored). 570 tests, lint clean (coder's run). Reviewed.

### Step 2 (coder), 19:29

`e38c09f`: the rules in `state.rs`, 14 new tests, 584 pass, lint clean (coder's run). Reviewed. Its
choices: `turn()` returns whether it made an event, so a repeated `busy=false` makes no second
notification; subagent turn ends never notify; the turn text is the last non-meta main assistant row's
text blocks joined; the title falls back to the session id; question withdrawals come from
`close_question`, so every close path is covered; an aborted turn leaves an older turn notification
standing. To check live: whether the turn's last assistant row reaches the hub before its `turn_end`.

### Step 3 (coder), 19:32

`827ec3a`: `Watch`, `Opened`, `prompted` on an accepted prompt (both paths; a kept-but-refused one marks
it too, harmless), `Watching` sent after the recent commands of the catch-up (before the first `Usage`),
per-device snapshot and filtering, `/mod/notify` (`devices` counts distinct connected devices),
`notifications` feature. Two new wire tests; 586 pass, lint clean (coder's run). Reviewed. Note for stage
3: a client that reads the login's messages in a fixed order meets `Watching` between the catch-up and
`Usage` (`serve.rs`'s `next_msg` now skips it); the app parses by type, and old apps skip it.

### Steps 4 and 5 (coder), 19:33

`7c0b82f` (`watch`: `watch <s> [off]`, `opened <s>`, the notification, withdrawn, watching and standing
lines; 3 tests) and `65cc71b` (the mod's `notify` tool, 0.8.0; errors as `{deny}`). I moved the notify
constants off the built-ins' comment and made the tool name `$.session.id()` rather than `S.sid` (stale
after a `/clear`): `18b4c3f`. Final: lint clean, 589 tests pass (my run, 19:40).

### Live run, 19:35 to 19:40 (Claude Code in tmux, haiku, manual mode)

Temp hub `/tmp/notify2-s2` (debug build of `18b4c3f`, 127.0.0.1:47961, own socket and state dir), `watch`
paired as `w1`, a session in `root/proj` with the worktree's mod (0.8.0), user's mod off. Logs:
`/tmp/notify2-s2/{hub,watch,watch2,watch-old}.log`.

- **Turn.** Unwatched, prompted in the terminal: nothing. `watch` on, terminal prompt: `n1 turn "Apple":
  banana for 1 devices` (the turn's text arrived before its `turn_end`). Watch off, prompt from `watch`:
  `n1` withdrawn `replaced`, `n2 ... cherry`. Next terminal prompt (neither): nothing. `opened`: `n2`
  withdrawn `opened`.
- **Notify.** Asked Claude to call it: manual mode asked permission once (bypass mode won't), result
  `Sent; 1 device(s) connected.`, `n3 notify "Build done": All 589 tests pass.`
- **Question.** `n4 question "Apple": Pick a fruit [Apple | Pear | Plum]`, answered in the terminal: `n4`
  withdrawn `settled` in the same second. `n5 ... [Red | Blue]` answered from `watch`: withdrawn `settled`.
- **Reconnect.** SIGUSR1: `resumed from 73 to 73 (0 events)`, nothing again. `watch` killed, `/mod/notify`
  by curl with no client (`devices: 0`), `watch` restarted: snapshot with `standing n3` and `standing n6`.
- **Older peers.** `main`'s `watch` (a6ab52c) paired as a second device: board and events as before, the
  notification events skipped silently, later rows and turns shown. `/mod/notify` then answered `devices:
  2`. A second session with `main`'s mod (0.7.0): question `n8` arrived and was withdrawn on the answer from
  `watch`; a prompt from `watch` gave turn `n9`. So the hub-side kinds need no mod change; only `notify` does.

Everything started was stopped by PID (hub, both watches, fifo writer, tmux server on its own socket);
the two `~/.claude/projects/-tmp-notify2-s2-*` folders deleted.

## Findings

**The protocol as built** (`protocol.rs`): `Notification {id, session_id, kind (question|turn|notify,
unknown → other), title, text, at_ms, question?: {question_id, options (labels, one-question asks only),
multi_select}, devices (empty = all)}`; `Event::Notification`, `Event::NotificationWithdrawn {session_id,
notification_id, reason: settled|replaced|opened|dropped}`; `SessionState.notifications` (standing, for
that device); `ClientMsg::Watch {session_id, watch}`, `ClientMsg::Opened {session_id}`;
`ServerMsg::Watching {session_ids}` (after each `Watch`, and after the login's catch-up, before `Usage`);
`POST /mod/notify {session_id, title, text}` → `{known, notification_id, devices}`; feature
`notifications`. Ids `<run_id>-n<k>`.

**Choices where the decisions are silent**: numbered events, so resume gives exactly what was missed and a
snapshot gives the standing set; turn notifications targeted at the devices that prompted since the last
main turn end or watch the session, filtered per connection by the hub; no turn notification for
`aborted` or for subagent turns; one standing turn notification per session (the next replaces it);
`opened` withdraws turn and notify ones, not questions; 32 standing per session; watches in memory only
(lost on a hub restart; the app can resend from what it shows); a removed session takes its notifications
(with `SessionRemoved`), watches and prompts. Answering a question from a device does not count as
prompting: the turn that goes on after it notifies only a watcher. Worth a look by the lead/user.

**For `docs/code.md`**:
- `protocol.rs`: + `Notification`, `NotificationKind`, `NotificationQuestion`, `Event::Notification`/
  `NotificationWithdrawn`, `SessionState.notifications`, `ClientMsg::Watch`/`Opened`,
  `ServerMsg::Watching`, `NotifyRequest`/`NotifyReply`.
- `state.rs`: + each session's standing notifications (`notify`, `opened`, raised on a question opened and
  on a main turn end for devices that `prompted` or `watch`; withdrawn on a question's close, `opened`, a
  replacing turn, the cap of 32), `watch`/`watching` per device, `snapshot_for(device)`.
- `server/mod.rs`: + `/mod/notify`. `server/clients.rs`: + `Watch`, `Opened`, prompts mark the device,
  notifications filtered per device, `Watching` after the catch-up.
- `watch.rs`: + `watch <session> [off]`, `opened <session>`, notification/withdrawn/standing lines.
- Mod (`plugins/hub`, 0.8.0): the `notify` tool (`mcp__hub__notify`).

**For stage 3**: show `Event::Notification`s that are new; treat a snapshot's `notifications` as the
standing set (show those not yet shown, keyed by id, and cancel shown ones no longer listed); cancel on
`NotificationWithdrawn` and on `SessionRemoved`; send `Opened` when a session's screen opens and `Watch`
from a toggle (state from `Watching`); answer a question through the existing `ClientMsg::Answer` with
`question.question_id`. The app should persist shown ids across restarts, since a snapshot cannot tell
it which it has shown.

**Open**: watches aren't persisted; `notify` needs a permission in manual mode (the mod could allow it in
`tool.check`); polish-images also edits `protocol.rs`, `clients.rs`, `mod.rs`, `watch.rs` and bumps
`MOD_VERSION` — whichever lands second rebases and takes the next free version (lead's note, 19:3x).
