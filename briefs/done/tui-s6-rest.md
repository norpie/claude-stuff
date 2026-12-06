# Brief: `tui` stage 6, the rest of the app in the TUI

Role: worker. Branch: `worktree-tui-s6` from `main`. Files it may touch: `crates/claude-tui/`, the root
`Cargo.toml` and `Cargo.lock`, `nix/cargo-lock.nix`, and `docs/code.md`. Not `crates/claude-hub/`,
`crates/claude-app/` or `crates/claude-transcript/` without asking the lead (`SendMessage` to `main`): a
protocol change or a rule shared with the app is the lead's call. Not `plans/` or `STATUS.md`. Not
`~/repos/tuidom` itself, except adding entries to `~/repos/tuidom/.plans/ISSUES.md`.

## The symptom

`plans/tui.md` stage 6: "The review queue, notifications, the git view, usage and spend. Exit: nothing the user
does in the app is missing from the TUI." Stages 1–5b built the board, transcripts, acting (inbox, answers,
prompts, `/`, stop, clear, end, starts and resume), tuidom components and the look-and-feel guide. The app
(Code Remote, `crates/claude-app/`) also has:

- **The review queue** (`queue.rs`; `plans/queue.md`): items a lead posts (done, problem, action, decision),
  marked seen or sent to the back, decisions answered from given options or free text, actions closed.
- **Notifications** (`notifications.rs`, `notifier.rs`; `plans/notify2.md`): a list of notifications from
  sessions, questions in them answered, withdrawn ones gone.
- **The git view** (`git.rs`; `plans/git.md`): a repo's log paged, a commit with its files and diffs, the
  working tree's status and diffs.
- **Usage and spend** (`usage.rs`; `plans/usage.md`, `plans/spend.md`): the plan limits with their forecasts,
  per-session cost.
- **Settings and hubs** (`settings.rs`, `hubs.rs`): whatever of these the TUI doesn't already have.

All of it is in the hub's protocol (`crates/claude-hub/src/protocol.rs`: `ReviewRequest`/`ReviewAction`/
`ReviewReply`, `Notification*`, `Git*`, `UsageInfo`, `SpendInfo`). The TUI uses the same `client` module.

At the end, each of these has a screen in the TUI reached by a key and from the palette, live where the app is
live, on tuidom's components and to `~/repos/tuidom/docs/look-and-feel.md`, and the findings list anything of
the app's that the TUI still lacks, with why.

## The rule

As in stage 5b (`briefs/done/tui-s5b-fixes.md`): where tuidom has a component or primitive for something, the
TUI uses it, including its scrolling (no hand-cut windows of lines); where tuidom lacks it, file it in
ISSUES.md and message the lead before building around it. The diff view is the likeliest place for this:
check `CodeView`, `LogView` and the virtual list first.

## The evidence

- The app's Rust side (`crates/claude-app/src/`) and its tests show what each screen asks the hub and how it
  folds the replies; reuse those rules if they are pure, by moving them to a shared crate only with the
  lead's say (as stage 3 moved commands and starts to `claude-transcript`).
- The plans above for each feature's decisions (what is shown, what the user does).
- The TUI: `crates/claude-tui/src/`, `docs/code.md`; the stage briefs in `briefs/done/tui-s*.md`.

## What a good answer looks like

- Each area above on its own screen with headless tests against temp hubs in the existing style, covering the
  actions (mark seen, answer a decision, close an action, answer a notification's question, page the git log,
  open a diff).
- No behaviour of stages 1–5b lost; lint clean; workspace tests pass; the five nix packages build.
- A real run on jupiter with a separate device paired into a temp dir and revoked afterwards (not
  `tui@jupiter`, the user's, and not their running claude-tui): each new screen, text captures in the
  findings. Read-only on the user's real queue and notifications: don't mark, answer or close the user's
  items; post a test item of your own to a temp hub to check the actions. Don't close the `claude-hub` tmux
  session or windows that aren't yours.

## Steps

Written 01:38 by the worker. Each step ends with lint clean and `nix develop -c cargo nextest run -p claude-tui`
(step 1: `--workspace`) passing, plus the step's own check. New screens follow `ui.rs`'s pattern: a handle
struct with `open`, `show`, `view`, `key`, a `screen_kind` arm, a palette entry, a board key and a `key_groups`
entry; `main_column`, a bold title and a `FactLine` of counts, `centered` empty panes, a `StatusBar` footer of
2–4 hints fitted with `footer.rs`. Lists are `Table`s (vim keys through `ListKeys`), dialogs `Modal`/
`ConfirmDialog`, failures of the action just taken next to it, the rest as toasts. Headless tests against
temp hubs in `tests/<area>.rs`, in the style of `tests/answers.rs`.

Keys (new): board and top-level screens `R` review queue, `N` notifications, `U` usage, `H` hubs; in a
session `L` git (the session's or the shown agent's folder), `w` watch/unwatch.

1. **The app's pure rules to `claude-transcript`** (needs the lead's yes, asked 01:37). Files:
   `crates/claude-app/src/{queue,usage,git,hubs,lib}.rs`, `crates/claude-transcript/src/{lib,queue,usage,git}.rs`,
   `crates/claude-transcript/Cargo.toml`, `Cargo.lock`, `nix/cargo-lock.nix` if it changes. Pure move of
   `queue.rs`, `usage.rs` and `git.rs` (tests with them); the app imports them from `claude_transcript`.
   Check: `cargo nextest run --workspace` passes with the same test count as before the move; `claude-app`
   builds.
2. **The store.** Files: `crates/claude-tui/src/sessions.rs`, a new `src/notices.rs` (pure). Per hub in
   `HubSessions`: `queue: HubQueue` (applies `Queue`, `QueueChanged`, `QueueResult`; `connection_lost` on a
   drop), the standing notifications (`notices::Notices`: from `Snapshot` (each session's and the top-level
   list), `Event::Notification`, `NotificationWithdrawn`, `SessionRemoved` dropping that session's non-review
   ones; oldest first), the last `Usage` as a `usage::Reading`, `Watching`'s session ids, and the hub's
   features from `Welcome`/`Snapshot`. These messages no longer fall through to `requests.apply`. Accessors:
   `queue_view(now_ms)` (through `queue::view`, live projects = connected, not ended sessions'
   `QueueProject::of`), `notices()` (rows across hubs with machine and project), `usage_view(now_ms)`
   (`usage::choose`), `watched(hub, session)`, `spend_rows()` (sessions with `spend`, by total share);
   `queue_mark`/`queue_answer` send through `HubQueue::sending_*`; `opened(hub, session)` and the rule that a
   notification arriving for the session on screen sends `Opened` (only if the lead says yes to `Opened`).
   Check: unit tests for each fold (snapshot, add, withdraw, removal, a refused mark, a lost connection).
3. **The review queue screen** (`R`, palette `Review queue`). Files: new `src/queue_ui.rs`, `ui.rs`,
   `tests/queue.rs`, `tests/common/mod.rs` (a `review` post helper over `/mod/review`). `Tabs` `Unseen`,
   `Open`, `History` over one `Table` each (kind, project, title, machine, age; the kind's word toned:
   problem `Destructive`, decision `Warning`, action `Default`, done `Success`), Enter opens the item in a
   `Modal`: title, lines (new ones marked), links, default and options, the answer if any, refusal or pending
   as a muted line; keys there `s` seen, `b` to the back, `d` done (actions), `a` answer (decisions: a
   `RadioGroup` of the options plus `Other` text, as the answer form; only when `can_answer`, else the reason
   in words). `s`/`b`/`d` also work on the selected row. `QueueOpened` on show, at most once a minute,
   to hubs with the `queue` feature. The board's title `FactLine` gains `N to review` when unseen > 0.
   Check: headless: an item posted shows under Unseen; `s` moves it to History; `b` reorders; an action seen
   goes to Open and `d` to History; a decision answered reaches the session as a prompt (the mod's poll sees
   it); a refusal shows on the item; `QueueOpened` changes `last_opened_ms`.
4. **The notifications screen** (`N`, palette `Notifications`). Files: new `src/notices_ui.rs`, `ui.rs`,
   `session_ui.rs` (`w`, and `Opened` on open if the lead agrees), `tests/notices.rs`, `tests/common/mod.rs`
   (a `/mod/notify` helper). A `Table` of standing notifications across hubs, newest first (kind, project,
   title, text, machine, age). Enter: a question opens its session at the question with the answer modal open
   (through `Session::show_question` plus opening the modal); turn/notify open the session; review opens the
   queue at its item. A withdrawn one leaves the list. `w` in a session toggles watching for this device, its
   state as a fact in the sidebar. Check: headless: a notify shows and Enter opens its session; a question's
   notification answered from it settles the question and the row goes; withdrawn ones go; `w` sends `Watch`
   and the sidebar says `watched`.
5. **The git view** (`L` in a session, palette `Git`). Files: new `src/git_ui.rs`, `session_ui.rs` (the key),
   `ui.rs`, `tests/git.rs` (a temp git repo as the session's cwd, `git` from the dev shell). `Tabs` `Log` and
   `Changes`. Log: a `Table` (graph, short oid, subject with ref labels, author, age); the graph column from
   `git::Graph` rows as box glyphs (monochrome: tuidom ISSUES, cells are plain text); the next page asked
   when the selection is within a screen of the end and `more` (ISSUES: no reached-the-end signal); Enter
   opens the commit: subject, a `FactLine` (author, time, oid, committer when different), the message, and a
   `Table` of files (status, path, `+a −d`). Changes: the status's head (branch, upstream, ahead/behind) and a
   `Table` of staged, unstaged and untracked files with a section column. Enter on a file opens its diff: a
   `CodeView` (`numbers: false`) whose spans are the old and new numbers in muted, then the line toned (add
   `--success`, del `--destructive`, hunk header muted), from `git::parse_diff`; a cut or binary diff says so.
   Esc goes back one level (diff → commit/changes → log → session). `r` reloads. Requests go through
   `Requests` (`Want::Git*`); refusals as a centered muted line in words. Check: headless: the log of a repo
   with 3 commits and a merge shows lanes; with `limit` small a second page comes in on moving down; a
   commit's files; a file's diff with numbers and tones; the Changes tab lists a staged, an unstaged and an
   untracked file and opens an unstaged diff.
6. **Usage and spend** (`U`, palette `Usage`). Files: new `src/usage_ui.rs` (and pure `usage_text.rs` for
   reading the view JSON), `session_ui.rs` (sidebar), `ui.rs`, `tests/usage.rs`, `tests/common/mod.rs` (a hub
   with a usage dir holding a fixture `state.json`). Per shown account: each limit's label, a `ProgressBar`
   (tone by severity), percent, resets in, and its forecast in words (expected at reset ± spread, crosses at or
   the upper bound's crossing, daily budget); each hub's role line (shown, older, ended, unavailable with the
   reason in words, unheard); fetched age, amber past 15 min. Below, a `Table` of live sessions by their share
   of the week (project, name, own, with agents, Fable). In the session sidebar, under the facts: `Context`
   (tokens of window, percent, compacts at) and `Plan` (own and with agents) for the shown conversation (the
   lead or an agent). Check: unit tests on the JSON reading (the fixture and a missing-field one); headless:
   the screen shows the fixture's limits and forecast, an unavailable hub says why, and the sidebar shows a
   session's spend and context from a hello carrying them.
7. **Hubs** (`H`, palette `Hubs`; only if the lead agrees). Files: new `src/hubs_ui.rs`, `hubs.rs` (`Links`
   growable: `add`, `remove`), `ui.rs`, `main.rs` if needed, `tests/hubs.rs`. A `Table` of paired hubs
   (machine, status in words, addresses, device), `p` pair: a `Modal` with a `TextInput` for the payload and
   the device name, pairing in a task, its error as the input's; `x` remove behind a `ConfirmDialog`
   (stop the link, delete the credentials file, drop the hub from the board and the store). Check: headless:
   pairing a second temp hub from the screen shows its sessions on the board; removing it drops them and its
   file.
8. **Notes and final checks.** `docs/code.md`; lint; `cargo nextest run --workspace` three times; the five nix
   packages; the real run on jupiter: a device `tui-s6` paired into `/tmp/tui-s6-run/hubs` with the real
   hub and a temp hub, a private tmux server; the real hub read only (usage, notifications listed, git and
   spend on a scratch session started in a scratch repo, the user's sessions not opened); queue and
   notification actions on the temp hub; captures in `/tmp/tui-s6-run/cap/`; the device revoked and
   everything stopped after.

Who builds: steps 1–7 write code, so a `coder` builds them one at a time in its own worktree; I review each
diff and check, file tuidom's gaps, keep the notes and do step 8's runs.

## Findings

- 01:35 Start. Branch `worktree-tui-s6` at a6e4263; tuidom pin 9794e12 (local tuidom `main`).
- 01:37 Asked the lead: moving the app's queue, usage and git rules to `claude-transcript`; sending `Opened` and
  `QueueOpened`; a Hubs screen with pair and remove, `w` watch, settings skipped (quiet hours are Android posts
  only); two tuidom gaps (Table cells are plain text, so the lane graph is monochrome; no reached-the-end
  signal for paging).
- 01:39 Lead's answer: all five as defaulted. Pure move into `claude-transcript`, one module per area, app test
  count kept and named in the commit, no app behaviour change. `Opened` sent on open (parity); the user's
  sessions on the real hub not opened. The queue screen against a temp hub only. Hubs screen yes (remove behind
  a confirm, pair in a `Modal`), `w` watch; settings skipped (quiet hours hold Android posts, which the TUI
  doesn't make). In the real run no real hub entry removed or re-paired, only my temp device. Both tuidom gaps
  filed, interims as described.
- 01:42 Step 1 done (feccff7, fast-forwarded): `queue`, `usage` and `git` moved by `git mv` into
  `claude-transcript`, re-exported from `claude-app`'s lib so no other app file changed; `jiff` added. 959/959
  before and after (32 tests moved: app lib 81 → 49, transcript 40 → 72). Lint clean.
- 01:46 Step 2 done (55d006f `notices.rs`, ab99247 the folds and wiring; fast-forwarded). `HubSessions` keeps
  machine, features, device id, `HubQueue`, `Notices`, the last usage `Reading` and the watched sessions;
  accessors `queue_view`, `queue_mark`/`queue_answer` (return the message), `notices` (only those for this
  device), `usage_view`, `watched`, `features`, `spend_rows`. `Session::open_on` sends `Opened` and sets
  `Sessions::look`; a non-question notification for the looked-at session sends `Opened` again. 213/213
  `claude-tui`. Seen once by the coder and not again: `look::item_heights_match_the_model_before_and_after_a_tool_expands`
  failed in one fail-fast run (passed on rerun and a later full run); watched in the final runs.
- 01:57 Step 3 done (4657774, fast-forwarded): `queue_ui.rs`: `Tabs` Unseen/Open/History over one `Table`, the
  item `Modal` (`s` seen, `b` back, `d` done, `a` answer with a `RadioGroup` and `Other`, Ctrl-s sends since
  the radio group takes Enter), refusals in the app's words, `QueueOpened` at most once a minute; `R`, palette,
  board fact `N to review`. 11 headless tests (`tests/queue.rs`), 8 unit. Interim: the kind's tone colours the
  whole row (cells are plain text, ISSUES). Not testable headless: a hub's refusal of a mark (covered in the
  store's unit tests). The coder found Enter lost under load when `on_mount(focus_wrapped)` ran before the
  table existed; fixed here, the same pattern in `inbox_ui.rs` goes in step 4.
- The `look` flake (`item_heights_match_the_model_before_and_after_a_tool_expands`): the coder saw it fail in
  3 of 6 full `claude-tui` runs, never alone. A/B running: `main` at a6e4263 (`/tmp/tui-s6-ab`) against
  4657774 (`/tmp/tui-s6-abB`), four full runs each, alternating; logs in `/tmp/tui-s6-abwork/`.
- 02:00 A/B result (`/tmp/tui-s6-abwork/summary.txt`): the `look` test passed in all 8 runs (4 on a6e4263, 4 on
  4657774); a6e4263 201/201 four times. 4657774 failed `queue::s_marks_a_note_seen_and_it_moves_to_history` in 3 of
  4: the screen shows a mark at once (pending), and the test read the hub's list before the mark arrived. Test
  now waits for the hub (up to 10 s); 231/231 three times. The `look` flake stays unexplained: seen only under
  the coder's parallel builds, not here; watched in the final runs.
- 02:04 Step 4 done (be0d08d `Screens::close` for the palette arms, 6b303af the inbox's focus on a late table
  with `tests/inbox.rs` failing before, 4d3a13e the notifications screen and `w`; cherry-picked, the coder had
  based them on 4657774). `notices_ui.rs`: a `Table` newest first, Enter on a question opens the session with the
  answer modal, turn/notify open the session (whose `Opened` withdraws it), review opens the queue item. `w`
  sends `Watch`; the sidebar says `watched`; footer hint `w watch` ranked last. No board count: questions and
  review items are counted already. Hub rule: a turn end notifies devices that prompted since the last end plus
  those watching. Side effect of `Screens::close`: the palette's Inbox and Board now close the start screen too,
  which stops following a start (fixed in step 5's batch: closing without forgetting the start).
- The `look` flake found: it failed here once in four (240/241, `/tmp/tui-s6-abwork/look-3.log`). The two
  screens it compares differ only in the tool line, `◌ … running` then `✓`: the test waited for the call's row
  and the result row landed between the two captures. A test race, not the pane. It now waits for `✓ Read`;
  241/241 six times in a row.
- 02:14 Step 5 done (7ae343c `Starter::hide` so closing a screen keeps following a start; a47b3d9 `git_ui.rs`;
  20c1325 `L` and the palette; fast-forwarded). Log, Changes, commit and diff levels, Esc one level back, `r`
  reload; the next log page when the selection is within a screen of the end; lanes as one row of glyphs a commit
  (`●` node, `│` passing, `─╮╯├` joins; a branch tip joining a lane below reads `├─●`); the diff a `CodeView`
  with old/new numbers as muted spans. `L` is handled in `ui.rs` (the git screen holds the session handle);
  the session stays open under it. `ui::root_paged(dir, page)` sets the page size for the tests (default 200).
  7 headless tests on a real temp repo (lanes, a second page at size 2, files, a diff's numbers and tones, Changes
  with an unstaged diff, not a repo, 80 columns), 9 unit. 257/257.
- 02:19 Step 6 done (0a1d3d8 `usage_text.rs` and `usage_ui.rs`, e53dddd `U`, palette and the sidebar's Context
  and Plan; fast-forwarded). Wording after the app's `usage.js` (`41% → 88%  resets in 3 d 21 h`, `expected 88% at
  reset ± 21 · budget 15.3% a day`, hub roles, the read time amber past 15 min); the screen in a `Scrollable`
  with each limit's `ProgressBar`, the hubs' roles and a `Table` of sessions by share. Sidebar groups show only
  with figures (`Sessions::figures`). Tests run a real temp hub with a usage dir (claude-usage's spend fixture,
  times moved to now, an empty `usage.db` made through a new `claude-usage` dev-dependency): spend comes from the
  hub's own loop. 272/272 (7 + 2 unit, 5 headless). Text captures show the bar as a blank row (it is a fill).
- 02:32 Step 7 done (b06ab74, fast-forwarded): `hubs_ui.rs`, `Links` growable, `Board::remove_hub`,
  `Sessions::forget_hub`; `p` pairs in a `Modal`, `x` removes behind a `ConfirmDialog` (starts on Cancel), `r`
  reconnects; the device column is the id's first 8 characters (credentials hold no name). Tests in
  `tests/hubs_screen.rs`. 278/278. Open: at 80 columns the device column runs past the edge (table wider than
  the room, the `Table` columns-can't-grow issue).
- Final checks, first pass (`/tmp/tui-s6-abwork/final.txt`): lint clean; workspace 1035/1036, 1036, 1036. The
  failure: `hubs_screen::removing_a_hub_drops_its_sessions_and_its_file` pressed `j` after the pairing toast
  but before beta's row, so `x` asked about alpha; it now waits for both rows (3ea8b1c), 278/278 three times.
  The nix build of `claude-tui` failed: its build sandbox has no `git` for `tests/git.rs`; `git` added to
  `nativeCheckInputs` as the hub's package has it (5d6d7c3, with the lead's yes).
- 02:36 Real run on jupiter (captures in `/tmp/tui-s6-run/cap/`). Device `tui-s6` (53336b3d) paired with the real
  hub into `/tmp/tui-s6-run/hubs`; a temp hub (`claude-hub serve` on 127.0.0.1, machine `s6temp`) paired from the
  Hubs screen's `p` (`hubs-paired.txt`); a private tmux server `-L tui-s6`. Real hub, read only: the board with
  `3 to review` (`board.txt`), the usage screen with the real limits, forecasts and sessions by share
  (`usage.txt`), no notifications for this device (`notices-real.txt`); none of the user's sessions opened. On
  the temp hub with a scratch session (`/mod/hello` from my worktree): `s` on a done item, `s` then `d` on an
  action, a decision answered `left`, whose prompt reached the session's poll; a review notification opens its
  queue item; Enter on a notify opens the session and its `Opened` withdrew it (`notices-after.txt`); `w` shows
  `watched` and `w` again clears it (`unwatch.txt`); git: the log of this worktree (`vcs-log.txt`), paging,
  a commit's files (`vcs-commit.txt`), a file's diff with old/new numbers (`vcs-diff.txt`), Changes on a clean
  tree says `Nothing changed` (`vcs-changes.txt`); the temp hub removed from the Hubs screen behind the
  confirm, its credentials file gone (`hubs-remove-confirm.txt`, `hubs-removed.txt`). No error or panic in either
  TUI log.
- 02:40 Found in the run: pressing `G` past the first 200 commits loaded the next page (hub log: one `git log`
  per page) but left the view at the top with the selection out of sight. Cause, in tuidom: a `match` on a
  `Derived` rebuilds its branch whenever the derived's inputs change, even when its value doesn't (a `Derived`
  has no `PartialEq` to compare with), and the rebuilt `Table` starts scrolled to the top. The log's
  `match message.get()` read the log's revision, so each page rebuilt the table. Probe (a throwaway test,
  removed): `derived(move || { rev.get(); true })` under a `match` built its arm 1 then 3 times over two
  `rev.set`s; a plain signal set to the same value built it once. Docs (`reactive-ui.md`, "Derived values")
  say the opposite. Filed in tuidom's ISSUES.md ("A `match` on a derived rebuilds its branch…", uncommitted
  there); the lead agreed the interim.
- 02:44 Interim: `memo::settled` (a signal written by an effect; `Signal::set` skips equal values), one place to
  remove when tuidom compares. Used for the git screen's message and loaded scrutinees (57be583, with
  `git::the_selection_stays_in_view_while_pages_come_in`, which fails without it: the selected row out of view
  after the second page), and swept through the other screens whose scrutinees read the store's revision, so a
  hub update no longer rebuilds them (77c2fd8): the queue, hubs, inbox, notifications, usage and board tables
  (`count > 0`), the projects screen, the screen switch in `ui.rs`, and the queue's answer form (its `it`, which
  would have rebuilt the form, and its focus, on any hub event while answering). Left on `derived`: scrutinees
  that read only plain signals. 281/281 `claude-tui`. Rerun live: `G` three times keeps the selected row in view
  across pages (`vcs-paged.txt`).
- Cleanup: tmux server `-L tui-s6` killed; temp hub (pid 2016423) stopped; device `tui-s6` revoked on the real
  hub (`claude-hub clients` shows only the phone, `tui@jupiter` and `tui@mars`); the real hub's credentials file
  in `/tmp/tui-s6-run/hubs` deleted; `ps` shows nothing from `/tmp/tui-s6-run` or this worktree's `target/`. The
  coder's worktree (`agent-ac7c15de95678426a`) is locked by its agent's process (pid 424938), so not removed;
  its tip b06ab74 is on this branch.
- Open:
  - The sidebar's FactLine `worktree-tui-s6 · s6temp · watched · idle` is cut at the sidebar's width, so the
    state can be lost on a long branch name.
  - The usage account line names the machine twice (`jupiter  Read 1 min ago by jupiter`).
  - No blank row between the usage screen's Hubs group and the `Sessions by share` heading.
  - The queue's project name comes from `QueueProject` (the worktree folder, `agent-ae6c207…`), the
    notifications' from `project_name` (`claude`); the board and notifications agree, the queue doesn't.
  - The Hubs pair modal defaults the device name to `tui@<host>`, the user's own device's name; a second
    device on the same machine has to be renamed by hand.
  - At 80 columns the Hubs table's device column runs past the edge (tuidom's column widths).
  - The graph is monochrome (tuidom: `Table` cells are plain text); a branch tip joining a lane below reads
    `├─●`.
  - Settings skipped: quiet hours hold Android posts only, and the TUI makes none.
  - The `look` flake (`item_heights_match…`) found and fixed as a test race (fe6834f); not seen since.
- 02:51 Final checks at 146b720 (`/tmp/tui-s6-abwork/final2.txt`): lint clean; workspace 1037/1037 three times;
  the five nix packages build (claude-tui `/nix/store/g8n0ppnmlx80gfvm02x31kjm2ayafida-claude-tui-0.1.0`).
