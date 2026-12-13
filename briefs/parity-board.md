# Brief: board and agents in the TUI (`parity` stage 2)

Role: worker. Branch: `worktree-parity-board` from `main`. Files it may touch: `crates/claude-tui/src/board.rs`,
`side_ui.rs`, `agents_ui.rs`, `running_ui.rs`, `inbox_ui.rs`, `usage_text.rs`, `sessions.rs`, `toasts.rs`,
`notices_ui.rs`, and `crates/claude-tui/tests/`. Running at the same time: stage 3 (`session_ui.rs`, `render.rs`,
`transcript_pane.rs`, `answer.rs`, `prompt_ui.rs`) and stage 4 (`queue_ui.rs`, `start_ui.rs`, `projects_ui.rs`,
`git_ui.rs`, `requests.rs`); don't touch those. `ui.rs` is shared: small wiring lines only, and say so in your
brief. Anything else in another stage's file: message the lead first.

## Where it stands

Done (14:18): steps 1–6 built by a coder and reviewed, rebased onto main after stages 3 and 4 landed;
workspace tests 1303/1303 before the last hub-line fix, claude-tui 446/446 after it, lint clean. Items 5–14,
25, 29 and 38 show in the TUI, with the choices for the 30-cell column under Findings. The unreachable-hub
flake was the left column's hub line wrapping a long reconnect error (fixed in step 6). Not checked by eye
against a live hub; the integration tests render against a temp hub. Left open: an away session has unit tests
only (the temp hub can't make one without ending it); start rows open nothing; per-agent figures show for the
selected node only; run times refresh on store changes, not every second.

Outside the file list, approved by the lead (12:45): in `session_ui.rs` only `figure_lines`, the Context group's
`Label` and `running_line`/the Running and Scheduled groups (stage 3 stays out of those); `queue_ui.rs`
`queue_opened` made `pub(crate)`; `ui.rs` wiring (focus listener, alert effect, palette entry). Whoever lands
second rebases.

## The symptom

`briefs/parity.md` items 5–14, 25, 29 and 38 (file:line on both sides there):

- Board: agents on a session row (5; `SessionRow.agents` computed, not drawn); ended and away sessions (6: can't
  be opened, no word for away); row content (7: branch beside a name, question count, times); order tiers (8:
  stale-hub sessions after reachable ones, as `app/src/hubs.rs:1704-1722`); starts on the board (9); inbox
  rows (10).
- Agents: per-agent figures (11: model, run time, output tokens, context and plan share; the lead's model and
  run time) where they fit; context colouring at 80% / 95% (12); the done group keeping nesting (13); full
  text of a running entry (14).
- Queue teaser: more than one item, first body line, "updated" (25); `QueueOpened` while the teaser shows (29,
  see `briefs/parity-screens.md`'s write-up).
- An alert when a notification arrives (38): a toast and/or a count in the sidebar; no terminal bell unless
  it is easy to turn off.

The column is 30 cells; where the app's content doesn't fit, choose what to show and write the choice down.

## What a good answer looks like

Each item does in the TUI what the app does (app side: `crates/claude-app/ui/app.js`, `agents.js`, `running.js`,
`queue.js`), in the TUI's style; an item that doesn't fit is written up with why. Tests cover each change. Lint
and tests pass; `workflow-land --check` before reporting.

## Steps

Paths are under `crates/claude-tui/`. The left column is 30 cells (26 inside); tuidom's `List` has one fixed
`row_height`, so a session's extra lines are extra entries, not a taller row. Times as `inbox_ui::age_text`
(`now`, `5m`, `3h`, `2d`).

1. **Board data.** Files: `src/board.rs`, `src/sessions.rs`.
   - `SessionRow` gains `questions: usize` (open questions), `last_ms: u64` (`ended.at_ms`, else
     `last_hello_ms`), `ended: bool`, `away: bool` (not ended, `!info.connected`). `AgentRow` gains
     `waiting: bool` (`info.status == "waiting"`).
   - `Board::rows()`: sessions neither ended nor away, in two tiers: those of connected hubs by `by_activity`,
     then those of unconnected hubs by `by_activity` (app `hubs.rs` `order_sessions`). New `Board::gone()`:
     the ended and away sessions, `last_ms` newest first. `ended_count` unchanged.
   - `group_rows` gathers each project's rows under its first appearance even when not adjacent (a project
     with a reachable session keeps its stale ones under the same heading, after its reachable ones).
   - `InboxRow` gains `branch: Option<String>`, `name: Option<String>`, `agent_description: String` (empty for
     main), `sending: bool` (`sent` is `Sent::Sending`), `stale: bool` (its hub not connected).
   - `Figures` gains `model: Option<String>`, `started_ms: Option<u64>`, `ended_ms: Option<u64>`,
     `output: Option<u64>`: an agent's `info.model`, `info.started_ms` (else `first_seen_ms`), `ended_ms`,
     `info.usage.output`; the lead's `info.model`, `first_seen_ms`, `ended.at_ms`, no output.
   - Unit tests: tiers, `gone` order, `group_rows` across tiers, the new fields. Fix tests that assumed away
     sessions in `rows`. Check: `cargo nextest run -p claude-tui` and lint pass.
2. **The left column.** Files: `src/side_ui.rs` (and the `Entry` users there).
   - New entries, in list order: `Entry::Start` rows first (this client's starts on every hub,
     `Sessions::starts`, not `on_board`, not `Lost`, sent under 10 min ago, 2 min when failed): `  ⠋ <folder>
     starting`, or a red `●` with `trust prompt` (reason `untrusted`), `no word yet` (`no_hello`), else
     `failed`; the word muted, after the folder name (last segment of `path`, else `root`). Enter does
     nothing (the start screen is stage 4's). Then the project groups as now; then, when `Board::gone()` has
     any, `Entry::GoneHeading { count, folded }` (`▸ Ended or away  N`, folded by default, its own
     `Signal<bool>`, key `EntryKey::Gone`) and, unfolded, a `Session` entry plus a detail line per gone row.
   - Under each live session row, `Entry::Detail` (muted, indented 4, cut to the room): the branch when the
     label is the name, and `N question(s)` in warning when any (a second span); none when both are empty.
     Gone rows' detail: `<project> · ended 5m ago` / `<project> · away 5m ago`. A stale live row's detail
     adds `unreachable` (the hub line has the time).
   - Under each live session row and its detail, `Entry::Agent` per live agent (at most 3, then a muted
     `    +N agents`): indent 4, mark (spinner busy, `◐` accent waiting, muted `●` else), `<type>  <desc>`
     cut. Enter on an agent line opens the session on that agent (`session.show(hub, sid, Some(id))`); on a
     detail line, the session.
   - Teaser (item 25): up to 3 unseen items, each `kind · project · age` (`sending…` when `pending`; `·
     updated` appended when `new_lines` is non-empty), the title, and the first body line muted when there
     is one; `+N more` for the rest. A click on an item opens it.
   - Counts (item 38): a `N notification(s)` fact (accent) on its own line when `Sessions::notices()` is
     non-empty. `pub fn teaser_shown(&self) -> bool` (the teaser has unseen items or open ones) for step 4.
   - Unit tests for `entries` (starts, detail, agents cap, gone section folded/unfolded), the start words,
     `teaser_of`. Check: unit tests and lint pass.
3. **Right column.** Files: `src/agents_ui.rs`, `src/usage_text.rs`, `src/running_ui.rs`, `src/session_ui.rs`
   (only `figure_lines`, the Context group's `Label`, `running_line` and the Running/Scheduled groups).
   - Done group (13, app `agents.js` `tree`): only top-level agents whose whole subtree has finished go into
     `N done`, with their subtrees nested; `N` counts them and their descendants. A finished agent with a
     live descendant stays in place (muted label, its done/failed mark); finished agents under a live
     parent stay under it.
   - `usage_text`: `context_level(&ContextInfo) -> Level` (with `autocompact_at`: over 95% `Critical`, over
     80% `Warning`; else `Normal`, the app's rule); `model_name(id)` (`opus`/`sonnet`/`haiku`/`fable` found in
     the id, else the id); `span(ms)` (`12s`, `3m 12s`, `1h 04m`); `run_line(model, started_ms, ended_ms,
     output, now_ms) -> String` (`opus · 3m 12s · 12k out`, missing parts left out, run time to `ended_ms`
     else now).
   - `session_ui::figure_lines` returns `(Vec<(String, LabelTone)>, Vec<String>)`: the run line first
     (muted, left out when empty), then the context lines, the first toned by `context_level` (Muted,
     Warning, Destructive). The Context group's `Label` takes the tone.
   - Running (14): `running_lines`/`scheduled_lines` take `full: bool`: full gives every entry, each line
     wrapped to `INNER` instead of cut. `pub fn heading(name, full, cut) -> String`: `Running ▸` when
     something is cut or hidden and not full, `Running ▾` when full, plain otherwise. `Session` gets a
     `pub running_full: Signal<bool>` that a click on a group toggles.
   - Unit tests for each. Check: unit tests and lint pass.
4. **Inbox, alerts, `QueueOpened`.** Files: `src/inbox_ui.rs`, `src/notices_ui.rs`, `src/ui.rs` (wiring),
   `src/queue_ui.rs` (`queue_opened` to `pub(crate)` only).
   - Inbox (10): columns Machine, Project, Branch, Session (name), Agent (`type desc`), Question
     (`header: text` plus ` (+N more)` when `questions > 1`), Age (`sending…` while sending). `row_tone`
     muted for stale rows.
   - Alert (38): pure `fresh(seen: &mut HashSet<(String, String)>, rows, since_ms) -> Vec<NoticeRow>` (rows not
     seen before with `at_ms >= since_ms`; every row gets recorded). `NoticesScreen::alert(toasts)`: an
     effect over the sessions' revision, `since_ms` the time it starts, toasting `<kind word> · <project>`
     with the title, skipping notices for the session open on screen. No bell. Wired in `ui.rs`.
   - `QueueOpened` (29): in `ui.rs`, when the session screen is the one showing (no other screen), the
     teaser is shown (`Side::teaser_shown`) and the terminal has focus (`doc.window_focused()`), call
     `queue.queue_opened(now)` (rate-limited there); on each change of those and on `doc.on_window_focus`.
   - Palette entry `Running tasks in full` toggling `session.running_full`.
   - Unit tests for `fresh` and the inbox cells. Check: unit tests and lint pass.
5. **Integration tests.** Files: `tests/` (`board.rs`, `session.rs`, `inbox.rs`, `notices.rs`, `queue.rs`,
   `running.rs`, `common/`). With the temp hub: an agent line under its session row, a question count, an
   away session under `Ended or away` opened by Enter, stale sessions after reachable ones, a start row, the
   inbox's new columns, the teaser's second item, a toast on a new notification, `QueueOpened` sent while the
   teaser shows, the done group's nesting, the run line, the full running text. Check: workspace tests and
   lint pass.

6. **Hub lines that keep their size.** Files: `src/side_ui.rs`, `tests/board.rs`. Pure `hub_lines(text) ->
   (String, String)` splits `ui::hub_text` at its first ` via ` or ` · `: `jupiter connected` / `127.0.0.1:…`,
   `mars unreachable since 14:04` / `<error>`; other texts are one line with an empty second line. The hub
   entry draws them as two rows with no wrap, each cut to the room after the tag with `…`, the second muted;
   an empty second row is left out. Unit tests for `hub_lines` and the cut. The two board tests stay at
   height 16 and wait for the error text to change before reading (as the probe did), so they cover the long
   error. Check: workspace tests and lint pass.

Builder: a `coder` builds steps 1–6 (code across several files); I review each diff and run the checks.

## Findings

- 12:59 Step 1 done (b584cbc): claude-tui tests 379/379, lint clean. Away means the session's own
  `info.connected` is false (a session of a down hub is stale, not away). Test helpers in `inbox_ui.rs` and
  `side_ui.rs` gained the new fields.
- 13:32 Step 2 done (7f2ed1f): claude-tui tests 389/389, lint clean. Choices for the 26 cells: up to 3 agent
  lines per session then `+N agent(s)`; the question count kept whole on a detail line, the text before it cut;
  the teaser shows 3 items (the app 5), each 3 lines (meta, title, first body line). `tests/queue.rs`'s teaser
  test now posts 5 items. The sessions count comes from `Board::rows()`. Start rows don't open anything (the
  start screen is stage 4's). Fixed in step 3: the teaser cuts the project name first so ` · updated` stays.
- 13:39 Teaser fix (c5ef998) and step 3 (81ed476): claude-tui tests 398/398, lint clean; no integration test
  changed. `session_ui.rs` diff stays inside the approved places (`running_groups` returns the two headings
  too). The run line (model, run time, output) sits at the top of the Context group for the selected node,
  since the tree's rows have no room; it shows only when the session has some figures. Run time refreshes on
  each store change, not every second. Context colouring needs `autocompact_at` (the app's rule). Step 4 also
  brings `span` to the app's form (`3m 5s`) and drops `0 out`.
- 13:43 Span fix (75bd770) and step 4 (ac61b2a): lint clean; the one failure, `tests/inbox.rs` wide-screen cut,
  came from the inbox's new columns (harness width 200 to 220). `ui.rs` got three short additions: the palette
  entry `Running tasks in full`, `notices.alert(toasts)`, and the `QueueOpened` effect (session screen showing,
  `Side::teaser_shown`, `doc.window_focused()`, re-run on `on_window_focus`). `queue_ui.rs`: `queue_opened` is
  `pub(crate)`. The alert skips notices for the open session even while another screen covers it. No bell.
- 14:03 Toast description (e03758b) and step 5 (53450cd): workspace 1273/1273 on the last run, lint clean.
  The temp hub can't make a session away without ending it, so the away path has unit tests only. `opening`
  again opens nodes nested under `N done` (skips only the `done` node). Window focus is driven through
  `h.runtime().simulate_window_blur/focus()`.
- 14:10 **The unreachable-hub flake** (lead's request; `tests/board.rs`
  `a_stopped_hub_shows_unreachable_while_the_other_stays_live`, also the new
  `sessions_of_an_unreachable_hub_come_after_the_reachable_ones`). The cause is the layout, and the board is
  fine: the hub's first error is "the hub closed the connection" (`claude-hub/src/client.rs:636`). About 1 s
  later, the first reconnect replaces it with the `race_connect` error (`:530`, "no address answered
  (127.0.0.1:…: connect: Connection refused (os error 111))"). The left column's hub line wraps to 5 rows, and
  at the harness's 16 rows the List shrinks and clips its last rows ("main"). A probe that waited for the
  second error failed every time; under load the screen is read after the retry. The lead's reading of
  "jupiter reconnecting" was the pairing connection's close, not a reconnect. Fix (step 6): the left column's
  hub entry is two fixed rows that don't wrap, so a long error can't take the board's room. The full error
  stays on the hubs screen (`H`).
- 14:18 Rebased onto main (19d3b0e). The conflicts were session_ui.rs's import line and the new tests at the end
  of `tests/queue.rs`; I kept both sides. Two of our tests needed main's start wording ("No word from the
  session yet") and the split hub line. Step 6 (2995e45, fbf1ba5): the hub entry is two rows, `mars
  unreachable` / `since 14:04 · <error cut>`, or `jupiter connected` / `<address>`. The time is never cut. The
  board tests wait for the long error before reading, at height 16. Workspace 1303/1303 after 2995e45;
  claude-tui 446/446 after fbf1ba5; lint clean.
