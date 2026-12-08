# Brief: a non-blocking `ask` in the hub's mod, and the notification gaps left from notify2 and queue

Role: worker. Branch: `worktree-notify2-s4-ask` from `main`. Files it may touch: `plugins/hub/`,
`crates/claude-hub/src/protocol.rs`, `crates/claude-hub/src/watch.rs`, `crates/claude-hub/src/state.rs`,
`crates/claude-hub/src/server/` except `spend.rs` and `clients.rs`, the tests under
`crates/claude-hub/tests/`, `crates/claude-app/`,
`.claude-plugin/marketplace.json`, `docs/code.md`, this brief. Uses the Note20 through `flock /tmp/note20.lock`.

## The symptom

claude-notify was switched off on 12-08 (`644837e`, `plans/notify2.md` stage 4). Its `ask` MCP tool let Claude
put a question with up to three answer buttons on the phone without blocking its turn; the answer came back
later (a Stop hook rewoke the session). The hub's mod has only `notify` and `review`, so that is gone. The user
chose (12-08) to add `ask` to the mod.

What has to exist:

1. **`ask` in the mod** (`mcp__hub__ask`): a question, up to three options, returns at once with an id. The
   phone shows it as a notification with answer buttons and a reply field, as `AskUserQuestion` questions
   already are (notify2 stage 3). The answer reaches the asking session as a prompt (the route the queue's
   decision answers already take, `plans/queue.md` decisions 13 and 14), and is withdrawn everywhere once
   answered. A way for Claude to read the answer if it is still in the turn is welcome, not required.
2. The gaps the notify2 and queue stages left (`plans/notify2.md` Left open, `plans/queue.md` log 12-05):
   - an answer the hub refuses after the app sent it isn't reposted;
   - watches are lost when the app and the hub restart together (the hub keeps them in memory; persist them
     in its state dir, or have the app keep and re-send them);
   - Android groups the notifications once four stand and a tap on the group opens the home, not a session
     (`briefs/done/notify2-s3-app.md` lines 229 and 286): set an explicit group per kind with a summary that opens
     something useful, or keep the service's notification out of the group;
   - a notification held in quiet hours is only ever posted inside the end-of-hours count, never alone;
   - Android's back from a queue item opened by a notification leaves the app instead of going home;
   - a force-stopped app or a cleared shade doesn't get its standing notifications reposted.

## The evidence

- claude-notify's `ask` and rewake: `crates/claude-notify/src/` (`briefs/done/m3-s3-ask-answer.md`,
  `briefs/done/m3-s5-rewake.md`).
- The mod's `notify` and `review` tools: `plugins/hub/hooks/register.ts`; the hub side in
  `crates/claude-hub/src/server/` (`/mod/notify`, `/mod/review`) and `queue.rs` (answers routed to a session).
- The app's notifications: `crates/claude-app/src/notifications.rs`, `notifier.rs`, the Kotlin in `gen/android`.
- `docs/code.md` maps the rest.

## What was ruled out, and how

Nothing tried yet.

## What a good answer looks like

On the Note20 against a temp hub with a live haiku session: Claude calls `ask`, the question shows with its
buttons with the screen off, a button answer and a typed answer each reach the session as a prompt, and the
notification is withdrawn. Each gap above either fixed and shown on the phone, or written up here with why it
can't be. An older app and the previous mod still work against the new hub. Lint and tests pass. The mod's
version bumped and `docs/code.md` updated.

## Steps

Written 12-08 before any code. 12-08: `briefs/hub-flaky-tests.md` was dropped (9f1cd52), so
`crates/claude-hub/src/server/clients.rs`, `src/client.rs` and `tests/serve.rs` are free to this brief too.

The design: an `ask` is a real open question in the hub's state (one `Question`, its options), marked
detached: no mod holds it, so it isn't abandoned for want of an ask (10 s idle) nor by a new copy of the mod,
only by the session's end. It goes out as `QuestionOpened` and a `Question` notification, so the app (and an
older app, and the TUI) shows it and answers it with `ClientMsg::Answer` as it does `AskUserQuestion`. The
hub's `State::answer` on a detached question queues a prompt command `answer-<question id>` to the session
("The user answered your question "<q>": <answer>") and closes the question, which withdraws the
notification. The mod keeps its unanswered asks and posts them again after a hello (a hub restart loses
them), dropping one when its `answer-` command arrives or the hub says it is settled.

1. **Hub: detached questions** (`crates/claude-hub/src/state.rs`, `protocol.rs`, `server/mod.rs`,
   `server/clients.rs`, `tests/serve.rs` or a new `tests/ask.rs`). `protocol.rs`: `QuestionRequest`
   (`session_id`, `question_id`, `question`, `options: Vec<String>`) and `QuestionReply` (`known`, `status`:
   the existing `AskStatus` as `open|answered|closed`, `error: Option<String>`). `state.rs`: `Asked.detached`;
   `State::question(req, now)`: refuses (`bad_question`) an id not `ask-` followed by `[A-Za-z0-9-]`, 64 chars
   at most, an empty question or one over 2000 chars, more than 3 options, an empty option or one over 100
   chars; an open one with the same id answers `open` with no change; a settled one answers its outcome; else
   opens it (`QuestionOpened`, the question notification); an ended session answers `closed`. The sweep's
   idle close and `abandon_questions` on a new mod skip detached ones. `answer` on a detached question:
   refuses `no_session` (a new `AnswerError::NoSession`) when the session has ended or doesn't run commands;
   else `command(session, "answer-<id>", Prompt{text}, by, now)`, then closes it `Answered`. `server/mod.rs`:
   `POST /mod/question` (unknown session: `known: false`). `clients.rs` `answer`: `publish_commands` after an
   accepted answer. Tests: state unit tests (open, idempotent re-post, idle sweep and new mod keep it, answer
   makes the command and withdraws the notification, a label and a typed text both accepted, ended
   session refuses, the session's end closes it) and one through the server (`/mod/question`, a client
   answers, `/mod/poll` returns the `answer-` prompt). Check: lint and `cargo nextest run -p claude-hub`.
2. **Mod: the `ask` tool** (`plugins/hub/hooks/register.ts`). `mcp__hub__ask` (`question`, `options` up to
   3), registered beside `notify`; its id `ask-<Date.now()>-<6 random hex>`; posts `/mod/question`; the
   result says the id and that the answer arrives later as a prompt, not to wait; 404 answers "This hub has no
   ask". `S.asks` (id to body, at most 20, dropped after 24 h) re-posted after each hello in `sendHello`;
   dropped when the poll brings a command `answer-<id>`, or a re-post answers `answered`/`closed`.
   `MOD_VERSION` 0.12.0. Check: I run it live (temp hub, `watch` client, haiku session): an ask shows on the
   watch client, an answer from it reaches the session as a prompt, a hub restart re-raises an unanswered one.
3. **Hub: watches kept** (`state.rs`, `server/mod.rs`, `server/clients.rs`). `watches.json` in the state dir
   (atomic write as `config.rs` does): saved on a change (the `Watch` handler, and the sweep for drops).
   Loaded at start into `State` as pending (device to sessions); `watching(device)` lists pending ones too;
   a session's hello moves its pending watches to the real ones; `watch(.., false)` removes from both;
   pending ones not confirmed `REMOVE_AFTER_MS` after the hub started are dropped. Tests: unit (restore,
   promote at hello, off, expiry) and a server test (watch, stop the hub, start one on the same state dir,
   `Watching` lists it and a turn end notifies). Check: lint, hub tests.
4. **App, Rust side** (`crates/claude-app/src/hubs.rs`, `board.rs`, `notifications.rs`, `notifier.rs`,
   `settings.rs`, `tests/hubs.rs`). (a) A refused answer from a notification is reposted: `answer_choice`
   remembers question id to tag; an `AnswerResult` with `accepted: false` for it reposts the tag with the
   reason (`Shown::repost` does nothing for a withdrawn one). (b) Quiet hours: `Held` keeps the held tags
   (serde default; `count` kept for old files); at the window's end, when exactly one held tag still stands
   in `Shown`, that post itself is posted instead of the count; two or more, the count as now; none, nothing.
   (c) After a force-stop: at process start, before the first hub message is applied, the Kotlin side's
   active tags (`NotifierPlugin.active`, step 5) are asked for and `Shown` drops posts not among them, so the
   next snapshot posts them again. Not on Android (desktop): nothing dropped. Tests for (a) and (b) in
   `tests/hubs.rs` or the modules; (c) a unit test of `Shown::keep_only`. Check: lint, `-p claude-app` tests.
5. **App, Android and page** (`gen/android/.../Notices.kt`, `NotifierPlugin.kt`, `HubService.kt`,
   `ui/app.js`, `ui/queue.js`). `NotifierPlugin.active` returns the tags of the app's active notifications
   with id `Notices.ID`. A group per kind (`setGroup("questions"|"turns"|"notify"|"review")`) and a summary per
   group (posted when two or more of its children stand, cancelled below that), tapping to home, or to
   `claude-app://queue` for `review`; the service's notification in a group of its own. A link taken from a
   notification (session or queue) leaves home under it in the history, so back goes home. Check: the APK
   builds (`cargo tauri android build` as earlier stages did); the phone checks are mine.
6. **Phone and live checks** (me; Note20 under `flock /tmp/note20.lock`). The good answer's run, each gap,
   an older app (the APK from `main`) and mod 0.11.0 against the new hub. Findings below.
7. **Notes** (me): `docs/code.md`, this brief's findings.

Step 1 done 12-08 (`1c8c123`): 319 hub tests pass; `State::answer` took a `now`. Step 2 done (`ec2edeb`), checked live (Findings). Step 3 done (`2531bb0`): 322 hub tests pass. Step 4 done (`501476a`). Step 5 done (`19a114c`): 72 app tests pass, the APK builds (16:56; a first build failed when nix's `min-free` GC emptied the android store paths with the disk at 97%). Full workspace run at `501476a`: 1106 pass; `an_unreachable_hub_is_marked_and_its_sessions_go_stale` failed once under that disk pressure and passed alone and in the rerun. Step 6 done 17:24 on the Note20 (Findings), with three fixes to step 5 (`743a7de`, `23db1c4`, `0d112c8`); full workspace run at `0d112c8`: 1106 pass, lint clean. Step 7 done (`be47c7f`).

Who builds: steps 1 to 5 write code across the hub, the mod and the app, so they go to a `coder`, one step at
a time; steps 6 and 7 are runs and notes and stay with me.

## Findings

### Live run of steps 1 and 2, 16:19 to 16:22 (Claude Code 2.1.332 in tmux, haiku, bypass mode)

Temp hub `/tmp/ask-s4` (debug build at `ec2edeb`, 127.0.0.1:47981, own socket, state dir, empty config,
tmux server `-L asks4`), `watch` paired as `w1` and fed by a fifo, a session in `/tmp/ask-s4/root/proj` with
this worktree's mod (0.12.0), the user's mod off in `--settings`. Logs `/tmp/ask-s4/{hub,hub2,watch}.log`.

- **Ask.** `mcp__hub__ask` with Red, Green, Blue: `Asked (ask-1796743226023-33bfd0)`, no permission prompt,
  the turn ended at once. The hub opened the question and raised its notification (`[Red | Green | Blue]`);
  it was still open after the 10 s idle close that `AskUserQuestion` questions get.
- **Hub restart.** Hub killed and started on the same state dir: the mod's hello re-posted the ask, the
  question opened again (same id) and `watch` had it in the snapshot.
- **Button answer.** `answer <id> 2` from `watch`: accepted, the notification withdrawn `settled`, the
  command `answer-<id>` pending, delivered and done within a second; the session got "The user answered your
  question "Which colour should the shed be painted?": Green" as a prompt and answered it.
- **Typed answer.** A second ask (Tom, Felix), answered "Whiskers, obviously": the same route, the prompt
  carried the typed text.

### Phone run (step 6), from 16:57 (Note20 over adb Wi-Fi, `ANDROID_SERIAL=192.168.1.19:5555`)

Temp hub `/tmp/ask-s6` (debug build at `19a114c`, `0.0.0.0:47991`, address `192.168.1.94:47991`, own socket,
state dir, empty config; PID in `hub.pid`, the listener's own, not the shell's; log `hub.log`), a haiku session in
tmux `-L asks6` in `/tmp/ask-s6/root/proj` with this worktree's mod (0.12.0), the user's mod off in
`--settings`. Screenshots in `/tmp/ask-s6/shots/`. Taps by `adb shell input` at coordinates from
`uiautomator dump`.

- **Phone settings before the run** (16:57): `zen_mode` 1 (DND, priority), `screen_off_timeout` 600000,
  `stay_on_while_plugged_in` 7. DND turned off for the run (`cmd notification set_dnd off`), to set back.
- **Older app**: the APK installed on the Note20 since 12-06 19:51 (notify2 stage 3's `6332360`, older than
  `main`). The client protocol is unchanged on this branch (the new types are mod-side; a refused answer's
  reason is a string), so it stands for any app before this branch. Paired by typing the payload (Samsung's
  keyboard again put a space after `?`; removed with ctrl+home, 18 right, forward-delete) at 16:58.
- **The app's notifications were off** (16:59): the first ask was posted by the app (`n1`) and suppressed by
  Android ("Suppressing notification from package local.claude.app by user request"):
  `POST_NOTIFICATIONS` `granted=false`, app-op `POST_NOTIFICATION: ignore`, `userSet=false`, though stage 3
  granted it on 12-06. Granted for the run (`pm grant`), to revoke at the end.
- **Older app, ask with the screen off** (17:00 to 17:01): screen off (`Dozing`); `mcp__hub__ask` "Which
  cream with it?" (Whipped, Clotted, None) returned at once with its id; the old app posted it at 17:00:39.7
  while dozing (channel `questions`, 3 actions; `03`, `04`). Woken, Clotted tapped: the hub closed it
  "Answered by phone", the command `answer-<id>` went Pending, Delivered, Done, the session got "The user
  answered your question "Which cream with it?": Clotted", and the app cancelled the notification (`n2`).
- **New app over it, a cleared shade reposted** (17:01:55): `adb install -r` of `19a114c`'s APK kept the
  pairing and the permission and cleared the app's notifications, as a force-stop does, with the first ask
  (`n1`) still open. At start: "1 notifications are gone from Android", then `n1` posted again (17:02:05).
- **New app, typed answer with the screen off** (17:02 to 17:03): screen off; "What should the cat be
  called?" (Tom, Felix) posted at 17:02:29.4 while dozing (`n3`). With `n1` it made two standing questions:
  the app posted the summary (id 3, tag `group/questions`, group `claude.questions`), and Samsung showed the
  two as one "Code Remote" group with a count of 2, the service's notification apart (`06`, `07`). Woken,
  the cat question expanded, Other, "Whiskers" typed, Send (`08` to `10`): the session got "The user
  answered your question "What should the cat be called?": Whiskers", `n3` cancelled at 17:03:31.7.
- **Bug found, fixed (17:04)**: `n1`, still open, left the shade with `n3`. `dumpsys notification`'s archive
  (newest first: `n1`, `group/questions`, `n3`; `/tmp/ask-s6/dumpsys-2.txt`) shows the cause: with one child
  left, `refreshSummary` cancelled the summary, and Android cancels a group's children with its summary. The
  same held for a tap on the summary, which was auto-cancel. Fix in `Notices.kt`: the summary is posted at
  two children and kept (its count updated) until none stand; no auto-cancel.
- **The fix on the phone** (17:05 to 17:06, APK of `743a7de`): the install cleared the shade again; at start
  "2 notifications are gone from Android" and both (`n1`, the old mod's notify `n4`) posted again. A second
  question ("Tea or coffee?", `n5`) brought the summary; Tea tapped: the session got the answer, `n5`
  cancelled, and `n1` stayed, with the summary over it (`11`).
- **Previous mod (0.11.0, `main`'s `plugins/hub`) against the new hub** (17:04 to 17:05): a second session
  in `/tmp/ask-s6/root/old`; hello accepted, `notify` ("Sent; 1 device(s) connected", posted on the phone
  as `n4`), `review` ("Posted q1 (new)"); it lists only those two tools, no `ask`.
- **A refused answer reposted** (17:07): a hello with `commands: false` and a `/mod/question` sent by curl to
  the mod socket (session `fake-nocmd-1`); Yes tapped on the phone; the hub logged "refused: no_session"
  and the app posted the notification again with its buttons and `no_session` as its sub text (`13`). The
  sub text is the bare code, not a sentence. The hub opens a detached question for a session that runs
  no commands, where any answer will be refused; only a mod that has `ask` (0.12.0, which runs commands)
  sends one, so this is reachable only by hand.
- Samsung's shade showed the two standing questions apart once, right after the repost, and as one group
  ("Code Remote", 2) when opened again (`14`): a stale view.
- **Bug found, fixed (17:10): a tap on the group didn't open home.** With the app left on the `old`
  session, a tap on the "Code Remote" group brought the app back on that session (`16-17.png`). The
  summary's intent was MainActivity with no data, and links reach the page only as deep-link URLs
  (`lib.rs` `listen_for_links`), so whatever Samsung fires, the page has nothing to act on. Fix: the summary
  opens `claude-app://home` (a new deep-link host in `tauri.conf.json`), and `takeLink` in `ui/app.js`
  replaces the current history entry with home and routes.
- **The home link on the phone** (17:11, APK of `23db1c4`): the app left on the `old` session, the two
  questions grouped (`18-19.png`), a tap on the group: `START ... dat=claude-app://home/...` and the page
  on home (`20`); both questions and the summary still stood after the tap.
- **Back from a queue item goes home** (17:12): app left on the `old` session; the old mod posted a problem
  ("Back test", `review-q2-0`); its notification tapped opened the review item (`21`); Back gave home
  (`22`), not the session below it and not out of the app.
- **Watches kept when the app and the hub restart together** (17:12 to 17:13): the bell on the `old`
  session; `watches.json` in the state dir held `{"af7371b2...":["a5a368a9-..."]}`. Hub stopped by its PID
  and `am force-stop local.claude.app` at 17:13:01; a new hub on the same state dir (log `hub2.log`), the
  app started: "3 notifications are gone from Android", the mods' hellos re-raised the `proj` ask and the
  app posted it and the review item again (the hand-made `fake` question, with no mod behind it, didn't
  come back). A prompt typed into `old` in the terminal: its turn end was posted (`n2`, 17:13:28). The app
  held no watch to re-send: its list starts empty at process start (`hubs.rs` 1376) and is only re-sent
  from memory after a hub restart (1513), so the watch came from the hub's file.
- **Quiet hours, one held** (17:14 to 17:20): the app's quiet hours were on, 23:00 to 08:00 (to set back);
  set to 17:00 to 17:20 through the time pickers (`25`). The old mod posted a problem ("Held in quiet
  hours", `q3`) at 17:15: no notification for it.
- **Quiet hours, the end** (17:20:10): `review-q3-0` itself was posted ("Problem: Held in quiet hours"),
  not a count. With `review-q2-0` it made two review notifications, so the `group/review` summary went up.
  The quiet hours were set back to On, 23:00 to 08:00 (17:21, `26-crop.png`).
- **Bug found, fixed (17:22): a summary left over after unpairing.** Remove (tap, then "Remove?" within a
  few seconds) at 17:21:55: `hubs []`, `service: stop`, every child cancelled, but `group/review` stood
  alone. Unpairing cancels the tags one after another, and Android applies a cancel later than
  `cancel()` returns, so the second `refreshSummary` still counted the first child. Fix in `Notices.kt`:
  the tags posted or cancelled in the last 5 s (with their group) are laid over `activeNotifications`
  when counting, in place of the single `adding`/`removing` tag.
- **The fix on the phone** (17:23, APK of `0d112c8`): paired again; the two review items posted 15 ms apart
  brought their summary; Remove at 17:23:49: the three children cancelled, `hubs []`, and nothing of the
  app's left in `dumpsys notification` (the service's own notification included).
- **Clean-up** (17:24): the APK of `0d112c8` stays installed on the Note20, unpaired. Set back as recorded:
  `POST_NOTIFICATIONS` revoked (`granted=false`, app-op `ignore`), DND to priority (`zen_mode` 1); the
  screen timeout (600000) and stay-awake (7) were never changed and read the same. The tmux server and the
  hub stopped by PID; `~/.claude/projects/-tmp-ask-s4-root-proj`, `-tmp-ask-s6-root-old` and
  `-tmp-ask-s6-root-proj` deleted. The old run's `/tmp/ask-s4` hub, `watch` and tmux, left running
  from the live run of steps 1 and 2, were found and stopped at 16:57.

### Phone run, what it showed

Every point of the good answer held on the Note20: an ask shown with its buttons with the screen off, a button
answer and a typed one each reaching the session as a prompt, the notification withdrawn; the older app and
the previous mod against the new hub; each gap shown fixed (a refused answer reposted, watches kept across a
restart of both, notifications grouped per kind with a summary that opens home, one held notification posted
alone, back from a queue item going home, a cleared shade reposted). The run found three faults in step 5's
group summary, each fixed and checked on the phone: cancelling the summary over the last child took the child
with it (`743a7de`), the summary's tap had no link the page could follow (`23db1c4`), and quick cancels left
an empty summary (`0d112c8`).

Still open, small: a refused answer's sub text is the bare code (`no_session`); the hub opens a detached
question for a session that runs no commands (reachable only by hand); a summary can stand over a lone child
until the next post or cancel when the user swipes children away (no code of ours runs then).
