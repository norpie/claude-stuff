# Brief: `queue` stage 2: the review queue in the app

Role: worker. Branch: the worktree's own, from `main`. Files it may touch: `crates/claude-app/` (Rust, `ui/`,
`gen/android/`), and in `crates/claude-hub/` only the answer prompt's title quoting (below). Not
`docs/code.md`, `STATUS.md`, `plans/` or other briefs: list what `docs/code.md` should gain in Findings and the
lead adds it.

## The symptom

What has to exist (`plans/queue.md` stage 2; decisions 2–7, 10, 11, 17):

- **One section on the home screen**: the open questions first and attention grabbing, as now; the review
  queue after them as a gentle nudge (a count and the items, not alarming). Merged across every paired hub by
  `project.id`, sorted by `order_ms`, each item with its project name and kind.
- **Going through it like mail**: a swipe one way marks an item seen, the other sends it to the back
  (`QueueMark` `seen`/`back`). Opening the queue sends `QueueOpened`. An updated item shows its new lines
  (`new_lines`) marked.
- **An Open list** for actions swiped seen and not yet done, with a way to mark one done.
- **History**: cleared items (the hub keeps them 48 h), reachable from the section.
- **Answering a decision**: its options as buttons and a text field, the default shown. Only while a session
  of its project is live on the item's hub (the hub routes the answer there; `QueueProject::of` on the board's
  sessions tells); otherwise greyed out with its project and a link to start a session there (the existing
  start screens; `project.path` is the folder on the posting machine). Show `QueueResult` refusals.
- **Notifications**: `NotificationKind::Review` on a channel of its own (today it is shown as `notify`), opening
  the item. **Quiet hours** (decision 17) in an app setting, 23:00–08:00 by default: review notifications that
  arrive then aren't posted; when they end, one notification with the count of items still unseen, if any.
  Questions are not held.
- **Hub fix**: the answer prompt quotes the title with Rust's `{:?}`, so quotes or non-ASCII show as escapes
  (`crates/claude-hub/src/server/clients.rs` or wherever `queue-<item>` prompts are built); quote it plainly.

Exit: checked on the Note20 against a temp hub with a live test session posting items: the section, both
swipes, the Open list, history, an answer that reaches the session, a greyed decision with its start link
after the session ends, a review notification, and quiet hours (set to a window around now) holding one back
and posting the count at their end. Screenshots of each in the brief's folder of findings.

## The evidence

`plans/queue.md`, `briefs/done/queue-s1-hub.md` (the hub side: design, wire types, "What stage 2 needs to
know", the `watch` commands for driving a temp hub), `docs/code.md` (the app), `briefs/done/notify2-s3-app.md`
(how the app's notifications, channels and buttons were built and checked).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- **The Note20** only (`ANDROID_SERIAL=R5CN807MWEY`), each check under `flock /tmp/note20.lock`, given back
  between runs. Never the S24. The app's data on the Note20 may be reset for the test; pair it with the temp
  hub.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

The exit above, with unit tests for the merge across hubs, the Open list and history rules, the "can answer"
check, and quiet hours (holding and the count at their end, with the clock passed in). Lint and tests pass.

## Steps

Written 02:30 from the code at `6ca8689`. Branch: `worktree-agent-a269967d8fafaa6cb` (the harness's name for
this worktree). The design, where the brief and decisions are silent:

- **Rust keeps the queue, the page draws it.** A pure module (`src/queue.rs`) holds each hub's items from
  `ServerMsg::Queue`/`QueueChanged`, this app's marks and answers in flight and the hub's `QueueResult`s, and
  builds one merged `QueueView` that goes to the page as `BoardView.queue` (so it rides the `board` event).
- **Merge.** Items are keyed by `(hub_id, id)`. One list across hubs: the same `project.id` from two hubs is
  one project, shown under one name (the name on its item with the newest `updated_ms`). Three lists:
  - **unseen**: `seen_ms` and `cleared_ms` both unset, by `order_ms` then hub then id, oldest first;
  - **open**: actions with `seen_ms` set and `cleared_ms` unset, by `seen_ms`, oldest first;
  - **history**: `cleared_ms` set and within 48 h of now (the hub drops them after; the app filters too), the
    newest cleared first.
- **In flight.** A mark this app sent and the hub hasn't answered applies at once in the view (seen: out of
  unseen, an action into open; back: `order_ms` = the time sent; done: into history), and is dropped on its
  `QueueResult` or when the hub's connection drops. A refusal is kept on the item (`refused: <reason>`) until
  the next change to it; an answer is `pending: answer` until its result, then accepted (the hub's change
  shows the answer) or refused with the reason.
- **Can answer** (decision 4): a decision on hub H is answerable when H is connected and H's board has a
  session with `QueueProject::of(info).id == item.project.id`, not ended and connected
  (`HubBoard::live_projects() -> BTreeSet<String>`). The app can't see the hub's `runs_commands`; a session
  whose mod can't take prompts is refused by the hub and shows as a refusal. Otherwise `can_answer` is false
  and the page greys the form and offers the start link.
- **Start link**: the item's hub (the posting machine) and `project.path`. The page asks `start_options` for
  the hub's roots, takes the longest root that is `project.path` or a prefix of it at a `/`, and pushes the
  existing project screen `#new/<hub>/p/<root index>/<rest>` (Continue, past sessions). No root fits: a line
  saying the folder isn't under the hub's roots, with the path.
- **Opened.** `ClientMsg::QueueOpened` to every connected hub with feature `queue` when the page shows the
  queue: the home screen or `#queue`/`#item` comes into view (a route change to it, or the page becoming
  visible on it), at most once a minute (Rust throttles, so it is testable). It also cancels the quiet-hours
  count notification if one stands.
- **Notifications.** `NotificationKind::Review` posts as kind `review` on a new channel `review` ("Review
  queue", default importance), link `claude-app://queue/<hub_id>/<item_id>` (from `Notification.item_id`;
  `claude-app://queue` when absent), opening the item. The deep link host `queue` is added beside `session`.
- **Quiet hours** (decision 17): settings in `<data>/settings.json` (`{quiet: {on, start, end}}`, times as
  `HH:MM`, default on, 23:00 to 08:00; a window may wrap midnight; start == end means never). A review
  notification that arrives inside the window is marked shown but not posted (as `looking` does), and
  counted as held. A clock check once a minute (and on each pass of the loop) sees the window end: if any
  were held and the merged queue has unseen items then, one notification (tag `queue/quiet`, kind `review`,
  title `<n> item(s) to review`, link `claude-app://queue`), and the held count is reset. Held state is memory
  only (a process restart in the night loses the count; noted). Questions, turns and notify are never held.
  The count is every unseen item at the end, not only the held ones, so the morning's one notification says
  how much is waiting; nothing is posted if nothing was held. The local time comes from
  `jiff::Zoned::now()`; on Android, if the system zone reads as UTC, from `getprop persist.sys.timezone`
  (checked on the phone: a logcat line at setup with the zone).
- **Hub fix.** The answer prompt reads `The user answered your review item <key> ("<title>"): <text>`, the
  title as is.

1. **Queue logic.** New `crates/claude-app/src/queue.rs` (no Tauri): `HubQueue` (`apply(&ServerMsg) -> bool`
   for `Queue`, `QueueChanged`, `QueueResult`; `sending_mark(item_id, QueueMark, now)`,
   `sending_answer(item_id, text)`, `connection_lost()`); `ItemView` (the `QueueItem` flattened, plus
   `hub_id`, `machine` (the hub's), `project_name` (merged), `can_answer`, `pending: Option<"seen"|"back"|
   "done"|"answer">`, `refused: Option<String>`); `QueueView {unseen, open, history: Vec<ItemView>,
   last_opened_ms: Option<u64>}` (the newest `last_opened_ms` across hubs); `pub fn view(hubs:
   &[QueueSource], now_ms) -> QueueView` where `QueueSource {hub_id, machine, connected, live_projects:
   &BTreeSet<String>, queue: &HubQueue}`. `HubBoard::live_projects()` in `board.rs`. `lib.rs`: the `mod`
   line. The hub fix in `crates/claude-hub/src/server/clients.rs` (and a test's expected text if one checks
   it). Tests: a snapshot then a change (update, removal, `last_opened_ms`); two hubs merged and sorted by
   `order_ms` across them, one name per project id; the three lists' rules (unseen; an action seen into open;
   done into history; a non-action seen into history; history past 48 h left out; history newest first);
   in-flight marks applied, dropped on the result or on `connection_lost`, a refusal kept until the next
   change; an answer sending, accepted, refused; `can_answer` true with a live session of the project, false
   when it ended, is disconnected, is another project's, or the hub is down. Files:
   `crates/claude-app/src/{queue.rs,board.rs,lib.rs}`, `crates/claude-hub/src/server/clients.rs`,
   `crates/claude-hub/tests/serve.rs` (only if it checks the prompt text). Check: lint, all tests.
2. **Quiet hours and the review kind.** New `crates/claude-app/src/settings.rs`: `Settings {quiet: Quiet}`,
   `Quiet {on, start, end}` (serde; `HH:MM` strings checked: a setter refuses a bad time), `load(path)`
   (missing or unreadable: the defaults), `save` (atomic, as `Shown`); `Quiet::contains(minute_of_day) ->
   bool` (wrapping windows; start == end or off: never). `Held` (in `settings.rs`): `hold(quiet, minute) ->
   bool` counts one when inside; `tick(quiet, minute, unseen: usize) -> Option<Post>` returns the count post
   the first tick outside after one inside, if something was held and `unseen > 0`, and resets (the clock is
   passed in). `notifications.rs`: `post_of` gives kind `review` for `Review` with the queue link;
   `Shown::apply` takes a `hold: &mut dyn FnMut(&Notification) -> bool` so a held one is marked shown
   without a post (a question, turn or notify is never asked); `count_post(n) -> Post` (tag `queue/quiet`).
   Tests: windows (inside, outside, wrapping, edges: start inside, end outside, start == end, off); bad
   times refused; a missing file gives the defaults, save then load; a review notification held (no post,
   shown, so the snapshot after posts nothing), not held posted, a question never asked; the tick posting
   the count once at the end with held > 0 and unseen > 0, nothing with unseen 0 or nothing held, nothing on
   a later tick; the review link with and without `item_id`. Files:
   `crates/claude-app/src/{settings.rs,notifications.rs,hubs.rs (the new apply argument only),lib.rs (the mod
   line)}`. Check: lint, all tests.
3. **Hubs and commands.** `hubs.rs`: a `HubQueue` per `Hub`, applied in `on_update`'s `Message` arm before
   `waiting`/board (a queue message or `QueueResult` changes the board view); `connection_lost` on
   disconnect and refusal; `BoardView.queue: QueueView`; `queue_mark(hub_id, item_id, mark)`,
   `queue_answer(hub_id, item_id, text)` (offline, unknown item, no `queue` feature: errors; trimmed text 1
   to 4000 chars), `queue_opened(now_ms)` (once a minute at most; cancels `queue/quiet`);
   `settings()`/`set_settings(Settings)` (saved at `dir.with_file_name("settings.json")`); the quiet hold
   wired into `apply` with the local minute; `quiet_tick(minute)` queuing the count post. `lib.rs`: commands
   `queue_mark`, `queue_answer`, `queue_opened`, `settings`, `set_settings`; the loop also wakes once a minute
   (an interval in a `select!` with `changed`) and calls `quiet_tick` with the local minute
   (`local_minute()` as designed, the zone logged at setup); the deep link host `queue` in `tauri.conf.json`.
   `tests/hubs.rs`, against a real hub: a decision posted by `/mod/review` for a live session shows in
   `view().queue.unseen` with `can_answer`; `queue_mark seen` moves it out; an action seen shows in `open`
   and `done` moves it to history; `queue_answer` reaches the session's `/mod/poll` as a prompt; after the
   session ends `can_answer` is false and an answer is refused `no_session` (shown as `refused`);
   `queue_opened` sets `last_opened_ms`; the review notification is queued as a post with the queue link,
   and with quiet hours around now it isn't, and `quiet_tick` at the end queues the count post. Files:
   `crates/claude-app/src/{hubs.rs,lib.rs}`, `crates/claude-app/tauri.conf.json`,
   `crates/claude-app/tests/hubs.rs`. Check: lint, all tests.
4. **Android.** `Notices.kt`: channel `review` (strings `review_channel`, `review_channel_about`), kind
   `review` on it, category status, default priority; `AndroidManifest.xml`: `<data android:host="queue" />`
   beside `session`. Files: `crates/claude-app/gen/android/app/src/main/java/local/claude/app/Notices.kt`,
   `crates/claude-app/gen/android/app/src/main/AndroidManifest.xml`,
   `crates/claude-app/gen/android/app/src/main/res/values/strings.xml`. Check: lint, all tests, the APK
   builds (`nix develop .#android -c claude-app-apk` from the coder's worktree).
5. **The page.** `ui/queue.js` (new, a `Queue` module like `Usage`), `ui/index.html`, `ui/app.js`,
   `ui/style.css`:
   - **Home section**: the inbox card's questions stay first and as loud as now; below them in the same card,
     under a quiet subhead, the review queue: "To review" and the unseen count in the muted style, the first
     five unseen items (kind tag, project, title, first line, age), "All <n> ›" to `#queue`, and "Open (<n>)"
     and "History" to `#queue/open` and `#queue/history` when non-empty. The card's attention style (`.has`)
     stays for questions only. No items and no questions: "No open questions." as now.
   - **Swipes** on an unseen item's row (home and `#queue`): pointer events, the row follows the finger; past
     35 % of its width, right marks it seen (a tick behind), left sends it to the back (an arrow behind);
     short of that it springs back. A tap (no move) opens `#item/<hub>/<id>`. Vertical scrolling still works
     (`touch-action: pan-y`).
   - **`#queue[/open|/history]`**: tabs Queue / Open / History; Queue the unseen list with swipes; Open the
     open actions, each with a Done button; History the cleared items with when and how (seen, done by whom,
     answered "<text>"), muted.
   - **`#item/<hub>/<id>`**: kind, project and machine, title, every line (the `new_lines` marked "new"),
     links (URLs open, paths shown as text), age and update count; buttons Seen and Back (unseen), Done (an
     open action); a decision: its options as buttons, a text field, the default shown ("Default: …"), Send;
     the answer if any; greyed with "No session of <project> on <machine>" and "Start a session there ›" (the
     start link as designed) when `can_answer` is false; `pending` as "sending…"; `refused` as a line with
     the reason in words (`no_session`, `not_decision`, `bad_answer`, `unknown_item`, `unsupported`, else
     the code).
   - **Opened**: `queue_opened` on routing to home, `#queue` or `#item`, and on `visibilitychange` to
     visible there.
   - **Settings**: a "Quiet hours" card under Machines: on/off and two `<input type="time">`, saved on change
     through `set_settings`, with the note "Review notifications wait until the end; then one says how many
     are waiting."
   - **Links**: `takeLink` takes `claude-app://queue[/<hub>/<item>]` to `#queue` or `#item/...`.
   Files: those. Check: lint, all tests, `node --check` on the scripts, the APK builds.
6. **On the phone (me).** Temp hub `/tmp/queue-s2`, the Note20 paired (app data reset), a haiku session with
   the worktree's mod (0.10.0, user's mod off) in a `/tmp` git repo with a remote, posting items through
   `review`: the section, both swipes, the Open list and Done, history, an answer reaching the session, a
   greyed decision with its start link after the session ends, a review notification opening its item, quiet
   hours set around now holding one back and posting the count at their end. Screenshots in
   `/tmp/queue-s2/shots/`, the ones that show each point copied to `briefs/done/queue-s2-app/`.

7. **Links leave the app** (added 02:52 from the phone run: an `https` link with `target=_blank` loaded the
   page inside the app's WebView, replacing the app until Back reloaded it). `NotifierPlugin.kt`: a command
   `open {url}` that starts an `ACTION_VIEW` activity for the URL (`FLAG_ACTIVITY_NEW_TASK`), refusing
   anything but `http`/`https`; `src/notifier.rs`: `open_url(app, url)` running it on Android, logging on the
   desktop; `src/lib.rs`: a command `open_url` (only `http://`/`https://`, else an error); `ui/queue.js`:
   `linkNode` draws a URL as a button calling `open_url` (a failure toasts), no `href`. Files: those four.
   Check: lint, all tests, `node --check`, the APK builds (with my `b304e76` in it).

Builders: steps 1 to 5 and 7 write code, so a `coder` builds them, resumed per step in one worktree; step 6 stays
with me (runs on the phone).

## Findings

### Step 1 (coder)

`55c689f`: `queue.rs` (`HubQueue`, `ItemView`, `QueueView`, `QueueSource`, `view`), `HubBoard::live_projects`,
the hub's prompt quoting the title plainly; 675 tests pass, lint clean (coder's run). Reviewed. Its choices:
the hub's machine is `hub_machine` (the flattened item already has `machine`, the poster's); one in-flight
slot per item; `sending_answer` keeps no text; a seen non-action goes straight to history; `has_item` for
step 3; history keeps an item cleared exactly 48 h ago.

### Step 2 (coder)

`8d78fc0`: `settings.rs` (`Settings`, `Quiet` with `new`/`contains`, `parse_time`, `Held` with `hold`/`tick`),
`notifications.rs` (kind `review`, the queue link, the `hold` argument of `apply`, `count_post`,
`QUIET_TAG`); `hubs.rs` passes a hold that never holds until step 3. 687 pass, lint clean (coder's run).
Reviewed. Its choices: only two-digit `HH:MM`; an unreadable time in the file reads as never; `count_post`
leaves `at_ms` 0 for the caller; the first tick outside resets the held count even when nothing is posted;
`looking` wins over `hold`; `Settings::save` returns its error for the caller to log.

### Step 3 (coder)

`1b20042`: `Hubs` gains a `HubQueue` per hub, `BoardView.queue`, `queue_mark`, `queue_answer`,
`queue_opened(now)` (sent at most once a minute, cancels `queue/quiet` every time), `settings`/`set_settings`,
`quiet_tick(minute)`/`quiet_tick_now`, `set_clock` (a fixed minute for tests), `local_minute` and
`local_zone_name` (jiff's system zone, on Android from `getprop persist.sys.timezone` when it reads UTC);
the Tauri commands; the loop wakes once a minute too; the deep link host `queue`. 3 wire tests in
`tests/hubs.rs` (answer to the live session, `no_session` after it ends, marks between the lists with a
refusal shown, the opened throttle, the review post with the queue link, held under quiet hours, the
count post once, cancelled by `queue_opened`). 690 pass, the file 3 more times green, lint clean (coder's
run). Reviewed. Lock order in the hold: hubs, shown, held; `quiet_tick` takes `view()` then `held` alone.
`quiet_tick` runs on every pass of the loop and builds a whole `view()` each time; cheap enough beside the
board's own.

### Steps 4 and 5 (coder)

`a6b4b67` (channel `review`, kind `review` on it, the manifest's second deep-link filter for host `queue`,
as Tauri's build writes it) and `e0d2a7c` (`ui/queue.js`: the home section under the questions, swipe rows,
`#queue[/open|/history]`, `#item/<hub>/<id>` with the answer form and the start link through
`NewSession.startAt(hub, path)`, `queue_opened` on routes and on becoming visible, the Quiet hours card;
`takeLink` for `claude-app://queue`). 690 pass, lint clean, `node --check` clean, APK built from the
committed tree (coder's run; no file in its worktree newer than the APK, its `ui/` the same as mine).
Reviewed. Open from the coder: whether an `https` link with `target=_blank` leaves the WebView on Android.

### Phone run 1, from 02:42 (Note20, APK of `e0d2a7c`)

Temp hub `/tmp/queue-s2` (the coder's debug build, copied; `127.0.0.1:47972` reached through `adb reverse`,
own socket, state dir and config, machine `q2box`; logs `hub.log`, `logcat.log`), the app's data cleared
(`pm clear`) and paired by typing the payload (the keyboard's space after `?` removed as notify2-s3 did).
A haiku session in my tmux (`tmux-me.sock`) in `/tmp/queue-s2/root/proj` (a `.git` written by hand with
origin `git@github.com:example/queue-app-test.git`; git commands in `/tmp` are refused by this worktree's
isolation), the worktree's mod 0.10.0, user's mod off. Screenshots `/tmp/queue-s2/shots/NN-*.png`. DND
was on (`zen_mode` 1): turned off for the run. Setup logged `quiet hours use the zone Europe/Brussels`, the
phone's zone (jiff's system zone read right; the `getprop` fallback wasn't needed).

- **Post and notify** (02:44): quiet hours switched off first (the default window 23:00–08:00 held at
  02:42). Four posts: decision `ship` (options yes/wait, default yes), problem `flaky`, done `s1` with an
  https and a path link, action `phone`. Two notifications posted on channel `review` (`dumpsys
  notification`), none for done or action.
- **Section** (`10-home-section`): under "Waiting on you", "To review 4", kind tags, project
  `queue-app-test`, title, first line, age. Bug: a stray "null" line under the list (and on the item
  screen): `replaceChildren` writes a null part out as text. Fixed in `b304e76`.
- **Answer** (02:45, `11`, `12`): the decision's screen shows lines, default, the two options, the text
  field. Tapping "wait": the hub routed it to the session, which read `The user answered your review item
  ship ("Ship the build tonight?"): wait` (title quoted plainly: the hub fix holds); the item cleared, its
  notification cancelled 0.4 s later.
- **Swipes** (02:45): right on `flaky` marked it seen (`queue q2 seen`, its notification cancelled); left
  on `s1` sent it to the back (`queue q3 back`, it moved below `phone`). `15-swiping-back`, caught mid-swipe:
  the amber layer shows but its "To the back" label sat under the row on the left; fixed in `b304e76`.
- **Open list** (`18`): `phone` swiped seen went to "Open (1)"; Done there gave `queue q4 done`.
- **History** (`19`): the three cleared items, newest first, with "done by phone (SM-N986B)", "seen",
  "answered “wait”".
- **Update** (02:46): a post on key `flaky` with a second line came back unseen with the new line marked
  NEW (`23`). Bug: no update count shown (`updates > 1` where `updates` counts updates); fixed in
  `b304e76` with the time of the last one, and rows now show the age of the last update.
- **Notification opens its item** (02:47): tapping "Decision: Which logo for the app?" in the shade opened
  `#item/<hub>/q5` (`21`). Android's back from there leaves the app (no history), as for session links.
- **Greyed decision and start link** (02:48, `24`, `25`, `26`): with the session `/exit`ed the form is
  greyed with "No session of queue-app-test on q2box" and "Start a session there ›", which opened the
  project screen (`#new/<hub>/p/0/proj`); Continue resumed the session (in the hub's tmux).
- **Answer by text after the resume** (02:49): the deep link `claude-app://queue/<hub>/q5` (by `am start`)
  opened the item, now enabled; "square one please" typed and sent reached the resumed session as its
  prompt.
- **External link** (02:51, `35`): tapping `https://example.com/report` loaded it inside the app's WebView,
  replacing the app; Back reloaded the app at home. Step 7 added for it.
- I set the Note20's `screen_off_timeout` to 600000 without reading the old value first; to restore by
  hand if it matters (noted under Open).
- **Quiet hours** (02:50 to 02:55, `40`, `41`): window set to 02:00–02:55 through the page's time pickers and
  switched on, the app sent home. A problem posted at 02:50 (`queue q6 posted`) raised no Android
  notification (nothing in logcat or the shade). At 02:55:08 one notification "3 items to review" (tag
  `queue/quiet`, channel `review`) came: every unseen item, the held one among them. Tapping it opened
  `#queue`, and `queue_opened` cancelled it 14 s later.

### Step 7 (coder) and phone run 2, from 02:55 (APK of `fbb6e73`)

`fbb6e73` (cherry-picked here as `6e3d0b8`): `NotifierPlugin.open` (an `ACTION_VIEW` for http/https only),
`notifier::open_url`, the `open_url` command, URL links drawn as buttons. Lint clean, 690 tests pass,
`node --check` clean, APK built from that commit, which has my `b304e76` (coder's run; the code on this
branch is that tree, only this brief differs). Installed over the first APK (pairing kept):

- No "null" left on the home screen or the item screens (`43`).
- The item screen says "posted 11 min ago · 1 update, the last 9 min ago" (`43`).
- `https://example.com/report` opened in Firefox (`topResumedActivity` org.mozilla.firefox, `45`); the app
  came back where it was.
- Mid-swipe, both labels now show on the uncovered side: "✓ Seen" on green (`49`), "To the back ↻" on
  amber at the right (`48`); both marks reached the hub (`queue q3 seen`, `queue q6 back`).

Clean-up (02:57): app data cleared (`pm clear`, which also unpairs it and takes its notifications down),
`adb reverse` removed, DND set back to priority (`zen_mode` 1), the logcat reader, both tmux servers and the
hub stopped by PID, `~/.claude/projects/-tmp-queue-s2-root-proj` deleted. The second APK stays installed on
the Note20. Logs and all screenshots stay in `/tmp/queue-s2/`; the ones that show each point are in
`briefs/done/queue-s2-app/`.

### Summary

Exit met on the Note20 against a temp hub with a live haiku session posting through `review`: the section
under the questions, both swipes, the Open list and Done, history, answers by option and by text that
reached the session as prompts (the title quoted plainly), a greyed decision with a start link that resumed
the session, a review notification on its own channel opening its item, and quiet hours holding one back and
posting the count when they ended. Not seen on the phone (tests only): a `QueueResult` refusal shown on an
item (the form is greyed whenever the app knows no session is live, so the refusal path needs a session the
hub refuses, such as an older mod; `tests/hubs.rs` covers `no_session` and `not_action`).

**For `docs/code.md`** (app section):
- `src/queue.rs`: the review queue merged across hubs: `HubQueue` (each hub's items from `Queue` and
  `QueueChanged`, this app's marks and answers in flight, the hub's refusals), `view` into `QueueView`
  (`unseen` by `order_ms`, `open` actions, 48 h `history`; one project name per `project.id`; `can_answer`
  from `HubBoard::live_projects`).
- `src/settings.rs`: `<data>/settings.json`: `Quiet` (on, `HH:MM` start and end, wrapping midnight; default
  on, 23:00–08:00), `Held` (review notifications held in the window, the count post at its end).
- `src/hubs.rs`: + a `HubQueue` per hub, `BoardView.queue`, `queue_mark`, `queue_answer`, `queue_opened` (at
  most once a minute, cancels the count), `settings`/`set_settings`, `quiet_tick`, `set_clock` (tests),
  `local_minute` (jiff's system zone; on Android `persist.sys.timezone` when it reads UTC).
- `src/notifications.rs`: + kind `review` with the link `claude-app://queue/<hub>/<item>`, the `hold`
  argument of `Shown::apply`, `count_post` (tag `queue/quiet`).
- `src/notifier.rs`: + `open_url` (the plugin's `open`: http/https in the browser).
- `lib.rs`: + commands `queue_mark`, `queue_answer`, `queue_opened`, `settings`, `set_settings`,
  `open_url`; the loop also wakes once a minute for `quiet_tick`; the zone logged at setup; deep link host
  `queue`.
- `src/board.rs`: + `HubBoard::live_projects`.
- `ui/queue.js`: the review section on home (under the questions), swipe rows (right seen, left to the
  back), `#queue[/open|/history]`, `#item/<hub>/<id>` (lines with the new ones marked, links, answer form,
  greyed with the start link through `NewSession.startAt`), the Quiet hours card; `app.js` takes
  `claude-app://queue[/<hub>/<item>]`.
- `gen/android/`: + channel `review` in `Notices.kt`, `NotifierPlugin.open`, the manifest's `queue` host.
- `tests/hubs.rs`: + the queue against a real hub (answers, marks, refusals, quiet hours with a fixed clock).
- Hub: `src/server/clients.rs`'s answer prompt quotes the title plainly.

**Open**:
- Held review notifications live in memory: a process restart during quiet hours loses the count (the
  items themselves stay on the hub).
- A held notification is never posted on its own, even after the window; only the count is.
- Android's back from an item opened by a notification leaves the app (no history), as session links do.
- A refusal from the hub wasn't seen on the phone (see Summary).
- The Note20's `screen_off_timeout` was set to 600000 (10 min) during the run; its earlier value wasn't
  read first.
