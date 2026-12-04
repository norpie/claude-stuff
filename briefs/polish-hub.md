# Brief: `polish` items 15–19: busy state, the `/` menu, thumbnails, abort, stopping a session

Role: worker. Branch: `worktree-polish-hub` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`, and in `crates/claude-app/` everything but `ui/transcript.js`, `ui/agents.js`, `ui/app.js` and
`ui/style.css` until the lead says `polish-app` has landed (another worker holds those; do your hub and mod
work first, then rebase onto `main` and do the app side). Not `gen/`, `docs/code.md`, `STATUS.md`, `plans/` or
other briefs: list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

From `plans/polish.md` items 15–19 and decision 3; decision 2 holds (no hint prose, states by look).

15. **Busy state after a reconnect.** When the app reconnects (the phone wakes, the hub restarts), a busy lead
    or agent shows idle or `running` until its next turn starts (open in `briefs/done/polish-agents2.md`). A
    client that connects should get each session's and agent's current state at once.
16. **The `/` menu.** It offers commands that only work in the terminal (open in
    `briefs/done/polish-sessions.md`), and `/clear` is missing. Offer what works when sent from the hub, and
    `/clear` if `$.command.run` or another route can do it; if it can't, say why in Findings.
17. **Thumbnails for sent images.** A prompt's images show as a chip with the file name, since the app can't
    fetch a file from the hub. Add a way to fetch a stored prompt image (only those the hub stored, by id or
    name, never an arbitrary path), and show the thumbnail in the sent prompt, tapping for the full image.
18. **Abort stops the running Bash.** Abort ends the turn, but a running Bash moves to the background, keeps
    going and its result starts a new turn (`plans/hub.md` Left open: the mod API had no call to stop a
    background task). Check what the mod API offers now (`$.` in the mod, Claude Code's version), then a
    tmux key to the session's pane where it has one. Abort should leave nothing running from that turn.
19. **Stop a session** (decision 3, the user, 12-04). From the session screen in the app, with a confirm step,
    the session ends as `/exit` would end it in the terminal; it leaves the board as ended. Sessions the user
    started by hand count too, not only the hub's own. Find the cleanest route (the mod, the hub's tmux pane,
    a signal to the claude process) and say in Findings which and why.

## The evidence

`docs/code.md` (hub, mod and app sections), `plans/hub.md` (decisions and Left open), `briefs/done/hub-s5-*`
(actions: prompt, abort, notes), `briefs/done/polish-sessions.md` (images, the `/` menu, resume),
`briefs/done/polish-agents2.md` (states, the reopen on a turn start), `plugins/hub/hooks/register.ts`.

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions. Stop
  only sessions you started.
- **The test phone** is the Note20 on USB, `ANDROID_SERIAL=R5CN807MWEY` on every adb command,
  `claude-app-install` included. Never the S24. Take `flock /tmp/note20.lock` for one check and give it back
  between checks. Pair it only with your temp hubs and unpair at the end. Screenshots with
  `adb exec-out screencap -p`, kept in `/tmp/polish-hub/`, not the repo.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

On the Note20 against a temp hub: a busy agent shows busy right after the app reconnects; the `/` menu holds
only commands that work, `/clear` included or explained; a sent image shows as a thumbnail and opens full; an
abort mid-`sleep 60` leaves no `sleep` running and no new turn; a session stopped from the app exits and
shows ended. Tests for the hub's parts. Lint and all tests pass; older hubs and apps still talk to each other.
Findings: what each route was and why, screenshot paths, lines for `docs/code.md`, what is left open.

## Steps

Every step: the hub crate's protocol is shared with the app, so a new field or variant also fixes the app's
struct literals and exhaustive matches (`crates/claude-app/src`, `tests/`). Each step ends with the
workspace lint and `nix develop -c cargo nextest run --workspace` passing, and one commit per step
(Conventional Commits, explicit paths). The mod (`plugins/hub/hooks/register.ts`) has no tests; its changes
are checked live by the worker in step 6. Mod version goes to `0.7.0` in step 1 and stays there.

1. **Busy state survives a reconnect (15).** `protocol::Agent` gains `busy: bool` (`#[serde(default)]`):
   the agent has a turn running. `state.rs` `turn()` keeps it for agents and makes an `Event::Turn` only when
   it changes (the resume reopening stays as it is); a final status, the agent's report and the session's
   `End` clear it. `HubInfo` gains `features: Vec<String>` (`#[serde(default)]`, skipped when empty), set by
   the server to `["busy", "image", "stop", "clear"]` (the later steps' features; harmless before they exist
   since nothing reads them yet). The mod keeps the set of agents with an open turn (`turn.start` /
   `turn.complete` with `agentId`), and after each hello (`sendHello`) queues a `turn_start` for the main
   loop when `S.mainTurn` is set and one per open agent turn, so a restarted hub learns what is busy. App:
   `board.rs` seeds `agent_busy` from the snapshot's agents with `busy` true, and from `AgentUpdated` only
   when `busy` is true (older hubs send false always). Files: `crates/claude-hub/src/{protocol,state}.rs`,
   `src/server/mod.rs` (features), `plugins/hub/hooks/register.ts`, `crates/claude-app/src/board.rs` and
   any literal the new fields break. Tests: state (agent busy kept, deduped, cleared by end/report; snapshot
   carries it), app board (a snapshot with a busy agent shows it busy).
2. **`/clear` and the `/` menu (16).** Mod: `PHONE_BUILTINS` gains `clear`; a `TERMINAL_ONLY` set (`diff`,
   which toggles a terminal panel) is left out of the list whatever its source. `/clear` changes the
   session id and today the mod sends the old session's `end` under the new id (seen live: the new session
   showed `ended (clear)`, the old one stayed connected). Fix: each queued event carries the session id it
   belongs to (`S.sid`, kept from the hello, `session.start` and `session.end`'s `e.sessionId`); `flush`
   sends runs of one session id at a time, an old id without a hello (dropped if the hub doesn't know it),
   context only for the current one. `session.end` resets `mainTurn`, `waiting`, `mainContext`,
   `contextOwed`, `agentsSent` and the open agent turns, and with reason `clear` remembers the old id as
   `S.clearedFrom`; hellos of the next id carry `cleared_from`. A command's `command_result` goes under
   the session id it was polled for. A `/clear` run from the hub reports `done` from the `session.end` hook,
   queued before the `end` (the run resolves after the end, and the hub settles open commands at `End` as
   refused). Hub: `Hello.cleared_from: Option<String>` and `SessionInfo.cleared_from` (both
   `#[serde(default)]`, skipped when none; kept across later hellos that lack it). App (Rust only):
   `SessionView` gains `cleared_to: Option<String>`, the session on the same hub whose `cleared_from` is this
   one. Files: `register.ts`, `protocol.rs`, `state.rs`, `crates/claude-app/src/board.rs`. Tests: state
   (cleared_from kept), board (`cleared_to`).
2b. **Agents stay with their session across `/clear`.** `$.agent.list()` still lists the old session's
   agents after a `/clear`, so the mod sent them under the new id. The mod keeps the ids listed at a
   `session.end` with reason `clear` and leaves them out of `agentSweep` and `backfill` from then on.
   Files: `register.ts`. Check: live `/clear` after an agent ran (worker).
3. **Fetching a stored prompt image (17).** `ClientMsg::Image { path }` answered by
   `ServerMsg::Image(ImageData { path, media_type: Option<String>, data: Option<String>, reason:
   Option<String> })`. `images.rs` gains `load(dir, path) -> Result<(media_type, bytes), &'static str>`:
   only a path whose parent is exactly the images dir and whose file name is one `store` makes
   (`[A-Za-z0-9_-]+-<n>.(png|jpg|webp|gif)`), a regular file (no symlink, `symlink_metadata`), at most
   `MAX_BYTES`; else `bad_path` or `not_found`. `clients.rs` answers on a blocking thread
   (`later.blocking`); an older hub ignores the message (`_ => None`). `watch`: `image-get <path> <out
   file>`. App: `Want::Image { path }` in `starts.rs`, `Hubs::prompt_image(hub_id, path) ->
   Result<String>` (a `data:` URL; a refusal is an error naming the reason) and the Tauri command
   `prompt_image`. Files: `protocol.rs`, `server/images.rs`, `server/clients.rs`, `watch.rs`,
   `crates/claude-app/src/{starts,hubs,lib}.rs`. Tests: `images.rs` (stored file loads; `..`, another
   folder, a symlink, a wrong name refused), `tests/serve.rs` (a prompt with an image, then fetching its
   path), app `tests/hubs.rs` (fetch through `Hubs`).
4. **Abort stops what the turn started (18).** Mod only. Seen live (2.1.332): `$.turn.abort` moves a
   running foreground Bash to the background (its result row, `Command running in background with ID:
   <id>`, arrives in `session.append` at the abort), and `$.tool.call({ tool: 'TaskStop', task_id })` from
   the mod stops it with no dialog in manual mode and no new turn after. The mod collects the task ids
   from the main conversation's `tool_result` rows (agentId undefined) during each main turn (reset at
   `turn.start`). `runAbort`: abort, wait for that turn's `turn.complete` (at most 3 s), then `TaskStop`
   each id collected for that turn, ignoring failures (a task already finished), then report `done`.
   Files: `register.ts`. Check: step 6.
5. **Stopping a session (19).** `Action::Stop` (ends the session as `/exit` does). Hub: valid with no
   fields; refused `session_ended` / `unsupported` as other commands; passed to the mod as `{type:
   "stop"}`. Mod `runStop`: if a main turn runs, abort it as in step 4 (background tasks stopped), then
   `$.command.run({ command: 'exit' })` (seen live: the session ends with reason `prompt_input_exit` and the
   process exits). `done` is reported from the `session.end` hook, queued before the `end`, as for
   `/clear`; a rejected run reports `refused` with its error. `watch`: `stop <session>`. App: whatever
   exhaustive match the variant breaks (`commands.rs` kind `stop`, `board.rs` check). Files: `protocol.rs`,
   `state.rs`, `register.ts`, `watch.rs`, `crates/claude-app/src/{commands,board}.rs`. Tests: state (stop
   accepted, refused on an ended session), serde round trip.
6. **Live checks (worker).** Temp hub `/tmp/polish-hub`, `watch`, a haiku session with the worktree's
   mod: hub restart mid-turn with a busy agent; `/clear` from `watch` (old session ended `clear`, new one
   connected with `cleared_from`, the command `done`); `image-get` of a sent image and of a path outside;
   abort mid `timeout 61 tail -f /dev/null` (no process left, no new turn); `stop` idle and mid-turn
   (session ended, process gone). No files.
7. **The app side (after `polish-app` lands; the lead says when).** `ui/transcript.js`: a prompt's
   `[Image: <path>]` lines show as thumbnails fetched with `prompt_image` (kept per path in memory; the
   chip stays when the fetch fails or the hub lacks `image`), a tap opens the full image over the screen,
   Back or a tap closes it; a Stop control in the session's header menu with a confirm step, shown when
   the hub has `stop` and the session is live; an ended-by-clear session shows a tag linking to
   `cleared_to`. `ui/style.css` for these. Files: `crates/claude-app/ui/transcript.js`, `ui/style.css`,
   `src/hubs.rs` (`BoardView` hub features, if the page needs them). Check: the Note20 (worker).
8. **Compaction reaches the hub (from `polish-app`'s open list).** Seen live 18:24: a `/compact` in the
   terminal gives `session.append` only the `/compact` row; the summary row and the boundary never pass
   through it, and the main context stays at the old figure (16.6k) until a later request. Mod: a
   `session.compact` hook for the main loop (`agentId` undefined, `trigger` not `precompute`) that, after
   `next(e)` resolves with `messages` (not `skip`), reads `$.session.messages({ last: 5 })` and queues as
   rows (`convertBackfill`) those whose text starts `This session is being continued`, so the uuid is the
   transcript's and a history page merges with it; and when `tokensAfter` is a number, sets the main
   context's `tokens` to it (window and compaction point as they were), `contextOwed`, and schedules a
   flush. Files: `register.ts`. Check: live `/compact` (worker): a `Compacted` row and the context down.

Builders: steps 1–5, 7 and 8 write code, so a `coder` builds them, resumed per step in one worktree; steps 6
and the phone checks stay with me, since they are runs and finding causes.

## Findings

### Probe, 18:09 to 18:13 (Claude Code 2.1.332)

Temp hub `/tmp/polish-hub` (debug build of `main` at 197df03, listen 47941, `watch` paired), a haiku
session in `/tmp/polish-hub/root/probe-a` on tmux socket `/tmp/polish-hub/tmux.sock`, loaded with the
worktree's hub mod and a probe mod (`/tmp/polish-hub/probemod`: `qq <cmd> <delay>` typed prompts are
dropped and run a mod call after the delay; every row, turn and session event logged to
`/tmp/polish-hub/probe.log`).

- **Abort and Bash.** A foreground `timeout 61 tail -f /dev/null` aborted by `$.turn.abort` after 20 s:
  the turn completed `aborted`, the tool result row at the abort read `Command running in background with
  ID: bx78f2obw`, and the `tail` kept running. `$.tool.call({ tool: 'TaskStop', task_id: 'bx78f2obw' })`
  answered `Successfully stopped task ... task_type local_bash`, the process was gone, no dialog in manual
  mode, and no turn started in the next 15 s. Route for 18: the mod, no tmux key needed.
- **`/clear` via `$.command.run({ command: 'clear' })` works**: `session.end` `{reason: 'clear',
  sessionId: <old>}` fires, then the run resolves `{text: ''}`, then the new id's rows. The hub showed the
  new session `ended (clear)` and left the old one connected: the mod's queued `end` went out under the new
  id (flush reads `$.session.id()` at send time). Fixed in step 2.
- **`/exit` via `$.command.run({ command: 'exit' })` ends the session**: `session.end` reason
  `prompt_input_exit`, the hub got the end, the claude process exited (the tmux window closed). Route for
  19: the mod, which every session with the hub mod has, started by hand or not.
- **The menu.** Non-built-in commands here: `stickers` (cc-plugin-promos, prints text: works) and `diff`
  (cc-plugin-diff, toggles a terminal panel: terminal-only). `CommandInfo` has no terminal-only flag
  (`CommandSpec.isTerminalOnly` exists only for registering), so the mod keeps a name list. `rename x`
  works (`Session renamed to: x`).

### Step 1 (coder), 18:30

`003c63c`: `Agent.busy` kept by the hub (deduped turn events; cleared by a report, a final status, the
session's end), `HubInfo.features`, the mod (0.7.0) re-sends open turns after each hello, the app seeds
`agent_busy` from snapshots and busy updates. 560 tests pass, lint clean (coder's run). Reviewed; live
check in step 6.

### From `polish-app`'s open list, probed 18:24 to 18:26

- **Compaction.** `/compact` typed in the terminal: the mod's `session.append` saw only the `/compact`
  row, no summary or boundary, and the hub's context stayed 16.6k. Step 8.
- **A queue an abort clears.** With the hub's abort (`$.turn.abort`) the queue is not cleared: a prompt
  typed in the terminal during a running Bash, then the abort, then the queued prompt ran as its own turn
  (`plumtest`, delivered row 10 s after the queue row). Only the terminal's Esc puts queued prompts back in
  the box, and the mod sees no event for that, so the app can't be told. Clearing the app's queue counts
  at an aborted turn's end would show a later delivered copy twice. Left open.

### Steps 2 to 4 (coder), and live checks 18:53 to 18:56

`7518828` (`/clear`, the menu, `cleared_from`), `f783834` (image fetch: `images::load`, `ClientMsg::Image`,
`watch image-get`, the app's `prompt_image`), `7f0014a` (abort stops the turn's background Bash). 563
tests, lint clean (coder's runs). Live, temp hub from 7518828, `watch`, a haiku session with mod 0.7.0:

- **Step 1.** A subagent running a 90 s `tail` with its turn open; the hub killed and restarted: the mod
  said hello again and a new client's snapshot had the agent `"busy":true` (`/tmp/polish-hub/snap.json`),
  and `features` `["busy","image","stop","clear"]`.
- **Step 2.** `prompt <s> /clear` from `watch`: the command went `delivered`, then `done`; the old
  session `ended (clear)`, the new one `connected` with `cleared_from` the old id; `slash` on the new one
  lists `/clear` and not `/diff`. But the old session's finished agent was sent under the new session
  (`$.agent.list()` still lists it after the clear). Step 2b.

### Steps 2b, 5 and 8 (coder), and live checks 18:56 to 19:02

`91f5367` (cleared agents stay behind), `032d1b3` (`Action::Stop`, `watch stop`, the mod's `runStop`),
`105fdc5` (compaction row and context). 564 tests, lint clean (coder's run). Live, temp hub from
032d1b3, sessions started by hand in tmux (not by the hub):

- **Abort (4).** `abort` mid `timeout 61 tail -f /dev/null` from `watch`: the turn ended `aborted`, the
  command `done`, no `tail` left, no turn in the next 20 s.
- **Compaction (8).** `/compact` typed in the terminal: the hub got the `This session is being
  continued...` row 7 s after `/compact` and the context went 17.6k → 3.2k, and stayed there.
- **`/clear` after an agent (2b).** The new session got no agent rows.
- **Image fetch (3).** `image <s> test.png` stored `w1796407073320-2-1.png` (0600, folder 0700) and
  Claude read it; `image-get` of it gave the same bytes (`cmp`); `/etc/passwd` and `images/../test.png`
  refused `bad_path`.
- **Stop (5).** Mid-turn (a running `tail`): `stop` → turn `aborted`, `ended (prompt_input_exit)`,
  command `done`, no `tail`, the claude process and its tmux window gone. Idle: the same, within a second.

### Step 7 (coder) and the phone, 19:03 to 19:14

`f431c7c` (app: thumbnails and the viewer, the stop control and its confirm, End and its confirm, the
`/` menu from the hub's list, the cleared tag). Two fixes of mine: `8ed3665` (the transcript head now
carries `cleared_to`, so the cleared tag shows; a test asserts it) and `1541978` (a sent stop shows as
"End requested … Ended" rather than an empty prompt bubble that said "Delivered"). 565 tests, lint
clean. On the Note20, paired with the temp hub only (screenshots in `/tmp/polish-hub/`):

- **Thumbnails (17).** A prompt with an image shows its thumbnail (p04); a tap opens it full screen (p05);
  Back closes it (p06).
- **The `/` menu (16).** Lists `/clear` (p07); `/clear` sent from the phone cleared the session, and the
  item reads "Cleared the conversation … Started" (p11).
- **Busy (15).** An agent "working" before and after the hub restarted and the app reconnected (p12, p13).
- **Abort (18).** Stop button, then "Stop turn" (p15) during `timeout 61 tail -f /dev/null`: "Stop
  requested from this phone · Stopped", the session idle, no `tail` left, no new turn (p17).
- **End (19).** End, then "End session" (p17) on a session started by hand in tmux: the session reads
  ended, the transcript ends "Ended the session · See ya!" (p18), the tmux server gone. (p18 shows the
  stop as an empty prompt bubble; fixed by `1541978`, APK built 19:12.)
- **Cleared tag (2).** The cleared session's head shows "cleared" beside "ended" (p20); a tap opens the
  new session, which starts with "Cleared the conversation" (p21).

The phone was unpaired at the end (p28); the temp hub, `watch` and the fifo writer were stopped by PID,
and `~/.claude/projects/-tmp-polish-hub-root-probe-a` deleted.

### Open

- **A queue the terminal's Esc clears** stays counted in the app: the mod gets no event for it (above).
- **Background agents of an aborted turn** keep running; the abort stops only its Bash tasks.
- **Terminal-only commands** are a name list in the mod (`TERMINAL_ONLY`, now `diff`); `CommandInfo`
  has no flag for it, so new terminal-only commands need adding by hand.
- **A mod reload mid-turn** still leaves `mainTurn` unknown (open before this brief).

### For `docs/code.md` (the lead adds these)

- `crates/claude-hub/src/server/images.rs`: `load` reads a stored prompt image for `ClientMsg::Image`, refusing
  any path outside the session's image folder (`bad_path`).
- `crates/claude-hub/src/protocol.rs`: `Agent.busy`, `HubInfo.features`, `Hello`/`SessionInfo`
  `cleared_from`, `ClientMsg::Image` → `ServerMsg::Image(ImageData)`, `Action::Stop`.
- `plugins/hub/hooks/register.ts` (mod 0.7.0): re-sends open turns after a hello; `/clear` reports done at
  `session.end`; `abortTurn` stops the turn's background Bash with `TaskStop`; `runStop` runs `/exit`; the
  `session.compact` hook sends the summary row and new context; `TERMINAL_ONLY` hides terminal commands.
- `crates/claude-hub` `watch`: `image-get <session> <path>` and `stop <session>`.
- `crates/claude-app/src/board.rs`: `SessionView.cleared_to` (via `view_of`), `HubView.features`;
  `src/commands.rs`: `prompt_image` (a data URL) and `Action::Stop`; `ui/transcript.js`: thumbnails, the
  viewer, the stop and End confirms, the cleared tag.
