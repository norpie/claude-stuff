# Brief: `tui`, the session screen rebuilt around the user's first day's notes

Role: worker. Branch: `worktree-tui-s8` from `main`. Files it may touch: `crates/claude-tui/`, the tuidom pin
in the root `Cargo.toml` and `Cargo.lock`, `nix/claude-tui.nix` if the pin needs it, and `docs/code.md`. Not
other crates, `plans/` or `STATUS.md`. Not `~/repos/tuidom` except ISSUES.md entries for gaps you find.

## The symptom

The user's notes from running it (2026-12-06, with screenshots), all to be done:

1. **tuidom pin.** Move it from 9794e12 to tuidom `main` (2c0c79d or later, pushed). It now has copy on select
   and a vim mode for `TextArea`: read `~/repos/tuidom/docs/components.md#vim-mode`,
   `docs/focus-and-selection.md#copying-to-the-clipboard` and `docs/reactive-ui.md` (`.copy_on_select`).
   Turn on copy on select for the whole app, and `vim: true` on the prompt's `TextArea`, showing its mode
   (from `vim_mode`) where the prompt's facts are. Check that Enter still sends and the prompt's other keys
   (`/` menu, alt+enter) still work in both modes; say in the findings what changed.
2. **The board joins the session screen.** The board has too little on it to be a screen. One screen, three
   columns:
   - Left: every session grouped by project (what the board shows now), with state dots and spinners (item
     4); under it compact usage bars (the 5-hour and weekly limits, spend), always in sight; under that the
     queue as the app's board shows it: one item, and a line luring to the rest (`+5 more`) that opens the
     queue screen (`R`). Read `crates/claude-app/ui/queue.js` (`onBoard`) and `app.js` for what the app shows
     and copy its choices.
   - Middle: the transcript and the prompt.
   - Right: this session's info (context, plan, agents tree), moved from the left side.
   - Esc moves focus to the session list instead of leaving for a board. With no session open, the middle
     says what to do (the guide's empty state). On a narrow terminal the right column folds away first.
   Follow `~/repos/tuidom/docs/look-and-feel.md` for the layout, sidebars and focus.
3. **Context line.** With autocompact on, the limit that matters is the compact point: `142k of 317k · 45%`,
   with the model's window on a dim second line (`1M window`). Autocompact off: as now.
4. **Agents tree.**
   - Every finished agent goes into one row, `N done`, closed by default, opening with a click or Enter.
     Running and idle agents stay listed.
   - A coloured dot per agent for its state: green done, yellow waiting on a subagent; idle muted, failed or
     stopped red (use the theme's colours).
   - A busy agent gets tuidom's ordinary one-character braille spinner (the normal `Spinner` component).
   - The Plan block above it is always the same height (it is one line for the main agent and two, `own` and
     `with agents`, for a subagent), so clicking through the tree doesn't move the tree.
5. **Spinners.** tuidom-components' `SnakeSpinner` replaces the static `busy` under the prompt, and only
   there. The running tool call gets the braille `Spinner`.
6. **Tool calls collapse.** Each run of tool calls between two messages draws as one row with a breakdown per
   tool: `14 tool calls · Bash ×11 · Write ×2 · Read ×1`. A click or Enter opens it; inside, a click or Enter
   on one call opens that call. The run in progress stays open until a message follows it.
7. **Messages from subagents** (a subagent's message to its parent, arriving as a user turn) must read as
   theirs: a card like the user's, with the sender (`worker · TextArea vim mode`) and time in place of `You`.
   Closed by default to that header line; a click or Enter opens it.
8. **Alignment.** The prompt box's accent bar and text start left of the transcript cards' bar and text (the
   cards' `You` and `✓ Bash` start about two columns right of `Message the session`). Put them on the same
   columns, and the footer's place fact (`line 188/241`) too.

## What a good answer looks like

Each item with a headless test at 80 and 120 columns in the area's test file (`tests/look.rs`,
`tests/session.rs`, `tests/board.rs`, ...), or a line in the findings why not; mouse items tested with the
harness's clicks if it has them. Lint clean, workspace tests pass, the five nix packages build (claude-hub,
claude-notify, claude-tui, claude-usage, claude-workflow). Then one real run, by eye: a separate device in a
temp dir, revoked after, read-only on the real hub, not `tui@jupiter`, not the `claude-hub` tmux session's
windows. Screenshots of the real run into the findings' folder if you take them.

Anything tuidom lacks: an ISSUES.md entry in `~/repos/tuidom/.plans/` and a small stopgap in the TUI, named
in the findings. Don't build our own version of a component tuidom has.

## Steps

Branch: `worktree-agent-abc2bf7a32a9b625f` (the harness keeps this worker's git in its own worktree,
`.claude/worktrees/agent-abc2bf7a32a9b625f`; the `tui-s8` worktree the lead made is unused). Base 660a8e1.

Every step ends with: lint clean, `cargo nextest run -p claude-tui` passing, and the step's own new
headless tests at 80 and 120 columns (`Harness`, `h.click`/`h.click_text` for mouse items). Tests that
went through the old board are updated in the same step, not deleted: each keeps what it checked. Paths
below are under `crates/claude-tui/` unless rooted.

Shared design (all steps):
- **Columns.** `LEFT = 30` and `RIGHT = 34` cells, both padded `1 2` on `--card`; the middle is the old
  main column (transcript, prompt, footer). The right column shows only when the screen is at least
  `LEFT + RIGHT + 50` (114) wide. Narrower, it folds: `l` (or Right) from the transcript, or any way of
  focusing the agents, shows the right column in the left one's place and focuses it; Esc, `h` or Tab
  away from it shows the left one again. Tab order: session list, transcript, prompt, agents (when
  shown). `h`/`l` move a column left or right.
- **No board screen.** The home screen is the session screen; `ui.rs`'s `board_view` and screen kind 0
  go, and kind 2 becomes the home. The other screens (inbox, queue, notices, git, usage, hubs, projects,
  start) still replace the whole screen and Esc comes back to it. `Screens::close` no longer closes the
  open session. Palette "Back to the board" becomes "Session list" (focuses it).
- **Keys.** In the session list: j/k/g/G/Ctrl-d/u (its `ListKeys`), Enter opens the session (focus to
  the transcript) or folds a project heading, `i` inbox, `q` quits, `?`, `:`/Ctrl-p. From every pane of
  the home screen: `R`, `N`, `U`, `H`, `n`, `P` as the board had them, `L` git while a session is open.
  In the transcript and agents: the session keys as now (`i`/`p` message, `s`, `w`, `C`, `E`, `o`,
  Enter, Space...), but Esc, `q` and Backspace focus the session list instead of closing the session.
- **Stopgap for marks in rows** (tuidom lacks it; the ISSUES entry is the worker's): tuidom's `Tree` row
  is one label in one tone, so it can't hold a coloured dot or a `Spinner`. The session list and the
  agents are each a tuidom `List` whose `render` draws `indent, mark, label`, the mark a `Spinner` when
  busy and a `●` in a theme colour otherwise. No hand-made tree beyond that: indentation is spaces, and a
  fold is a row whose Enter or click flips a set.
- **State dots.** `--success` done; `--warning` waiting (an agent with a live child, the main
  conversation with live agents and no turn, a session waiting on the user); `--muted-foreground` idle;
  `--destructive` failed or stopped (ended with a status other than `completed`); a busy one gets the
  `Spinner`. Stale or away sessions: `○` muted.

1. **Pin, copy on select, vim prompt** (item 1). Files: root `Cargo.toml`, `Cargo.lock`,
   `nix/cargo-lock.nix` (the tuidom hash; the brief's `nix/claude-tui.nix` meant this file), `src/main.rs`,
   `src/ui.rs`, `src/session_ui.rs`, `src/prompt_ui.rs`, `tests/prompts.rs`, `tests/look.rs`. Pin the
   tuidom crates at 2c0c79d5ec23225c0fd80b13913f309e0fcff603. Copy on select: `doc.set_copy_on_select(true)`
   in `root_paged` (so the headless tests have it too) and `.copy_on_select(true)` on the `App` in
   `main.rs`. The prompt `TextArea` gets `vim: true` and a `vim_mode` signal kept in `PromptBox`; `i`/`p`
   and the palette's "Message the session" set it to `Insert` as they focus the box. The box's facts
   show the mode in words (`normal`, `insert`, `visual`, `visual line`), muted, after the agent. Tests:
   Enter sends from insert and from normal mode; alt+enter breaks a line in insert; the `/` menu opens
   and Enter completes in insert; Esc in insert goes to normal and stays in the box, Esc in normal leaves
   it; the mode word shows at 80 and 120. Check also `nix build .#claude-tui` with the new hash.
2. **Three columns, the board folded in** (item 2 without usage and the queue). Files: `src/ui.rs`,
   `src/session_ui.rs`, a new `src/side_ui.rs` (the left column: title, counts and hubs as the board's
   head had them, then the session list), `src/board.rs` (rows grouped by project), `src/lib.rs`, and the
   tests that went through the board (`tests/board.rs`, `session.rs`, `look.rs`, `prompts.rs`,
   `answers.rs`, `inbox.rs`, `notices.rs`, `queue.rs`, `git.rs`, `starts.rs`, `hubs_screen.rs`,
   `usage.rs`). The session list: a heading row per project (`▾ claude  3`; Enter or a click folds it to
   `▸`), then its sessions not ended, each `mark name` (name, else branch, else the session id's first 8),
   the machine muted after it when more than one hub is paired, the open session bold. The selection
   follows a session opened from elsewhere (inbox, notices, start). With no session open the middle is
   the guide's empty pane, centred and muted: `No session open` / `enter on a session opens it here`, or
   the board's `No hub paired` and `Nothing running` texts. The right column is the old sidebar (name,
   facts, Context, Plan, Agents tree), unchanged in this step. Tests: three columns at 120 and two at 80;
   `l` at 80 shows the agents in the list's place and Esc brings the list back; Esc from the transcript
   focuses the list and leaves the session open; Enter on a heading folds; a click on a session row opens
   it; the empty middle's text; R/N/U/H/n/P from the transcript.
3. **Usage and the queue in the left column** (the rest of item 2). Files: `src/side_ui.rs`,
   `src/usage_text.rs` (a short label per limit: `5h`, `Week`, the model's name for a scoped weekly, the
   label otherwise), `src/queue_ui.rs` if a helper fits there, `tests/usage.rs`, `tests/queue.rs`. Under
   the list, at the column's bottom: each shown account's limits one row each, the label in 5 cells, a
   tuidom `ProgressBar` (tone from the level), the percent; nothing when no hub has a reading. Under that,
   when the queue has unseen or open items: `To review` bold with the unseen count muted, the first unseen
   item (kind in its tone · project · age, then its title cut to the column), and `+N more` muted when
   there are more; a click on the item opens it (`Queue::show_item`), on `+N more` the queue (as `R`);
   with nothing unseen but open actions, `nothing waiting · N open`. Tests: the bars at 80 and 120 from
   the usage fixture, the teaser with one and with three items, both clicks.
4. **The right column: context, plan, agents** (items 3 and 4). Files: `src/session_ui.rs` (or a new
   `src/agents_ui.rs` for the list), `src/sessions.rs` (`TreeRow` gets what the dots need: status, failed,
   live children), `src/usage_text.rs`, `tests/session.rs` and unit tests. Context with `autocompact_at`:
   `142k of 317k · 45%` against the compact point and `1M window` muted under it (`kilo` grows an `M`
   form: `1M`, `1.5M`); without it, as now. Plan is always two rows: `x% own` / `y% with agents` for a
   conversation with agents, else the share and an empty row; Fable rides on the last row (`· Fable z%`).
   Context and Plan show for every conversation of a session that has figures for any, with `–` where
   this one has none, so the agents never move when the selection does. The agents: a `List` (the
   stopgap) of `main`, then the live agents in tree order indented by live depth, then one row `N done`
   when any finished (all depths), closed by default; Enter or a click opens it to list them under it,
   indented, each with its green or red dot. Enter on an agent shows its transcript as the tree did.
   Tests: the context words, a busy agent's braille frame, the dots' colours (`h.cell(..).fg`), `N done`
   closed then opened by Enter and by a click, the agents' rows not moving between `main` and an agent.
5. **Spinners** (item 5). Files: `src/session_ui.rs`, `src/transcript_pane.rs` (`Row` gets `spin_at:
   Option<usize>`, the cell of a running tool's glyph on its first line), `src/render.rs`,
   `tests/session.rs`, `tests/look.rs`. Under the prompt the facts read `main · <SnakeSpinner> · insert`
   while the conversation is busy and `main · idle · insert` otherwise (`ended` likewise); SnakeSpinner is
   used nowhere else. A running tool's first line draws a tuidom `Spinner` where `◌` was. Tests: the
   snake's track glyph `⬝` under a busy prompt and not under an idle one; a braille frame on a running
   tool's line, gone once it ends.
6. **Tool runs and subagent messages collapse** (items 6 and 7). Files: `src/transcript_pane.rs`,
   `src/render.rs`, `src/session_ui.rs` (clicks on items), unit tests there and `tests/session.rs`. A run
   is two or more `Item::Tool`s with nothing else between them; it is one entry, id `run:<first tool's
   id>`, drawn `▸ 14 tool calls · Bash ×11 · Write ×2 · Read ×1` (by count, then first seen; cut to the
   width), `▾` while open, and while open its calls follow as their own entries indented two more cells,
   each opening as a call does now. The last run, with no item after it, is open until the user closes
   it or an item follows; any other is closed until opened; the user's choice is kept by run id. A closed
   run with a running call draws the `Spinner` in its header. A selection on a call whose run closes
   moves to the run. A prompt from an agent (`from.kind == Agent`) is a card headed `worker · TextArea vim
   mode  19:40` (type · description, then the time); closed by default it is only that header row on the
   card's fill, open the whole card. Enter, Space or a click opens or closes runs, calls and these cards;
   a click on any item selects it. Tests (pure and headless): the breakdown text, the trailing run open
   and closing when a reply arrives, opening a run then a call in it by Enter and by click, the agent
   card closed and opened.
7. **Alignment** (item 8). Files: `src/session_ui.rs`, `src/render.rs` or `src/transcript_pane.rs`,
   `tests/look.rs`. Measured headless: the prompt's `┃` in the column of a selected card's bar, the
   placeholder's first letter in the column of `You`, the footer's first fact in that same column. Move
   the transcript's gutter or card indent rather than padding inside the `TextArea`; if the `TextArea`
   can't be lined up without padding it, stop and say so. Tests at 80 and 120 compare the columns.
8. **Notes and the whole check.** Files: `docs/code.md` (the TUI's entries). Workspace lint and nextest,
   the five nix builds.

Who builds: a `coder`, steps 1 to 8 in turn (seven write code); I review each diff and check, do the real
run after step 8, and write the tuidom ISSUES entries.

## Findings

- 19:55 tuidom gap filed in `~/repos/tuidom/.plans/ISSUES.md` ("A `Tree` row can't carry a status mark or a
  live spinner"); the stopgap is the `List`-with-`render` design in the Steps. Not committed in tuidom (this
  worker's git is confined to its own worktree); the lead commits it there if wanted.
- 19:55 Step 1 started with a coder.
- 20:20 Step 1 landed on the branch (619db5d pin, 51b7fb0 vim prompt and copy on select), reviewed. What
  changed in the prompt's keys: `i`/`p`/palette focus the box in insert mode; Tab or a click leaves it in
  normal (the area mounts there). Enter sends from both modes; alt+enter breaks a line in insert; the `/`
  menu shows only in insert (Enter completes); Esc in insert or visual goes back to normal and stays in the
  box, Esc in normal leaves it with the draft kept. The facts read `main · idle · insert`. Three tests
  needed one more Esc. Open: the footer hint still says `esc leave` in insert (step 2 fixes it).
- 20:20 The lead's request: `usage` `the_sidebar_shows_the_sessions_context_and_plan_share` failed on main
  from today's date (the spend fixture's rows fell before the test's week). Fixed in 62929c7: the test copies
  the transcripts with timestamps shifted by the same clock as the state. 6/6 usage tests pass.
- 21:05 Step 2 landed on the branch (ee06929): `side_ui.rs` left column (List stopgap, project headings
  fold, marks, machine when several hubs, open session bold), right column the old sidebar at >= 114
  columns and swapped into the left's place below that by `l`; no board screen, `Screens::close` keeps
  the session. Workspace 1061/1061 (coder's run). Notes: the engine's Tab didn't leave the right column,
  so `Session::key` moves it on; a swapped-in column mounts after the call, so focus is deferred to its
  `on_mount`; a percent width inside padding overflows, so the columns use `min_width: 0` instead
  (not yet checked against tuidom's docs, so not filed). The right column at 34 cuts long facts, fixed in
  step 4. `w` test opens a second session first: a notification for the session on screen is withdrawn
  at once (as the app does), and the session now stays on screen.
- 21:55 Step 3 landed on the branch (d8b9bc3): one row per limit (5-cell short label, 15-cell
  `ProgressBar`, percent), the review teaser (first unseen item, `+N more`, `nothing waiting · N open`),
  both pinned to the left column's bottom; clicks open the item or the queue. Workspace 1066/1066 (coder's
  run). The head's `N to review` now doubles the teaser's count; dropped in step 4.
- 22:40 Step 4 landed on the branch (e550c22): `agents_ui.rs` (List stopgap: main, live agents by live
  depth, one `▸ N done` row opening to the finished with green or red dots, a Spinner for busy,
  `--warning` for a live descendant), Context against the compact point with `1M window` under it, Plan
  always two rows, both kept for every conversation of a session that has figures (`–` where none) so the
  agents don't move; the right head wraps the cleared warning; `N to review` gone from the left head.
  Workspace 1073/1073 (coder's run). Choices: the left list's session row spins while any agent is busy
  (the board's state merges them); walking onto `N done` keeps the last agent shown.
- 23:20 Step 5 landed on the branch (24462e1): the box's facts read `main · <snake> · normal` while the
  shown conversation is busy (the word `busy` gone there), `main · idle · normal` otherwise; a running tool's
  `◌` is a `Spinner`. Workspace 1075/1075 (coder's run). A first version with two `if`s in the per-line
  `each` timed `look::the_place_stays_whole_with_the_box_focused` out at 120 s; the choice moved out of
  the per-line loop and it runs in about 35 s (to compare with the base in step 8).
- 23:55 Step 6 landed on the branch (93bfd57): runs of two or more tool calls are one entry
  (`▸ 3 tool calls · Bash ×2 · Read ×1`), open while trailing, their calls their own entries two cells in
  when open, the user's choice kept by run id, a Spinner in a closed run's header while a call runs; an
  agent's message is a card headed `worker · TextArea vim mode  01:00`, closed to that row; one `on_click`
  per item selects and toggles. Workspace 1082/1082 (coder's run); the slow look test 35 s, unchanged. A
  lone call stays a plain call. The run's entry holds a `Notice` item with the run id internally.
- 00:30 Step 7 landed on the branch (0bdb163). Measured before at 80 and 120: card bar 32, prompt bar 32,
  `You` 36, the placeholder 35, the footer's first fact 35 (one cell off at this point; the user's two
  were before stage 8's columns). `render::INDENT` 2 → 1 moves the transcript's text, runs, calls, the
  spinner cell and the agent cards with it; the `TextArea` is untouched. After: bars 32, texts 35. Test
  `look::the_prompt_box_lines_up_with_the_cards_above_it`. Workspace 1083/1083 (coder's run).
- 00:55 Step 8 (5d26730, docs/code.md) and the coder's whole check: lint clean, workspace nextest
  1083/1083, the five nix builds built. The coder's worktree `agent-a2072ccdb22e4b5e6` is locked by the
  agent process, so not removed by me; its tip is on this branch.
- 01:05 Real run on jupiter, captures in `/tmp/tui-s8-run/cap/`. Device `tui-s8` (8a77c7a6) paired into
  `/tmp/tui-s8-run/hubs` with the real hub and a temp hub (`claude-hub serve`, machine `s8temp`,
  127.0.0.1:47898); TUI in a private tmux server `-L tui-s8`. Real hub read only: the session list (four of
  the user's sessions, none opened), the usage bars (`Week 45%`, `Fable 21%`; the real snapshot has no
  5-hour limit), the teaser `nothing waiting · 1 open`, the queue screen by `R` and back. On the temp hub, a
  scratch session from a copy of the lead's transcript (6,992 rows, `/tmp/tui-s8-run/data/`) plus fake agent
  events: three columns at 120 (`02-session-120.txt`), context `142k of 317k · 45%` / `1M window`, Plan two
  rows, agents with spinners and dots, `▸ 2 done`; a real run collapsed to `▸ 6 tool calls · Bash ×4 ·
  hub: review ×2` (`03-scrolled.txt`); at 80 the right column folds and `l` swaps it in, Enter on `2 done`
  opens it, Esc brings the list back (`04`–`06`); `i` gives insert with `esc normal`, Esc gives normal with
  `esc leave` and the snake under a busy box (`07`, `08`). No error or warning in the TUI log.
- 01:05 Found in the run: an agent ended by an `agent_report` of `failed` while its listed status still
  said `running` showed a green dot; the rule only read the listed status for `failed`/`killed`. Fixed
  (2c93fdc): failed unless the listed status or the report says `completed`, unit-tested. claude-tui
  326/326, lint clean.
- Seen, not changed: in the 30-cell left column with two hubs paired, the machine after each name leaves
  about 13 cells for the name (`Democracycra… jupiter`). Mouse clicks and copy on select weren't tried live
  (tmux can't send clicks); the headless tests click.
- 01:15 The five nix builds at 2c93fdc built (claude-hub, claude-notify, claude-tui with its checks,
  claude-usage, claude-workflow). The fix rechecked live with that binary: the `Plan` agent's report of
  `failed` now draws red (`10-recheck.txt`).
- 01:15 A slip on the real hub during that recheck: `G Enter` in the session list opened the list's last
  row, one of the user's jupiter sessions (`Audio bug in running game`), not the scratch one. That sent
  `Opened` for it, which withdraws the session's standing turn-end and notify notifications on every device
  (questions and review items stay; the hub doesn't log what it withdrew). Earlier, `R` sent `QueueOpened`,
  which moves the real queue's last-opened time. Nothing marked, answered, sent or closed.
- Cleanup: tmux server `-L tui-s8` killed; temp hub (pid 2285131) stopped; device `tui-s8` revoked on the
  real hub (`claude-hub clients`: phone, `tui@jupiter`, `tui@mars`); the credentials, the temp hub's state
  and the transcript copy in `/tmp/tui-s8-run` deleted (captures and the nix result links kept); `ps`
  shows nothing from `/tmp/tui-s8-run` or this worktree.
