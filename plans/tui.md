# Plan: `tui`, one TUI for every session (2026-12-05)

PLAN.md's `tui`: every Claude Code session lives in a hidden tmux pane, and one TUI built on tuidom-ui
orchestrates them all through the hubs.

## Where it starts

- The hub (`crates/claude-hub/`) starts sessions in a tmux session of its own (`tmux_session`, default
  `claude-hub`) and records each session's `tmux_pane`. Its protocol (`src/protocol.rs`) carries everything the
  app uses: the board, agent trees, transcripts and history, questions and permission checks, prompts with
  images, stop and `/clear`, slash commands, projects and starting or resuming a session, notifications, the
  review queue, git, usage and spend.
- `claude-hub watch` (`src/watch.rs`) is already a Rust client: `client::pair`, `Credentials` saved to a file,
  and a connection that reconnects. The TUI can use the same `client` module.
- tuidom (`~/repos/tuidom`, public on GitHub as `norpie/tuidom`) has the engine, `tuidom-ui`, a component library
  (lists, markdown and code views, log view, command palette, modals, file picker, fuzzy filter),
  virtualization, a router and charts. Its tests run headless (`HeadlessRuntime`, `Harness`).
- The app's decisions (`plans/app.md`) settled how sessions, transcripts and questions are shown; the TUI
  starts from those.

## Decisions

1. **The exit (PLAN.md).** The user works through the TUI alone for a day, with no session attached directly.
2. **Own view only (user, 2026-12-05).** The TUI draws everything from the protocol and has no way into the
   raw tmux pane. Anything the TUI can't do without the pane goes into the protocol.
3. **All paired hubs (user, 2026-12-05).** It pairs with every machine's hub, as the app does, and shows them
   on one board.
4. **First cut (user, 2026-12-05).** The board, live transcripts, answers to questions and permission checks,
   prompts and stop, and starting a session from a folder. The queue, git, usage and spend come after.
5. **Location (user, 2026-12-05).** `crates/claude-tui` in this workspace, using `claude-hub`'s protocol and
   client.
6. **Transcripts (default, from `app.md` decision 6).** Prompts, replies and agent reports in full. Each tool
   call is one line (tool, target, ok or failed) that expands to its input and output. Thinking is hidden.
7. **Keys (default).** Vim-style movement and a command palette for everything else. Every action can be done
   without the mouse.
8. **tuidom as a dependency (default).** A git dependency pinned to a revision, so the nix build can fetch it.
   A change tuidom needs is made in its own repo, and the pin moves after it lands there.
9. **Machine tags (user, 2026-12-08).** With several hubs, a session row shows its machine as a short coloured
   tag (one or two letters), so the name keeps nearly all of the left column.
10. **tuidom's issues (user, 2026-12-08)** are fixed by tuidom's own session; the TUI keeps its stopgaps until
    the pin moves past each fix. Done 12-08: pinned at 1331f6e, stopgaps replaced (`briefs/done/tui-tuidom-pin.md`).

## Stages

Proposed by the lead, 2026-12-05.

1. **Crate, pairing and the board** (done). `crates/claude-tui` with the tuidom dependency and a nix package. It
   pairs with a hub from the payload `claude-hub pair` prints, keeps credentials per hub and reconnects, and
   shows a live board of every session across hubs (project, branch, machine, state, running agents).
   Headless tests against a temp hub. Exit: on mars, the board shows mars's and jupiter's sessions and follows
   them live.
   - [x] crate, tuidom git dependency, flake package
   - [x] pairing and credentials for several hubs
   - [x] the board, live
2. **Transcripts** (done). A session's agent tree and each agent's transcript (decision 6), virtualized, with history
   paged in on scroll. Exit: a long multi-agent session reads and scrolls without lag.
   - [x] agent tree
   - [x] transcript view, expandable tool lines
   - [x] history paging
3. **Acting** (done; exit met 12-06). An inbox of open questions, each opening in its transcript to be answered there (no
   permission checks: the sessions run in bypass mode, `hub.md` decision 5); a prompt box with the `/` command menu; stop and `/clear`; starting a session from a folder and
   resuming a past one. Exit: the user runs a multi-agent session start to finish from the TUI.
   - [x] inbox and answers
   - [x] prompts, slash commands, stop, `/clear`
   - [x] new session from a folder, resume
4. **Components** (done). The TUI's hand-drawn pieces rebuilt on tuidom's components (dialogs, forms, lists, the
   tree, markdown, toasts), gaps filed in tuidom. Added 12-05 at the user's question why the TUI doesn't use
   the library's components. Exit: every piece with a fitting component uses it, no stage 3 behaviour lost.
   - [x] dialogs, answer form, `/` menu
   - [x] start screen, project list, inbox, board
   - [x] agent tree, transcript markdown, toasts
5. **tuidom's fixes and its guide** (done). The pin moved past tuidom's fixes
   for stage 4's gaps, each workaround replaced by the fixed component, every screen restyled to tuidom's
   `docs/look-and-feel.md`. Added 12-05 at the user's word. Exit: no stage 4 workaround left, each screen
   checked against the guide, nothing from stages 3–4 lost.
   - [x] pin moved, workarounds replaced
   - [x] screens to the guide
6. **The rest of the app** (done). The review queue, notifications, the git view, usage and spend. Exit: nothing the
   user does in the app is missing from the TUI.
7. **A day through the TUI.** The user works through it alone for a day, and what's missing or wrong is fixed
   as in `polish`. Exit: decision 1. The list, numbered as the user gives it:
   - [x] 1. **Glanceable transcript.** Colour to tell kinds of row apart at a glance: a tool call, a message
     to the user, a subagent's message, a background task's notice. In the user's screenshot (12-06) they
     read nearly alike: the lead's replies, `✓ SendMessage …`, `worker · Frame gen wiring to screen ✓ Agent
     … is waiting …` and `✓ Background command … completed` are all the same plain grey.
8. **The session screen from the first day's notes.** Added 12-06 at the user's word, ahead of the rest of
   stage 7: the board folded into the session screen (sessions, usage and a queue teaser left, session info
   right), tool runs and subagent messages collapsed, agent state dots and spinners, the tuidom pin moved for
   copy on select and a vim prompt. The app's finished agents in one row, queue projects named by folder in
   the hub. Briefs `done/tui-s8-session.md`, `done/app-done-agents.md`.
   - [x] session screen (`tui-s8-session`)
   - [x] app and hub (`app-done-agents`)

## Left open

- tuidom `Tree` rows can't hold a coloured mark or spinner; the session list and agents are `List`s drawing
  their own mark (filed in tuidom's ISSUES.md, uncommitted there).
- Mouse clicks and copy on select untried live (tmux can't send clicks); headless tests cover the clicks.
- claude-hub's nix test phase failed three times under load (`tests/serve.rs`, `Connection reset by peer`,
  a different test each time) during `app-done-agents`, only while the machine was locked up by builds in
  several repos. Dropped (user, 12-08): it says nothing about the hub.
- Claude's exit dialog ("background work is running") is answered by the hub only for sessions in tmux; one
  outside tmux still ends `lost` (`briefs/done/hub-exit-dialog.md`). Parked (user, 12-08): sessions start
  through the TUI or the app, in tmux.
- tuidom gaps from stage 5, filed in its ISSUES.md: `Suggestions` takes no Tab or Ctrl-n/p (so the `/` menu
  lost them); `FilePicker` hides its selection (so `N` and `s` act on the root), has no detail field and can't
  refresh; its `loading…` row takes the first selection; `Table` columns can't grow (the board's name is fixed
  at 30); the guide doesn't cover a transcript with selectable items.
- tuidom gaps from stage 5b, each with an interim in the TUI: `virtual_list_measured` keys items by index (so
  the transcript is a keyed `each` that builds every item's nodes on open; fine to a few thousand rows), no
  scroll anchoring (`Session::keep_place` holds the view when history pages in), `Suggestions` hints have no
  width cap (the `/` menu pads and cuts its descriptions), `StatusBar` doesn't shrink (`footer.rs` drops
  hints by rank), `TextArea`'s bar shows only on focus (styled on through its `style` prop).
- tuidom gaps from stage 6: `Table` cells are plain text (the git graph is one colour), no reached-the-end
  signal (the git log pages in when the selection nears the end), and a `match` on a derived rebuilds on every
  input change even when the value is the same (`memo::settled` holds each screen's value until it changes).
- Seen once in stage 5 and not again: the
  session screen hung mid-build with 43 tests timing out (none in nine full runs since).

## Log

- 2026-12-05 12:17 Planned with the user: own view only, every paired hub, a first cut that can run a session,
  `crates/claude-tui` here. Stages proposed by the lead.
- 2026-12-05 12:49 Stage 1 landed (83f45a7, `briefs/done/tui-s1-board.md`): `claude-tui` with `pair`, `hubs` and a
  live board over every paired hub, headless tests against temp hubs, a nix package (the four packages now
  share `nix/cargo-lock.nix` for tuidom's hashes). Real run on jupiter as `tui@jupiter` (mars offline): 4 live
  sessions, agent lines within 20 s. Open: selection keyed by position, not id; Ctrl-d/u, "Reconnect all"
  and a board taller than the screen untested.
- 2026-12-05 13:05 Full runs on `main` flaky, 3 of 7 failed: `claude-tui` `two_hubs_both_show` (both hubs
  connected, one hub's session never shown) and `claude-app` `an_unreachable_hub_is_marked_and_its_sessions_go_stale`.
  Back to the stage 1 worker to fix.
- 2026-12-05 13:03 Flaky test fixed and landed (3179c2d): tuidom's `Signal::update` drops a write made from
  another thread while an update runs (4 threads × 2000 updates kept 1823 of 8000), so one hub's snapshot
  could be lost; board writes now go through `hubs::SharedBoard` (a mutex, then `set`). Board tests 30/40
  before, 40/40 after; full workspace 12/12 on the branch, 784/784 on `main`. The hubs strip is spaced. The
  `claude-app` failure didn't reproduce (30/30 of its file and 15/15 full runs at ee0e6bc); likely a login
  timing out under load. The tuidom fault is open there.
- 2026-12-05 14:15 Stage 2 landed (8263c26, `briefs/done/tui-s2-transcripts.md`): Enter on the board opens a
  session's agent tree and live transcript (tool lines expand, thinking hidden, markdown drawn), its own
  viewport that follows the bottom and keeps its place as history pages in; the board's selection is keyed
  by id. The app's transcript fold moved to `crates/claude-transcript` (no behaviour change, 139 tests
  either side). A deadlock from writing a signal under the store's mutex (tuidom flushes effects inline on
  the writer's thread when they have no session) fixed in both stores; nextest kills a `claude-tui` test
  after 2 min. Task-notification text is now XML-unescaped, which changes the app's text too (rides with the
  next app batch). 841/841 four times on the branch and once rebased; all five nix packages build from
  `main`. Real run as `tui-s2@jupiter` (revoked): 812 lines paged in three pages, no lag, 35 MB. Open: two
  clients on one credentials file break each other (token rotation); an agent's transcript grew 491→623
  lines on reopening, unexplained; `k` doesn't leave following while the selection is on screen; history
  asks have no timeout; `unknown_row` paging steps one row per ask; tool images not drawn.
- 2026-12-05 14:27 tuidom: `Signal::update` from several threads fixed upstream (f9f2e36), and which thread runs
  effects documented with a warning on inline off-task flushes (b1bd033). Stage 3 moves the pin there.
- 2026-12-05 15:32 Stage 3 landed (c778107, `briefs/done/tui-s3-acting.md`): inbox (`i`) and a question
  count on the board, answering in the transcript (single, multi, Other), a multi-line prompt box (Enter
  sends, Alt-Enter newline; a note in an agent's view), the `/` menu, `s` stop, `C` `/clear` and `E` end
  behind y/n, starts from a folder (`n`, browse, make one, model and agent) and resume from the project list
  (`P`). Also: tuidom pinned at b1bd033, `k` leaves following, history asks give up after 20 s, a lock on
  the credentials dir, `CLAUDE_TUI_LOG`. The app's command and start rules moved to `claude-transcript`
  (pure move, 140 tests either side). 915/915 on `main`, lint clean, all nix packages build. Real run as
  `tui-s3@jupiter` (revoked) in `~/repos/tui-s3-scratch` (removed): start, prompt, an agent, a question
  answered from the TUI, stop, all worked; ending stuck at claude's exit dialog (a background task was
  running), ended by hand. b1bd033's inline-flush warning fired once per run: a tuidom race on screen
  switch, filed there. Untested headless: a refused answer, a second client answering, several hubs on the
  start screen, picking an agent for a start.
- 2026-12-05 15:57 Stage 4 added (components): stages 1–3 used only `CommandPalette`, `KeyHelp`, `StatusBar`,
  `KeyHint`, `TextArea` and `virtual_list`, and drew the rest as text lines with one key dispatcher. The user
  asked for the rework before the rest of the app (`briefs/tui-s4-components.md`).

- 2026-12-05 16:55 Stage 4 landed (898ca5e, `briefs/done/tui-s4-components.md`): confirmations on
  `ConfirmDialog`, the answer form a `Modal` (`RadioGroup`/`Checkbox`/`TextInput`), the `/` menu a `Popover`
  `List`, the start screen on `List`, `SegmentedControl`, `Combobox` and a `Modal`, inbox and projects on
  `Table`, the board on `List`, the agent tree on `Tree` with real focus between panes, failures as toasts.
  Keys changed: the answer form moves by Tab/Space/arrows, a start is Ctrl-s or Enter on `Start`, Tab walks
  tree → transcript → box. 10010 → 10636 lines; 181 `claude-tui` tests; 935/935 on `main`, lint clean, nix
  packages build. Real run as `tui-s4@jupiter` (revoked), before and after captures in the brief; four layout
  faults found and fixed with tests. Six tuidom gaps filed (entries 4–9).
- 2026-12-05 22:53 The user fixed tuidom's issues 3–9 (9794e12, on GitHub) and added a
  look-and-feel guide; `Split`'s Tab stop is intended.
- 2026-12-05 22:55 Stage 5 added (tuidom's fixes and its guide) before the rest of the app, so the new
  views are built to the guide; worker started (`briefs/done/tui-s5-guide.md`).
- 2026-12-06 00:28 Stage 5 landed (bbf3e00, `briefs/done/tui-s5-guide.md`): tuidom pinned at 9794e12, all six stage 4
  workarounds replaced (`ListKeys` for vim keys, tuidom's scroll-to-focus, the `/` menu on `Suggestions` with
  Enter to complete, `FilePicker` over the hub, the board a `Table` with toned rows, transcript markdown from
  `markdown_lines` with prompt cards), and every screen to the look-and-feel guide (titles, count lines,
  centred empty panes, short footer hints, a session sidebar, a growing prompt box, a grouped palette). 931/931
  on `main`, lint clean, the five nix packages build. Real run as `tui-s5@jupiter` (revoked), captures before
  and after in the brief; a cut-off sidebar line found and fixed. Two exited scratch windows left in the
  `claude-hub` tmux session.
- 2026-12-06 00:42 The user's look at stage 5: the `/` menu's descriptions don't line up and run off screen, a gap
  under the prompt box, footer hints off screen, the prompt bar should stay purple, and the transcript has no
  wheel scrolling because it is still stage 2's own viewport. Stage 5b brief (`briefs/done/tui-s5b-fixes.md`), worker
  started.
- 2026-12-06 00:50 The user, to bed: finish the rest. The hub's exit-dialog gap briefed (`briefs/done/hub-exit-dialog.md`)
  and started alongside 5b (hub crate only); stage 6 after 5b lands.
- 2026-12-06 01:08 Hub exit-dialog fix landed (9075051, `briefs/done/hub-exit-dialog.md`): when the mod takes a
  client's end, the hub watches the session's pane for up to 60 s and answers "Exit and stop tasks" (cursor
  moved Up to it, Enter only there, three tries); the client gets `done` and the end, not `lost`. No protocol
  change. Headless tests with a fake tmux; a real haiku session with a background `sleep 300` on a temp hub
  ended in two seconds. 935/935 on `main`, lint clean, nix builds. Takes effect with the user's deploy.
- 2026-12-06 01:35 Stage 5b landed (0724b36, `briefs/done/tui-s5b-fixes.md`): the transcript on tuidom's scrolling
  (a keyed `each` in a scroll container: wheel, PageUp/PageDown, scrollbar, follow-the-end), `viewport.rs`
  gone; history pages in with the view held; the gap under the prompt box gone (a long status fact had pushed
  the box and footer off screen), the prompt bar always on, footer hints fit by rank, the `/` menu's
  descriptions in one column. Wheel tick 1.7 ms at 1,200 rows (release); the user's longest session is 2,435
  rows. 959/959 on `main`, lint clean, nix builds. Real run as `tui-s5b@jupiter` (revoked). Small things open
  in the brief (80-column place fact cut, menu rows 2 cells short, footer counts chars not width).
- 2026-12-06 02:52 Stage 6 landed (9260af7, `briefs/done/tui-s6-rest.md`): the review queue (`R`: tabs, seen,
  back, done, decisions answered), notifications (`N`, opening a question or a queue item; opening a session
  sends `Opened` as the app does), `w` watch, the git view (`L`: log with lanes, paging, commit, diff, changes),
  usage and spend (`U`, and the sidebar's Context and Plan), a Hubs screen (`H`: pair, remove, reconnect).
  Settings skipped: quiet hours hold only Android posts. The app's queue, usage and git rules moved to
  `claude-transcript` (pure move). The inbox's Enter that did nothing once was the table not taking focus,
  fixed. 1037/1037 on `main`, lint clean, nix builds (`git` added to claude-tui's check inputs). Real run
  read-only on the real hub, actions on a temp hub, device revoked. Small look faults sent back to the worker.
- 2026-12-06 03:20 Look faults from 5b and 6 landed (345a901, `briefs/done/tui-s6-look.md`): the sidebar keeps the
  state and cuts the rest by rank, the usage screen's doubled machine and missing blank row (two blocks shared
  an `each` key), the queue names projects as the board does (the app and hub still use the hub's
  remote-based name), a second device's pair default names its folder, the Hubs table fits 80 columns, a
  branch tip draws `│╱●`, the footer keeps the place fact whole and measures display width. The `/` menu's
  edge was right already (test added). 1048/1048 on `main`, lint clean, nix builds. tuidom: duplicate `each`
  keys draw one item silently (filed). Overnight work done; stage 7 and stage 3's exit are the user's.
- 12-06 19:45 The user's first notes from running it (screenshots): context against the compact point,
  agents' column and done agents, tool runs and subagent messages to collapse, spinners and state dots, copy
  on select, the board into the session screen with usage and the queue, session info to the right, a vim
  prompt, the prompt's columns against the cards, the tree jumping on the Plan block. Stage 8 started with
  two workers; the queue-project-name decision answered: folder name everywhere (the hub's part is in
  `app-done-agents`).
- 12-06 20:45 Landed `app-done-agents` (43168c6): the app's top-level agents whose subtree has finished sit under
  one `N done` row, closed by default (checked on the Note20); the hub's `QueueProject.name` is the folder
  (a worktree counts as its repo) through a shared `claude_hub::protocol::project_name`, `id` unchanged; old
  items show the new name once the deployed hub posts a newer item in their project. Before it, e14cdf3 fixed
  a date-dependent usage test (its fixture transcripts fell out of the test's week). 1049/1049 on `main`, lint
  clean, the five nix packages build. The worker saw claude-hub's nix test phase fail three times under load
  (`tests/serve.rs`, `Connection reset by peer`, a different test each time); on `main` it built first time.
- 12-06 21:30 Landed `tui-s8-session` (7fc03e2, rebased onto 04b9b02): tuidom 2c0c79d with copy on select and
  a vim prompt (Enter sends in both modes, Esc in normal leaves the box); one screen of three columns
  (sessions, usage rows and the review teaser left; session info right, folding below 114 columns, `l`
  shows it); context against the compact point; agents with dots, spinners and one `N done` row, Context
  and Plan at fixed height; the snake spinner under the prompt; tool runs and subagent messages collapsed;
  text, prompt and footer on one column. A real-run fault fixed (2c93fdc): a failed agent still marked
  running drew green. Slip in the real run: `G Enter` opened the user's "Audio bug in running game" on
  jupiter, withdrawing its turn-end notifications; `R` moved the queue's last-opened time (queue item
  `tui-s8-slip`). Checks on `main`: lint only, the rest stopped at the user's word (Left open).
- 12-06 22:51 Stage 8's checks on `main` (fefa1cd): lint clean, workspace tests 1085/1085, the five nix
  packages build.
- 12-06 23:17 Stage 3's exit met: the user is switching to the TUI for good in place of Claude Code. Stage 7
  expected to close 12-07.
- 2026-12-08 16:15 Stage 7's first batch to a worker (`briefs/tui-s7-day.md`): row colours, a session's own busy state, machine tags (decision 9).
- 2026-12-08 16:55 Stage 7's first batch landed (`briefs/done/tui-s7-day.md`): rows coloured by kind, `agents working` as a session state with a grey spinner, machine tags (the name gets 19 of 21 cells). 1103 of 1104 on the rebased branch; the one failure, a hub stop under 1 s that took 1.9 s at load 40–60, passed alone. Open: `agents working` wraps in the 30-cell sidebar; `agents_ui` marks a main with idle turn and live agents with the warning dot the list uses for waiting on you.
- 20:27 (12-08) tuidom pin landed at 1331f6e (`briefs/done/tui-tuidom-pin.md`): the `/` menu (Tab, Ctrl-n/p,
  description match), the start screen's picker, growing table columns, coloured git lanes and paged log,
  tuidom's status bar, the agents column as a tree with the accent dot. Kept with reasons: the transcript's
  place-keeping and the session list as a List. The 9b5058a pin brought a race in tuidom's `resolve_check`
  (a stale derived after a write from another thread; the `/` menu flake, nix build failing about 1 in 2);
  fixed in tuidom 1331f6e from the investigator's patch. Lint clean, workspace 1133/1133, `nix build
  .#claude-tui` 3/3. Open for tuidom's session: a made folder isn't selected after a refresh, an empty-left
  status bar never hides hints, wrapping breaks at a no-break space, the picker doesn't expose open folders,
  and a second race (two threads reading one stale derived), all in the brief.
- 2026-12-09 01:50 Closed: the user calls it done; changes from use go to `polish`. tuidom's gaps, the two stopgaps' included, are in `~/repos/tuidom/briefs/claude-tui-gaps.md` (left uncommitted there for its session).
