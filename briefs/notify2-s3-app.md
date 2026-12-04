# Brief: `notify2` stage 3: Android notifications in the app

Role: worker. Branch: `worktree-notify2-s3` from `main`. Files it may touch: `crates/claude-app/`
(`gen/android/` included: the Kotlin plugins, the manifest). The hub only if stage 2's protocol lacks
something this needs: message the lead first. Not `docs/code.md`, `STATUS.md`, `plans/` or other briefs: list
what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

What has to exist (`plans/notify2.md` stage 3, decisions 2–4):

- `POST_NOTIFICATIONS` asked for once (Android 13+), and a channel per kind: questions, turn ends, Claude's
  `notify`. The foreground service's own channel stays as stage 1 left it.
- The hub's notifications shown as Android notifications: new `Event::Notification`s, and a snapshot's
  standing ones not shown yet; shown ids kept across app restarts (stage 2's Findings explain why).
- Withdrawal: cancel on `NotificationWithdrawn`, on `SessionRemoved`, and for standing ones a snapshot no
  longer lists.
- A tap opens the session's transcript, or the question inside it (the existing deep link
  `claude-app://session/<id>?q=<question>`), and the app sends `Opened` when a session's screen opens.
- A question's notification has up to three answer buttons (its options) and a reply field for "Other",
  answering through the existing `ClientMsg::Answer`, working with the app in the background and the screen
  off (the stage 1 service holds the connection). A multi-select or a question with more than three options
  opens the app instead.
- A watch toggle on a session (the session screen's header; decision 2 in `plans/polish.md`: by look, no
  prose), its state from `ServerMsg::Watching`.

Exit: on the Note20, with the screen off, a question answered from its notification reaches the session.

## The evidence

`plans/notify2.md`, `briefs/done/notify2-s1-background.md` (the service, `KeepAlivePlugin.kt`, logcat tag
`claude-app`), `briefs/done/notify2-s2-hub.md` (the protocol as built, Findings "For stage 3"),
`docs/code.md` (app section), `briefs/done/app-s3-transcripts.md` (the deep link, answering).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- **The test phone** is the Note20 on USB, `ANDROID_SERIAL=R5CN807MWEY` on every adb command,
  `claude-app-install` included. Never the S24. Take `flock /tmp/note20.lock` per check and give it back
  between checks (a screen-off wait is a timer: release the lock during it). Pair it only with your temp
  hubs and unpair at the end. Screenshots in `/tmp/notify2-s3/`. Tapping a notification's button can be
  driven with `adb shell input` or `uiautomator`; say which in Findings.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).
- No phone notifications to the user: the S24 isn't involved and `claude-notify` isn't used.

## What a good answer looks like

On the Note20 against a temp hub: each kind shows on its channel; a question answered from its notification
button and from the reply field, with the screen off, reaches the session; answering in the terminal
withdraws the notification; a tap opens the right screen; a turn end shows only for a watched or
phone-prompted session and goes when the session is opened; nothing shows twice after an app restart. Tests
where the Rust side has them. Lint and all tests pass. Findings: screenshots, lines for `docs/code.md`, what
stage 4 needs, what is left open.

## Steps

Written 19:58 from the code at `c0cc720`. The design, where the brief is silent:

- **Rust decides, Kotlin draws.** A pure module (`notifications.rs`) turns the hub's messages into posts and
  cancels and keeps what it has shown; `hubs.rs` queues them; a small glue module hands them to a Kotlin
  plugin that builds the Android notifications. On the desktop the glue only logs them.
- **Tags.** An Android notification's tag is `<hub_id>/<notification_id>` (int id fixed), so nothing maps
  strings to ints and a cancel needs only the tag. Notifications posted by a previous process stay in the
  shade, and the shown store (`<data>/notifications.json`, beside `hubs/`) carries the ids over, so a
  snapshot after a restart posts nothing twice and cancels what went while the app was away.
- **Reconcile.** `Event::Notification`: post if not shown. `NotificationWithdrawn`: cancel if shown.
  `SessionRemoved`: cancel the session's. `Snapshot`: the standing set is the union of its sessions'
  `notifications`: post the unshown, cancel this hub's shown ones not listed. Unpairing a hub cancels its
  ones. The store keeps each shown notification whole (to repost it on a failed answer), capped at 200.
- **Looking at it already.** While the app is in the foreground with a conversation of session S open, a
  new notification for S isn't posted (marked shown); for turn and notify kinds the app sends `Opened`. The
  foreground state comes from the Kotlin plugin's `onResume`/`onPause`. Coming to the foreground with a
  transcript open sends `Opened` too, and so does opening a transcript (any conversation of the session).
- **Buttons.** Android shows three actions at most. A question notification with `question.options` of one
  or two labels and `multi_select` false gets a button per option plus a reply action ("Other"); with
  three, the three buttons and no reply; multi-select, four or more, or none (several questions): no
  actions, the tap opens the question. Answers go through `Hubs::answer` as `{<the open question's text>:
  <label or typed text>}`, the question looked up on the board (it must have exactly one question).
- **Answer round trip.** Kotlin's `AnswerReceiver` (a manifest broadcast receiver) updates the notification
  at once to a quiet "sending" state (no actions; Android requires an update after a reply) and passes the
  answer to Rust through the plugin's event channel. Rust answers; on an error it reposts the original with
  the error as its sub text. Success needs nothing more: the hub's `settled` withdrawal cancels it. With no
  Rust side in the process (killed, receiver started a bare process), the receiver reposts it with "open
  the app" and the tap opens the question.
- **Tap.** The content intent is the deep link (`claude-app://session/<id>`, plus `?q=<question_id>` for a
  question) as an `ACTION_VIEW` activity intent; auto-cancel on tap.
- **Channels.** `questions` (high importance), `turns` (default), `notify` (default; also kind `other`).
  Sub text: the hub's machine name. `POST_NOTIFICATIONS` in the manifest, asked for once in
  `MainActivity.onCreate` on Android 13+ (with the local network one on 37+, in one request).
- **Watch.** Each hub keeps the last `ServerMsg::Watching` list; `SessionView.watched`. The page toggles it
  with `watch` (only when the hub has the `notifications` feature). Watches are memory only on the hub, so
  on a `Welcome` with a new `run_id` the app sends `Watch` again for each session it had watched.

1. **The logic.** New `src/notifications.rs`, no Tauri: `Post {tag, hub_id, session_id, notification_id,
   kind ("question"|"turn"|"notify"), title, text, sub_text, at_ms, link, question_id: Option, buttons:
   Vec<String>, reply: bool, error: Option<String>}` (Serialize, the plugin's argument); `Change {Post(Post),
   Cancel {tag}}`; `Shown` (load from a path, missing file = empty, atomic save on change; holds the shown
   notifications by tag, capped at 200 oldest first); `Shown::apply(&mut self, hub_id, machine, msg:
   &ServerMsg, looking: Option<&str> /* the session in view */) -> Applied {changes, opened: Vec<String> /*
   sessions to send Opened for */}`; `Shown::forget_hub(hub_id) -> Vec<Change>`; `Shown::repost(tag,
   error) -> Option<Change>`; `fn post_of(hub_id, machine, &Notification) -> Post` with the button rules.
   Tests: new posts once (same id again: nothing); withdrawn cancels, unknown withdrawn nothing; session
   removed cancels only its; snapshot posts unshown and cancels missing for that hub only; reload from disk
   then the same snapshot posts nothing; `looking` suppresses and asks `opened` for turn/notify, not for a
   question; the button rules (1, 2, 3, 4 options, multi-select, none); the link with and without `q`; the
   cap; `forget_hub`; `repost`. Files: `crates/claude-app/src/notifications.rs`, `src/lib.rs` (the `mod`
   line only). Check: lint, all tests.
2. **The hubs.** `src/hubs.rs`: a `Shown` at `dir.with_file_name("notifications.json")`; in `on_update`'s
   `Message` arm, `apply` before the board (with `looking` = the open transcript's session when this hub's
   and the app is in the foreground), its changes queued (`take_notification_changes() -> Vec<Change>`,
   waking `changed`), its `opened` sent as `ClientMsg::Opened`; `set_foreground(bool)` (on: `Opened` for the
   open transcript's session); `open_transcript` sends `Opened` for the key's session; `remove` queues
   `forget_hub`; `answer_choice(hub_id, session_id, question_id, Choice::Label|Text)` building the answers
   from the open question; `repost(tag, error)`. Each hub's `watching: Vec<String>` from
   `ServerMsg::Watching`, `run_id` from `Welcome` (and resend `Watch` on a new run when the list was
   non-empty), `watch(hub_id, session_id, on)` (refused when offline or without the `notifications`
   feature), `SessionView.watched` (`src/board.rs`: through `HubKey` or a parameter of `views`). Tests in
   `tests/hubs.rs` against a real hub: `/mod/notify` for a live session yields a queued post with the
   right tag, `open_transcript` sends `Opened` and the withdrawal queues the cancel; `watch` makes the
   session's view `watched` and off again; a question opened yields a post with buttons, and
   `answer_choice` answers it (the hub's question closes, the cancel is queued). Files:
   `crates/claude-app/src/{hubs.rs,board.rs}`, `crates/claude-app/tests/hubs.rs`. Check: lint, all tests.
3. **Android.** Kotlin in `gen/android/app/src/main/java/local/claude/app/`: `NotifierPlugin.kt`
   (`@TauriPlugin`; commands `setEventHandler {handler: Channel}`, `post` (a `Post`), `cancel {tag}`;
   `onResume`/`onPause` send `{event: "foreground", on}`; creates the three channels; builds the
   notification: BigTextStyle, sub text, `setWhen(at_ms)`, content intent the link, actions as broadcast
   `PendingIntent`s to `AnswerReceiver` (immutable for buttons, mutable for the `RemoteInput` reply; request
   codes unique per tag and action), small icon as `HubService`'s); `AnswerReceiver.kt` (reads the extras
   and the `RemoteInput`, updates the notification to "sending", sends `{event: "answer", tag, hub_id,
   session_id, question_id, label | text}` through the plugin's static handler, or reposts with "open the
   app" when there is none); `MainActivity.kt` asks `POST_NOTIFICATIONS` once (prefs flag) on 33+, merged
   with the local-network request; manifest: the permission and the receiver (`exported=false`); strings
   for the channel names, "Other", "Sending…", "Open the app to answer". Rust: `src/notifier.rs` (as
   `keepalive.rs`: registers the plugin on Android, its event channel calling `Hubs::set_foreground` and
   `answer_choice`, reposting on an error; `show(changes)` posting and cancelling, on the desktop logging
   them with `keepalive::log`), `src/lib.rs` (the plugin, the loop draining `take_notification_changes`,
   the `watch` command). Files: those, `gen/android/app/src/main/AndroidManifest.xml`,
   `gen/android/app/src/main/res/values/strings.xml`. Check: lint, all tests, and the APK builds
   (`nix develop .#android -c claude-app-apk` from the coder's worktree).
4. **The watch toggle.** In the transcript header (`ui/index.html` `t-bar`, `ui/app.js`
   `renderTranscriptHead`, `ui/style.css`): a bell button before the state, outline when off, filled when
   on (inline SVG, no text; `aria-label` only), hidden unless the session is live and its hub has
   `notifications`; a click calls `watch` and the board's next `watched` redraws it; a failure toasts.
   Files: `crates/claude-app/ui/{index.html,app.js,style.css}`. Check: lint, all tests; the desktop build
   shows it against a temp hub (screenshot not needed; the phone run covers it).
5. **On the phone (me).** Temp hub `/tmp/notify2-s3`, Note20 paired, haiku sessions with the worktree's
   mod (user's mod off): each kind on its channel; a question answered by a button and by the reply field
   with the screen off; a terminal answer withdraws; a tap opens the right screen; a turn end only when
   watched or phone-prompted, gone when the session opens; `am force-stop` and relaunch: nothing twice.

Builders: steps 1 to 4 write code, so a `coder` builds them, resumed per step in one worktree; step 5 stays
with me (runs on the phone).

## Findings

### Step 1 (coder)

`a4c60c8`: `notifications.rs` as specified, 12 tests, 607 pass, lint clean (coder's run). Reviewed. Its
choices: the store is a JSON array of whole posts; a corrupt file loads empty; cap drops without
cancelling; `looking` applies to snapshot posts too; kind `other` posts as `notify`; ids in the link not
percent-encoded (uuids and `toolu_` ids need none). A save error goes to `eprintln!`, which goes nowhere
on Android: step 2 routes it to `keepalive::log`.

### Step 2 (coder)

`529a4dc`: `Hubs::{set_foreground, take_notification_changes, repost, answer_choice, watch}`, `Choice`,
`HubKey.watching`, `SessionView.watched`, the store's errors to logcat; 3 wire tests in `tests/hubs.rs`
(notify then `Opened` cancels, foreground suppression; watch on and off; a question's post with buttons
answered by `answer_choice` and cancelled). 610 pass, lint clean (coder's run). Reviewed. Its choices:
`watched` changes only on the hub's `Watching` reply; `looking` read before the hubs lock (lock order with
`open_transcript`); a hub loaded from saved credentials gets its `run_id` at its first `Welcome`, without a
resend. Not tested: `repost`, the re-watch after a hub restart (checked live in step 5).

### Step 3 (coder), landed by 20:09

`7c4dc3f`: `Notices.kt` (channels, drawing, `restate` through `recoverBuilder` of the active
notification, so it works in a bare process), `NotifierPlugin.kt` (handler, `post`, `cancel`,
foreground on `onResume`/`onPause`), `AnswerReceiver.kt`, `MainActivity` asks `POST_NOTIFICATIONS` once
with the local-network one, manifest and strings; `src/notifier.rs` (plugin glue, answer to
`answer_choice`, `repost` on error; the desktop logs), `lib.rs` drains the changes each pass and has
`watch`. 611 pass, lint clean, APK built (coder's run). Reviewed. Its choices: an error replaces the sub
text; request codes `tag.hashCode()*4 + index` (broadcast and activity intents don't collide); small icon
`stat_notify_chat`; a foreground event before the handler is set is lost (Rust starts with foreground on).

### Step 4 (coder)

`6332360`: the bell in the transcript header (`#t-watch`, outline off, accent fill on, hidden unless a
live session's own conversation on a hub with `notifications`), logic in `transcript.js`'s
`renderSessionControls`; `notifier::show` logs each post and cancel on Android too. 611 pass, lint clean,
APK rebuilt (coder's run). Reviewed; `node --check` clean (mine).

### Phone run, from 20:10 (Note20, APK of `6332360`)

Temp hub `/tmp/notify2-s3` (debug build, `0.0.0.0:47971`, own socket, state dir, config; logs
`hub.log`, `logcat.log`), a haiku session in tmux (`/tmp/notify2-s3/tmux-me.sock`) in
`/tmp/notify2-s3/root/proj` with the worktree's mod, the user's mod off, a no-op `claude-notify` first on
PATH. Screenshots in `/tmp/notify2-s3/shots/`. Taps by `adb shell input` at coordinates read from
`uiautomator dump`.

- **Permission**: the install's first start asked "Allow Claude to send you notifications?" (`00-start`).
  Paired by typing the payload (Samsung's keyboard puts a space after `?`; removed with ctrl+home, 18
  right, forward-delete).
- **The phone had Do Not Disturb on** (`zen_mode` 1, "until I turn it off"): the first question was
  posted (`dumpsys notification`: channel `questions`, 3 actions) but SystemUI discarded it from the shade.
  DND turned off for the run (`cmd notification set_dnd off`); to restore at the end.
- **Question, terminal answer** (20:12): posted 20:12:03.9, shown with Apple, Pear, Other (`05`, `06`);
  answered in the terminal, cancelled 20:12:41.4 within a second of the answer.
- **Exit: button with the screen off** (20:13 to 20:14): screen off (`KEYCODE_SLEEP`, `Dozing`) at
  20:12:58; the question went out at 20:14:04 and was posted at 20:14:05.25 with the screen still off;
  woken, shade expanded, Red tapped at 20:14:35.02; the session got "Pick a colour → Red" and the
  notification was cancelled at 20:14:35.30 (`10`: gone 0.6 s after the tap). Screen off again.
- **Exit: reply field with the screen off** (20:15): posted 20:15:35.5 while dozing; woken, Other, typed
  "Hamster", Send (`11`, `12`); the session got "Pick an animal → Hamster", cancelled 20:15:54.2.
- The phone has no keyguard, so waking it shows the home screen; with a secure lock, Android may ask to
  unlock before a reply goes (not tested).
- **Turn ends** (20:16 to 20:20): unwatched, prompted in the terminal: nothing. The bell (`14`: outline;
  `15`: filled after a tap). Watched, with the session on screen: not posted, and the app's `Opened`
  withdrew it at once (logcat shows only the cancel of `n4`, for a notification that was never drawn).
  Watched, app at home: posted on channel `turns` ("damson plum is a fruit", `16`); the next turn
  replaced it (`n5` cancelled, `n7` posted in the same 4 ms). Unwatched but prompted from the app's
  composer, app sent home: posted (`n9`).
- **Notify** (20:17): `mcp__hub__notify` (manual mode asked permission once) posted on channel `notify`.
- **Restart, nothing twice** (20:17 to 20:18): `am stop-app` (the process ends, the notifications stay;
  `am crash` isn't allowed from the shell, `force-stop` would clear them); a `/mod/notify` by curl while
  stopped (`devices: 0`); relaunch: only that one (`n8`) was posted, the standing `n6` and `n7` were not
  posted again (`17`).
- **Tap** (20:18, 20:20): Android grouped the app's notifications once there were four ("Claude", with the
  service's); a tap on the collapsed group opens the app's home (Android's group summary, not ours), a tap
  on a child opens its session (`20`), and the session's `Opened` withdrew the turn and both notify ones
  (`n6`, `n7`, `n8` cancelled 1 s after the tap). A question's tap opened the transcript at the open
  question (`24`); `Opened` withdrew the standing turn (`n9`).
- **Button rules**: three options gave Small, Medium, Large and no Other (`23`); four options and a
  multi-select gave none (`25`; haiku asked them as two parallel calls, two notifications); both withdrawn
  on the terminal answers.
- **An answer while the hub is down** (20:22): hub stopped with a question standing, app at "retry";
  Maas tapped: the notification came back with "jupiter is offline; the answer can go once it is back" as
  its sub text and the buttons (`30`).
- **Hub restart** (20:22:59): the new run's snapshot had the mod's re-sent question (new id `n1`, posted)
  and none of the old run's: `n14`, `n15` cancelled. The answer in the terminal withdrew it, and the turn
  end that followed was posted (`n2`) with no prompt from the phone on the new run: the app had sent its
  watch again.
- A claim taken back: at 20:21 I "stopped the hub" with the PID file's number, which was a subshell's;
  the hub kept running, so that tap answered normally ("Oak"). Redone at 20:22 with the listener's PID.
- **Clean-up** (20:24): unpaired in the app (Remove; logcat `hubs []`, `service: stop`), DND set back
  to priority (`zen_mode` 1), logcat, the session's tmux server and the hub stopped by PID,
  `~/.claude/projects/-tmp-notify2-s3-root-proj` deleted. The APK of `6332360` stays installed on the
  Note20; the stay-awake setting was left on, as stage 1 left it.

### Summary

Exit met on the Note20: with the screen off when the question arrived, a question answered from its
notification's button (20:14) and from its reply field (20:15) reached the session within a second.
Every point of "what a good answer looks like" was seen: each kind on its channel, terminal answers
withdraw, a tap opens the session or the question, turn ends only when watched or phone-prompted and gone
when the session opens, nothing twice after a restart. Taps were driven with `adb shell input tap` at
coordinates read from `uiautomator dump`.

**For `docs/code.md`** (app section):
- `src/notifications.rs`: what the app shows as Android notifications: `Post` (tag `<hub>/<id>`, kind,
  link, `buttons` for one to three options of a single-select question, `reply` when under three),
  `Change`, `Shown` (the shown ones in `<data>/notifications.json`, 200 kept; `apply` per hub message:
  new, withdrawn, session removed, a snapshot's standing set; `looking`, the session on screen, isn't
  posted and its turn and notify ones get `Opened`), `forget_hub`, `repost` (with an error).
- `src/hubs.rs`: + the queued notification changes (`take_notification_changes`), `Opened` on
  `open_transcript` and on coming to the foreground with a transcript open (`set_foreground`),
  `answer_choice` (`Choice`: a label or typed text, for a one-question ask), `repost`, `watch` and each
  hub's `watching` (`SessionView.watched`), sent again after a hub restart (new `run_id`).
- `src/notifier.rs`: the `notifier` plugin (Android: `NotifierPlugin`): posts and cancels (logged as
  `notification post|cancel <tag>`), and its events: foreground, answers (an error reposts).
- `lib.rs`: + the `watch` command; the loop hands the changes to `notifier::show`.
- `ui/`: the bell in the transcript header (`#t-watch`, `transcript.js` `renderSessionControls`).
- `gen/android/`: `Notices.kt` (channels `questions`, `turns`, `notify`; drawing; `restate` of a shown
  one), `NotifierPlugin.kt`, `AnswerReceiver.kt` (a button or reply: "Sending…", then to Rust; with no
  Rust side in the process, "Open the app to answer"), `MainActivity` asks `POST_NOTIFICATIONS` once;
  the manifest's permission and receiver.

**For stage 4**: the app side needs nothing more for questions, turn ends and `notify`. The hub's
`notify` tool asks permission in manual mode (the user's sessions run in bypass mode). For the day of
decision 1, the S24 needs this APK (lead), `POST_NOTIFICATIONS` allowed at its first start, and Do Not
Disturb in mind: with DND on, Android drops these from the shade unless the app or its `questions`
channel is let through (the Note20 showed nothing until DND was off).

**Open**:
- Android groups the app's notifications (and the service's) once four stand; a tap on the collapsed
  group opens the app's home, not a session. An explicit group per kind, or the service's notification
  kept out of it, would be a small follow-up if the user minds.
- A secure lock screen wasn't tried (the Note20 has none); Android may ask to unlock before a reply or a
  button's broadcast is sent.
- The bare-process path ("Open the app to answer" when the receiver starts a process with no Rust side)
  wasn't reached: `am stop-app` takes the buttons' process away but a button press then needs the
  activity; not tried.
- An answer refused by the hub after sending (`AnswerResult` with an error) isn't reposted; the hub
  withdraws the question when it closes anyway.
- The turn text is the turn's last assistant text, so a turn ending in a tool call's "done" shows
  "done"; hub-side, unchanged.
- Watches live in the hub's memory and the app's (resent on a hub restart); an app restart and a hub
  restart together lose them.
