# Brief: follow-ups from the `queue` and `git` stages

Role: worker. Branch: the worktree's own, from `main`. Files it may touch: `crates/claude-hub/`,
`crates/claude-app/`, `plugins/hub/`. Not `docs/code.md`, `STATUS.md`, `plans/` or other briefs: list what
`docs/code.md` should gain in Findings and the lead adds it.

## The symptom

Items left open by tonight's stages (`briefs/done/queue-s1-hub.md`, `queue-s2-app.md`, `git-s1-hub.md`,
`git-s2-app.md`, their "Open" lists), the ones that would show in daily use:

1. **Review notifications after a hub restart.** The hub keeps them in memory, so after a restart (every
   deploy) an unseen decision or problem has no notification until it is posted again. On start, the hub
   should raise them again for every unseen decision and problem it loaded; a phone that already shows one
   mustn't get it twice (the app's `Shown` keys by tag; check what a restarted hub's ids do to that).
2. **The quiet-hours count after an app restart.** The held count is in memory, so an app restart during
   quiet hours (Android killing it in the night, an update) loses the morning's count. Keep it on disk beside
   the settings.
3. **The git log on coming back.** Going back to the log from a commit or diff doesn't reload it; the
   uncommitted card at least should be fresh when the log shows again (the user may have been reading a diff
   while an agent committed). Reload the status; reload the log's first page only if HEAD or a tip moved, so
   the scroll position holds when nothing changed.
4. **Lane compaction.** A lane freed on the left stays an empty column until a new branch reuses it, so a
   long single line can sit in column 1. Shift lanes left when a column to their left frees (drawing the
   shift as a diagonal segment, as `git log --graph` does), with the page-boundary rule kept.

Exit: each item has a test (1: a hub restarted on the same state dir re-raises, and a client that saw the old
notification gets no duplicate; 2: held count over a reload; 3: the request logic; 4: the layout cases,
including a page boundary through a shift), lint and tests pass, and items 1–4 are checked on the Note20
against a temp hub (1: restart the hub with an unseen decision and see one notification; 2: kill the app
inside a short quiet window and see the count at its end; 3–4: by eye on a test repo), screenshots in
`briefs/done/queue-git-followups/`.

## The evidence

The four briefs above (Findings and Open), `docs/code.md`, `plans/queue.md` and `plans/git.md`.

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- **The Note20** only (`ANDROID_SERIAL=R5CN807MWEY`), each check under `flock /tmp/note20.lock`, given back
  between runs. Never the S24. Read a device setting before changing it and set it back at the end.
- Test repos and projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal
  paths).

## What a good answer looks like

The exit above.

## Steps

Written 04:00 from the code at `d171134`. Branch: `worktree-agent-a03f568d4f8682d91` (the harness's name for
this worktree). The design, where the brief is silent:

- **Review notifications are the hub's, not a session's.** Today they live in the posting session's
  `notifications`, so they go with the hub's memory on a restart and with the session when it is removed (an
  hour after it ends; the app cancels a removed session's notifications). A restarted hub knows no sessions
  until the mods hello again, and the app's client often reconnects first: its snapshot would cancel the old
  notification and the re-raise would post it again. So: `State.reviews: Vec<Notification>`, one list for
  the hub. A review notification's id is stable, `review-<item id>-<updates>` (item ids are kept across
  restarts in `queue.json`; `updates` changes on each update, which raises anew as now), so the same item
  version gets the same id before and after a restart and the app's `Shown` (keyed by `<hub>/<id>`) sees it
  as already shown. Raised and withdrawn through the same events as now; a session's removal leaves them.
  **On start**, after `Queue::load`, the hub raises one for every item that is a decision or problem with
  `seen_ms` and `cleared_ms` unset, oldest `order_ms` first, `at_ms` the item's `updated_ms`, whether or not
  its poster is known. **Snapshot**: a review notification goes in its poster's `SessionState.notifications`
  when that session is in the snapshot (so an older app still sees it), else in a new hub-level
  `ServerMsg::Snapshot.notifications` (`serde(default)`, skipped when empty; older apps ignore it, and lose
  such a notification on a snapshot, which they also do today on a restart). Cap: 32 hub-wide
  (`REVIEW_NOTIFICATIONS`), the oldest withdrawn `dropped`, as the per-session cap does.
- **The app**: `Shown::apply` reads the snapshot's hub-level list beside the sessions' (both count as
  listed); `SessionRemoved` no longer cancels a `review` post (the hub withdraws those itself). A new app on
  an older hub: a removed session's review notification stays until the next snapshot or a swipe (noted).
- **Held on disk**: `Held` serialised to `<data>/held.json` beside `settings.json` (`{count, inside}`),
  saved whenever it changes; a missing or unreadable file is the default. `Held::tick` takes `unseen:
  Option<usize>`: `None` (no hub's queue has arrived since the app started) leaves the state alone, so a
  restart after the window doesn't spend the count on an empty queue. `HubQueue` gains `loaded()` (a
  `Queue` message has arrived); `Hubs::quiet_tick` passes `None` until some hub's queue is loaded.
- **The git log on coming back**: `OpenLog` keeps the first page's `head`. `Hubs::git_log_moved(hub,
  session, agent) -> Result<bool>` asks a first page with `limit: Some(1)` and compares its tips (as a set)
  and head (branch and oid) with the open log's; no open log for that key, an open log with no tips, or a
  refusal: `true`. It never touches the open log (paging continues). A reply crossed with a real first page
  in flight is harmless (a 1-commit page pages on from `skip` 1; the check only reads tips). Command
  `git_log_moved`. The page: when it shows the log again with the same key (back from a commit or diff), it
  restores the scroll, reloads the status (redrawing the card) and calls `git_log_moved`; `true` runs the
  usual `loadLog()`.
- **Lane compaction**: at the end of each row, after the parents are placed, the free columns are squeezed
  out (every lane moves left over the gaps, order kept), and each `down` segment's `to` is mapped to its
  lane's new column, so the shift is drawn in the row's lower half as a diagonal (the page already curves a
  segment whose columns differ). Colours stay with lanes. With no gaps left, a new tip always takes the
  column after the last. The state carries over pages as now, so two `add` calls still give the rows of one.

1. **Hub: review notifications on the hub.** `protocol.rs`: `ServerMsg::Snapshot.notifications`
   (`Vec<Notification>`, default, skipped when empty), round trip with and without it. `state.rs`:
   `reviews`, `review_raise` (stable id, into `reviews`, withdraws the item's earlier one `replaced`, hub-wide
   cap), `review_withdraw` on `reviews`, snapshot placement as designed (per-device filter as for the
   others), `REVIEW_NOTIFICATIONS`; the existing review tests moved to the new home (a review raised with
   no known session is now kept; session removal leaves it; the cap is hub-wide; the id is
   `review-q1-0`). `server/mod.rs`: the raise on start for each unseen decision or problem. `watch.rs`: the
   snapshot's hub-level notifications as `standing` lines too. `tests/serve.rs`: a decision posted, a
   client sees its notification; the hub stopped and started on the same state dir; a new login's snapshot
   has a notification with the same id (hub-level); a session's hello afterwards raises no second one; a
   problem seen before the restart isn't raised. Forced edits only elsewhere (`Snapshot` literals in
   `client.rs`, `crates/claude-app/src/{board,hubs,notifications}.rs`). Files:
   `crates/claude-hub/src/{protocol,state,watch,client}.rs`, `crates/claude-hub/src/server/mod.rs`,
   `crates/claude-hub/tests/serve.rs`, literals in `crates/claude-app/src/`. Check: lint, all tests.
2. **App: shown across a hub restart.** `notifications.rs`: the snapshot's hub-level list read as designed;
   `SessionRemoved` skips `review` posts. Tests: a review shown from an event, then a snapshot listing it
   only hub-level: no post, no cancel; a snapshot without it cancels it; a session's removal leaves a
   review post and cancels its other kinds. `tests/hubs.rs`: paired with a queue hub, a decision posted
   (one post queued), the hub restarted on the same port and state dir, the app reconnected: no second post
   and no cancel of that tag (wait for the reconnect, then for the `Queue` to arrive, then check the
   changes). Files: `crates/claude-app/src/notifications.rs`, `crates/claude-app/tests/hubs.rs`. Check:
   lint, all tests.
3. **App: the held count on disk.** `settings.rs`: `Held` with `load(path)`, saved on each change, `tick`
   taking `Option<usize>` as designed. `queue.rs`: `HubQueue::loaded()`. `hubs.rs`: `Held::load` from
   `held.json` beside `settings.json`; `quiet_tick` passing `None` until a hub's queue is loaded. Tests in
   `settings.rs`: hold, reload, the count kept; a tick with `None` changes nothing and the next with a
   count posts; the old ones adjusted. `tests/hubs.rs`: quiet hours around a fixed clock, a review held, the
   `Hubs` dropped and a new one made on the same data dir (re-paired by its saved credentials), the clock
   moved past the window, `quiet_tick` before the queue arrives posts nothing, after it the count post.
   Files: `crates/claude-app/src/{settings,queue,hubs}.rs`, `crates/claude-app/tests/hubs.rs`. Check: lint,
   all tests.
4. **App: the log on coming back.** `hubs.rs`: `OpenLog.head`, `git_log_moved` as designed; `lib.rs`: the
   command; `ui/git.js`: the return path as designed. `tests/hubs.rs` (in or beside
   `the_repo_log_commits_status_and_diffs_go_through_the_app`): after a first page, `false`; a commit made
   in the repo: `true`; a fresh first page, then `false`; a checkout of another branch (tips the same,
   HEAD moved): `true`; after a `false` check `more` still continues the open log; another session's key:
   `true`. Files: `crates/claude-app/src/{hubs,lib}.rs`, `crates/claude-app/ui/git.js`,
   `crates/claude-app/tests/hubs.rs`. Check: lint, all tests, `node --check ui/git.js`.
5. **App: lane compaction.** `git.rs` as designed. Tests: a branch whose lane ends left of a long line
   shifts it to column 0 with one diagonal `down` segment (`from` the old column, `to` the new) and the
   rows below in column 0; two gaps closed at once; a merge whose second-parent lane closes then shifts
   the lanes right of it; a page boundary right after a shift (two `add` calls give the rows of one); the
   tests that relied on gap reuse updated to the new columns. Files: `crates/claude-app/src/git.rs`.
   Check: lint, all tests; then the APK builds (`nix develop .#android -c claude-app-apk`).
6. **On the Note20 (me).** Temp hub `/tmp/qgf` (own socket, port, state dir, tmux server), the Note20 paired;
   1: a decision posted by a test session, its notification shown, the hub restarted on the same state dir:
   still one notification (`dumpsys notification`, logcat `notification post` lines); 2: a quiet window of
   a few minutes around now, a problem posted (held), the app force-stopped inside the window and started
   again, the count posted at the window's end; 3: a test repo, a commit opened from the log, a commit made
   meanwhile, back: the card and the new commit; back again with nothing changed: the scroll kept; 4: a repo
   where a branch's lane frees left of a long line, by eye. Screenshots to `briefs/done/queue-git-followups/`.

Builders: steps 1 to 5 write code, so a `coder` builds them, resumed per step in one worktree; step 6 stays
with me (runs on the phone).

## Findings

### Step 1 (coder)

`de7e582`: `State.reviews` (hub-wide, cap 32), ids `review-<item>-<updates>`, raised on start for unseen
decisions and problems (`at_ms` = `updated_ms`), snapshot placement (the poster's session when listed, else
`Snapshot.notifications`), `watch` prints the hub-level ones as `standing`; test
`review_notifications_survive_a_hub_restart_with_the_same_ids` (same id after a restart, hub-level until the
poster's hello, no second raise on that hello, a seen problem not raised). 743 pass, lint clean (coder's
run). Reviewed.

### Step 2 (coder)

`2cca546`: `Shown::apply` lists the snapshot's hub-level notifications beside the sessions'; `SessionRemoved`
leaves `review` posts; unit tests, and `a_hub_restart_neither_reposts_nor_cancels_a_standing_review` in
`tests/hubs.rs` (post seen once as `<hub>/review-<item>-0`, hub stopped and restarted on the same port and
state dir, after the reconnect and the `Queue`: no change queued). The test pins the clock at 12:00, since
the default quiet window held the post at 04:00. 746 pass, lint clean (coder's run). Reviewed.

### Step 3 (coder)

`529b6a3`: `Held` in `<data>/held.json` (`{count, inside}`, saved on each change, a write on entering the
window only when `inside` flips), `tick(.., Option<usize>)`, `HubQueue::loaded()`, `quiet_tick` passing `None`
until some hub's queue has arrived; test `a_held_count_survives_an_app_restart_and_waits_for_the_queue` (held
at 23:00, a new `Hubs` on the same dir, a tick at 09:00 before the reconnect posts nothing, after it "1 item
to review"). 749 pass, lint clean (coder's run). Reviewed.

### Step 4 (coder)

`b17688a`: `OpenLog.head`, `Hubs::git_log_moved` (a 1-commit first page; tips as a set and HEAD compared),
the `git_log_moved` command, `refreshOnReturn` in `ui/git.js` (status and the check together; `loadLog()`
when moved or the check fails); test `the_log_says_whether_the_repo_moved_since_its_first_page`. 750 pass,
lint clean, `node --check` clean (coder's run). Reviewed. Found by the test: a new branch at a commit that is
already a tip leaves the tip set as it was, so a ref added (or deleted) without a commit moving doesn't
reload the log; its label shows after a pull or the refresh button. Noted under Open.

### Step 5 (coder)

`536dd29`: lane compaction at each row's end (lanes squeezed left over free columns, the row's `down`
segments mapped to the new columns, so the shift draws as a diagonal); the gap-reuse tests now expect the
closed-up columns; new tests for a long line shifted to column 0, a merge's closing lane shifting the one to
its right, and every page cut through those shifts. No test closes two gaps in one row: under these rules a
row frees at most one lane, so with compaction there is never more than one gap. 753 pass, lint clean
(coder's run). Reviewed. APK and the debug `claude-hub` built from `536dd29` in the coder's worktree.

Final check on `7092f8b` (my run, 04:13): lint clean, 753 tests pass.

### Phone run, from 04:14 (Note20, APK of `536dd29`)

Temp hub `/tmp/qgf` (the coder's debug `claude-hub` of `536dd29`, copied to `bin/hub`; `127.0.0.1:47985`
through `adb reverse`, own socket `mod.sock`, state dir, config, machine `qgfbox`; logs `hub.log`,
`logcat.log`; tools in `tools/`). No Claude session: a mod session `qgf-s1` made by `curl` on the socket
(`/mod/hello` with `cwd` the test repo, `/mod/review` posts), which is all items 1–4 need. Read first:
`zen_mode` 1 (DND priority), `screen_off_timeout` 600000. App data cleared (`pm clear`), paired by typing
the payload (the keyboard's space after `?` deleted again). DND turned off with `cmd notification set_dnd
off` (`settings put global zen_mode 0` didn't take: the shade still said DND on and hid the post).

- **1, review notification over a hub restart** (04:15, `10`, `11`): quiet hours switched off (it was
  04:15, inside the default window). Decision `ship` posted: one post, tag `<hub>/review-q1-0`, on channel
  `review`. Hub killed and started on the same state dir; the app reconnected (`snapshot`) with no session
  known to the hub: no `notification post` or `cancel` line in logcat, `dumpsys notification` still the one
  record with the same tag, the shade the same. The poster's hello afterwards: still nothing.
- **2, the held count over an app restart** (04:16 to 04:22, `20`, `21`): quiet hours set on through the
  page, 23:00 to 04:22 (the end typed in the picker). Problem `flaky` posted at 04:16: no post (held).
  The app force-stopped at 04:16:59 and started again at 04:17:19, inside the window (logcat: the zone,
  `service: start`, the hub connected). At 04:22:14 `notification post queue/quiet: 2 items to review`,
  on channel `review`.
  Side finding: the force-stop also took the decision's notification out of the shade (Android cancels an
  app's notifications on a force-stop), and the restarted app didn't post it again, since `Shown` on disk
  still lists it. A process killed by the system for memory keeps its notifications, so this is the
  force-stop and the user's "clear" only. Noted under Open.
- **4, lane compaction** (04:23, `40`): the test repo (`tools/mkrepo.sh`: 70 commits on `main` with a merged
  `feature`, an orphan `notes` whose root is dated between main's last two commits and whose tip is the
  newest). Rows: `notes` tip in column 0; `main`'s tip in column 1 while the notes lane waits for its root;
  at the root, column 0 frees and main's line bends into it with a diagonal in that row's lower half; the
  rest of main in column 0. The merge below draws as before (`50`).
- **3, the log on coming back** (04:23, `50`, `52`, `54`): scrolled down to the merge, a commit opened and
  Back with nothing changed: the same scroll (`52` equals `50`); the hub saw `git status` and `git log: 1
  commits`, no full page. A commit opened again, a commit made in the repo and an untracked
  `AGENT-NOTES.txt` written meanwhile, Back: status, the 1-commit check, then `git log: 77 commits`; at the
  top the card shows the untracked file and the new commit heads the log as `main` (`54`). After a reload
  the list keeps its scroll offset, not its place (the rows shift down by the new ones).

Clean-up (04:24): app data cleared (`pm clear`, unpairing it and taking its notifications down), `adb
reverse` removed, DND set back to priority (`zen_mode` 1, as read), `screen_off_timeout` 600000 as read,
the logcat reader and the hub stopped by PID. No Claude session was started, so no folder in
`~/.claude/projects/`. The APK of `536dd29` stays installed on the Note20. Logs and all screenshots stay in
`/tmp/qgf/`; the ones that show each point are in `briefs/done/queue-git-followups/`.

### Summary

Exit met: each item has its tests (1: `review_notifications_survive_a_hub_restart_with_the_same_ids` in
`tests/serve.rs` and `a_hub_restart_neither_reposts_nor_cancels_a_standing_review` in the app's
`tests/hubs.rs`; 2: `a_held_count_survives_an_app_restart_and_waits_for_the_queue` and the `settings.rs`
units; 3: `the_log_says_whether_the_repo_moved_since_its_first_page`; 4: the layout units in `git.rs`,
including every page cut through a shift), lint clean and 753 tests pass, and all four were seen on the
Note20 against a temp hub.

**For `docs/code.md`**:
- Hub `protocol.rs`: + `ServerMsg::Snapshot.notifications` (hub-level notifications whose session isn't in
  the snapshot: review ones).
- Hub `state.rs`: review notifications move from the sessions to `State.reviews` (hub-wide, cap
  `REVIEW_NOTIFICATIONS` 32), ids `review-<item>-<updates>` (the same across a restart); a session's
  removal leaves them; the snapshot puts each in its poster's session when listed, else hub-level.
- Hub `server/mod.rs`: on start, a review notification raised for every unseen decision and problem in
  `queue.json`.
- Hub `watch.rs`: the snapshot's hub-level notifications as `standing` lines.
- App `src/notifications.rs`: `Shown::apply` lists the snapshot's hub-level notifications too;
  `SessionRemoved` leaves `review` posts.
- App `src/settings.rs`: `Held` kept in `<data>/held.json` (`load`, saved on change); `tick` takes `None`
  while no hub's queue has arrived.
- App `src/queue.rs`: + `HubQueue::loaded`.
- App `src/hubs.rs`: + `OpenLog.head`, `git_log_moved` (a 1-commit first page, tips as a set and HEAD
  compared with the open log's); `quiet_tick` waits for a queue; `held.json`.
- App `src/lib.rs`: + command `git_log_moved`.
- App `src/git.rs`: `Graph` closes up free columns at each row's end (the shift drawn as a diagonal in the
  row's `down` segments), so a new tip goes after the last lane.
- App `ui/git.js`: `refreshOnReturn` (back on a log already shown: status reloaded, the log only when
  `git_log_moved`).
- Tests: hub `tests/serve.rs` + `review_notifications_survive_a_hub_restart_with_the_same_ids`; app
  `tests/hubs.rs` + `a_hub_restart_neither_reposts_nor_cancels_a_standing_review`,
  `a_held_count_survives_an_app_restart_and_waits_for_the_queue`,
  `the_log_says_whether_the_repo_moved_since_its_first_page`.

**Open**:
- A ref added or removed at a commit that is already a tip (a new branch at HEAD, a tag) doesn't count as
  moved, so coming back doesn't show its label; a pull or the refresh button does.
- After a force-stop (or the shade's clear), notifications the app had posted are gone and aren't posted
  again while `Shown` lists them. Older than this work; any kind, not only review.
- An older app (before `2cca546`) against the new hub loses a review notification on a snapshot whose
  poster isn't listed (a hub restart, a reconnect that can't resume): it reads only the sessions' lists.
  The user's S24 gets the new app with this batch. A new app against an older hub keeps a removed
  session's review post until the next snapshot or a swipe.
- The first deploy of the new hub changes the review notifications' ids (`<run>-n<k>` to
  `review-<item>-<updates>`): each standing one is cancelled and posted once more, that time only.
- After the log reloads on coming back, the list keeps its scroll offset rather than its place, so the
  rows shift down by the number of new commits.
