# Brief: `tui` stage 2, agent trees and transcripts

Role: worker. Branch: `worktree-tui-s2` from `main`. Files it may touch: `crates/claude-tui/`, `docs/code.md`
(the crate's entry), and `Cargo.toml`/`Cargo.lock` if it needs a dependency. Not `crates/claude-hub/` or
`crates/claude-app/` without asking the lead first (a shared helper moved out of `claude-app` is fine to
propose). Not `plans/` or `STATUS.md`: those are the lead's.

## The symptom

Stage 1 (`briefs/done/tui-s1-board.md`) built the board. Enter on it does nothing yet. At the end of this
stage:

- **The board's selection follows its row.** It is keyed by hub, session and agent id, so a line added above
  doesn't move it onto another row. This was seen live in stage 1.
- **Enter opens a session.** The session view shows its agent tree (the main conversation and every agent,
  with type, description, busy or idle, and ended ones marked) and the selected agent's transcript.
  - Moving in the tree switches the transcript.
  - The view stays live as the hub sends rows.
  - A key goes back to the board.
- **The transcript follows `plans/tui.md` decision 6.**
  - Prompts, replies and agent reports are shown in full, with markdown rendered (tuidom's `markdown_view`
    or similar).
  - Each tool call is one line (tool, target, ok or failed) that expands to show its input and output.
  - Thinking is hidden.
  - A question or permission check that's open shows in its place in the transcript. Answering it is stage
    3, so here it's only shown.
- **Long transcripts are virtualized.** Older history is paged in from the hub as the view scrolls up
  (`ClientMsg::History`). The view sticks to the bottom while new rows arrive, until the user scrolls up.
- **Vim keys** (`j`/`k`, `g`/`G`, Ctrl-d/Ctrl-u, Enter or Space to expand), with the keys in the `?` help and
  the palette.

## The evidence

- **The protocol:** `crates/claude-hub/src/protocol.rs`. The rows are `Row` and `Block`, including
  `Block::ToolResult`. Agents are `AgentInfo`. Live rows arrive as `Event`s on the stream the board already
  reads. `ClientMsg::History` is answered by `ServerMsg::History(HistoryPage)`. Questions are
  `OpenQuestion` and `Question`.
- **How the app does it:** `crates/claude-app/src/transcript.rs` folds rows and history into a view, and
  `crates/claude-app/ui/transcript.js` and `agents.js` draw it. Follow its rules for tool lines, merging
  tool results into their call, and agent reports. Read the tool-line format from it rather than inventing
  a new one.
- **`claude-hub watch`:** `crates/claude-hub/src/watch.rs` prints rows and history as text, and can be
  checked against the TUI's view.
- **Stage 1's code:** `crates/claude-tui/src/{board,hubs,ui}.rs`. Board writes go through
  `hubs::SharedBoard`, because tuidom's `Signal::update` drops writes from other threads; see the brief's
  findings and `~/repos/tuidom/.plans/ISSUES.md`. Any state written from the hub tasks must avoid
  `update` the same way.
- **tuidom:** `~/repos/tuidom`, pinned at 5fdc7e0. Read `docs/virtualization.md`, `docs/scrolling.md`,
  `docs/routing.md` (board and session as two screens) and the `markdown_view`, `code_view` and
  `log_view` components.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- The lint and full tests from `AGENTS.md` pass, over several full runs, since stage 1's tests were flaky
  under concurrency.
- Headless tests against temp hubs cover:
  - opening a session from the board;
  - the agent tree and switching agents;
  - a live row appearing;
  - a tool line expanding;
  - thinking hidden;
  - history paged in when scrolling up past the loaded rows;
  - the board selection staying on its session when a line is added above it.
- A real run on jupiter, using the existing `tui@jupiter` pairing, opening a long multi-agent session: the
  lead's own session is long. Record how it reads and scrolls, and anything that lags, in the findings.
- A short report of anything the protocol lacks for transcripts.

## Steps

Written 13:25 by the worker. The facts behind them are in "Findings".

1. **`claude-transcript`, moved out of `claude-app` (a refactor commit, no behaviour change; lead agreed
   13:20).** New crate `crates/claude-transcript` (lib, `edition.workspace`, `[lints] workspace = true`,
   deps from `[workspace.dependencies]`: `claude-hub` with `default-features = false`, `serde`,
   `serde_json`). It takes `claude-app/src/transcript.rs` whole (with its tests) except `markdown_html`,
   `claude-app/src/slash.rs` whole, and `CommandState` with its `From<CommandStatus>` from
   `claude-app/src/commands.rs`; as `claude_transcript::{transcript, slash, CommandState}` (pick the
   module layout; `transcript.rs`'s `crate::commands::CommandState` becomes the new crate's). `claude-app`
   depends on it, re-exports so its other files change only `use` lines (e.g. `pub use
   claude_transcript::{slash, transcript}` in `lib.rs`, `markdown_html` kept in `claude-app`, say in
   `hubs.rs` or a small `markdown.rs`), and keeps `pulldown-cmark`. Files: `Cargo.toml`, `Cargo.lock`,
   `crates/claude-transcript/**`, `crates/claude-app/src/{lib,transcript,slash,commands,hubs,board}.rs`,
   `docs/code.md` (both crates' entries). Check: the lint; `cargo nextest run -p claude-app -p
   claude-transcript` with the same test count as before the move (count them first); `nix build
   .#claude-hub .#claude-tui`; the Android cargo side if cheap (`cargo check -p claude-app --target
   aarch64-linux-android` inside `nix develop .#android` or whatever `nix/android-shell.nix` offers),
   else say unchecked.
2. **The sessions store.** `crates/claude-tui/src/sessions.rs`, pure (no tuidom, no tokio): every hub's
   sessions with what a transcript needs, folded from `client::Update`s the way `claude-app/src/board.rs`
   does (`HubBoard::apply`, `apply_event`, `apply_page`, `ask_older`, `take_asks`, `connection_lost`):
   per session `info`, `agents`, agent busy flags, `conversations: BTreeMap<Option<String>,
   Conversation>`, `open`, `settled`. `Update::Disconnected` calls `connection_lost`. Snapshot uses
   `Conversation::from_snapshot`. Queries: `tree(hub, session) -> Vec<TreeRow>` (the main conversation
   first, then every agent, ended ones too, nested by `parent_id` with a `depth`, children ordered by
   `started_ms` then `first_seen_ms`; each with `agent_id: Option<String>`, `agent_type`, `description`,
   `busy`, `ended`); `items(hub, session, agent) -> Option<Vec<Item>>` through
   `claude_transcript::transcript::items` (an empty `sent` map); `older(hub, session, agent) -> Older`;
   `head(hub, session)` (project, branch, machine, name, state word, as the board shows them);
   `ask_older(hub, session, agent) -> Option<OlderAsk>` with `OlderAsk::msg()` a `ClientMsg::History`
   with `limit` `PAGE_ROWS`. `SharedSessions` beside `SharedBoard` in `hubs.rs`: an `Arc<Mutex<Sessions>>`
   plus a `Signal<u64>` revision `set` after each change (never `update`, see stage 1's finding, and no
   clone of the store per write: transcripts are large). `hubs::connect` takes both, applies each update
   to both, and sends the store's `take_asks()` (retries after `unknown_row`) through the client's outbox;
   `Link` keeps working for the UI to send `History` asks. Files: `src/sessions.rs`, `src/hubs.rs`,
   `src/lib.rs`, `src/ui.rs` (only the `connect` call), `Cargo.toml` (`claude-transcript`). Check: unit
   tests: snapshot then row events build a conversation; agents nest in the tree with ended ones marked;
   a history page prepends; `unknown_row` produces a retry ask; a disconnect frees a pending ask;
   question opened/closed changes the item's state; the lint.
3. **Lines.** `crates/claude-tui/src/render.rs`, pure: an `Item` as styled lines at a width
   (`Vec<Vec<tuidom::spans::Span>>`), cut and wrapped with `unicode-width`, nothing lost (long words
   break). Markdown through `pulldown-cmark` (already a workspace dependency): headings bold (levels 1-2
   in `--primary`), paragraphs wrapped with bold, italic, struck and inline code (`--muted` background),
   code blocks on `--muted` wrapped hard, lists with `•` or numbers and a hanging indent, task boxes,
   quotes with `│ `, rules, tables as cells joined by ` │ `, links as underlined text, raw HTML as text.
   Per item, as the app draws them (`claude-app/ui/transcript.js` `builders`): a prompt is a header line
   (`You`, or the speaker: `lead` or the agent's type and description; `via` when set) and `HH:MM`,
   then its text, plain and wrapped, in `--primary`; a reply its markdown; a tool one line `<glyph>
   <name>  <target>  <state word>` (glyph `◌` running, `✓` ok, `✗` failed in `--destructive`; state
   word `running`, nothing, `failed`; the target cut to fit) that, expanded, adds `Input` and the input,
   `Output` and the output (`No result yet.`/`No output.`/`(empty)` as the app), and `Cut at 8,000
   characters` when truncated; an agent call `<type>  <description>  <state>` (running, background,
   failed, done) and its report as markdown; a report `<speaker> <glyph> <summary>` and its text as
   markdown; a question its header and question text and options, and its state (`open: answer in stage
   3` style wording is up to the coder; an open one in `--warning`); a notice and a slash line muted; a
   command as `Prompt from <by>` and its text with its state. Thinking never appears (the items leave it
   out). A blank line between items. Files: `src/render.rs`, `src/lib.rs`, `crates/claude-tui/Cargo.toml`
   (`pulldown-cmark`). Check: unit tests for wrapping (wide glyphs, long words), each markdown block,
   a tool line collapsed and expanded, a failed tool, a prompt from an agent; the lint.
4. **The transcript viewport.** `crates/claude-tui/src/viewport.rs`, pure: owns the scroll and
   selection over one conversation's items rendered at a width, with no scroll offsets in tuidom (its
   `u16` scroll offsets cap a list at 65,535 cells, and prepending history would shift a keyed-by-index
   `virtual_list`). State: the items' lines with a per-item cache (keyed by item id, reused while the
   item, width and expanded flag are equal), the expanded item ids, the selected item id, and the
   position: `Bottom` (follow) or an anchor `(item id, line within it)` for the top line. API:
   `set_items(Vec<Item>)`, `set_size(width, height)`, `visible() -> Vec<(line, selected)>` with a 2-cell
   gutter (`▌ ` on the selected item's lines), `j`/`k` (move the selection to the next/previous item,
   but first scroll a line at a time while the selected item runs past the view's edge),
   `g`/`G` (first item, top / last item and follow), `half_down`/`half_up` (scroll half the height and
   move the selection onto the view), `toggle()` (expand or fold the selected tool line; other kinds
   ignore it), `wants_older()` (the top is within one screen of the first line and the conversation
   isn't at its start). Rules: while `Bottom`, new items keep the last line on screen and the
   selection moves to the last item only if it was on the last item; any upward move leaves `Bottom`;
   reaching the last line again by moving down returns to `Bottom`; items prepended (a history page)
   leave the anchor's item on the same screen line; an anchor item that disappears falls back to the
   nearest line index. Files: `src/viewport.rs`, `src/lib.rs`. Check: unit tests for each rule, and a
   5,000-item conversation where `set_items` after one new item and `visible()` take under 5 ms in a
   release-free test (assert under 50 ms, print the time); the lint.
5. **The screens.** `src/ui.rs` routes between the board and a session (a `Screen` signal with `match`
   in the view; `tuidom-router` isn't needed for two screens). Board: the selection is a key `(hub_id,
   session_id, agent_id)`; its index is found among the lines each time, falling back to the old index
   clamped when its line is gone. Enter on a session line opens it with the main conversation; on an
   agent line, with that agent. Session screen (`src/session_ui.rs`): a head line (project, branch,
   machine, state, name), then a tree pane (about 40 cells) and the transcript pane, each pane's own
   lines drawn from `sessions` (tree rows) and the viewport (`visible()`), both as plain lists of
   `spans` text nodes over the pane height (no `virtual_list`); the pane sizes come from
   `on_size_change`. The viewport lives in a `Mutex` the view reads through a revision signal (as
   `SharedSessions`) and is fed `set_items` when the store's revision or the agent changes. Keys: Tab,
   `h`, `l` move focus between tree and transcript (the focused pane's title highlighted); in the tree
   `j`/`k`/`g`/`G` move and switch the transcript at once; in the transcript `j`/`k`/`g`/`G`,
   Ctrl-d/Ctrl-u, Enter or Space to expand; Esc, `q` or Backspace back to the board (`q` still quits on
   the board). When `wants_older()` and `older` is `More`, the screen asks the store and sends the ask
   through that hub's `Link.outbox`; a line `Loading older…`, `Start of the conversation` or `Older
   history unavailable (<reason>)` heads the transcript. `?` help and the palette list the session keys
   and gain `Back to the board`. The status bar's hints follow the screen. Files: `src/ui.rs`,
   `src/session_ui.rs`, `src/lib.rs`, `tests/session.rs`, `tests/board.rs`, `tests/common/mod.rs`.
   Check: headless tests against temp hubs (the brief's list): opening a session from the board; the
   tree and switching agents; a live row appearing; a tool line expanding; thinking hidden; history
   paged in when scrolling up past the loaded rows (the hub's history reads transcript files: point the
   session's `transcript_path` at a fixture file as `crates/claude-hub/tests` does); the board selection
   staying on its session when a line is added above it; the lint and full tests.
6. **Docs and the real run** (the worker). `docs/code.md` for the new files; several full workspace
   runs; a real run on jupiter as `tui@jupiter` opening the lead's long session, recorded in Findings.

Builder: steps 1-5 write code, so a `coder` builds them one at a time in one worktree; step 6 stays with
the worker.

## Findings

- 13:25 What the code has (read before the steps):
  - `claude-app` depends on `tauri`, so the TUI can't use its `transcript.rs` as a library; hence step 1.
    `items()` already leaves thinking out, merges results into their calls and pairs agent calls with
    agents. `HubBoard` in `claude-app/src/board.rs` (sessions, conversations, open and settled questions,
    history asks) stays in the app: it carries app-only state (commands, sent answers, serde views).
  - The protocol has no permission checks: no type or event for them in `protocol.rs`, the hub's
    server or the app. Only questions (`OpenQuestion`) can be shown open. For the protocol report.
  - tuidom's `virtual_list` keys items by index and scrolls with `u16` offsets (`virtual_ref.rs`
    `scroll_into_view`, `Document::scroll_to`), so a transcript longer than 65,535 rendered lines can't
    scroll to its end, and a page of history prepended would shift every index. `MarkdownView` is its
    own `Scrollable` and lays out its whole document. Hence the TUI's own viewport over rendered lines
    (step 4), with only the visible lines in the DOM.
  - Stage 1's `SharedBoard` clones the whole board on each write; that's fine for the board but not
    with transcripts in it, so they get their own store with a revision signal (step 2).
- 13:32 Step 1 done by the coder (d8100c5): `claude-transcript` holds `transcript`, `slash` and
  `CommandState`; `markdown_html` and its test stay in `claude-app/src/hubs.rs`. 139 tests in
  `-p claude-app -p claude-transcript` before and after (115 + 24 after). Lint clean, `nix build
  .#claude-hub .#claude-tui` built, and the Android `cargo check` of the lib passed.
- Step 2 done by the coder (712b63f): `sessions.rs` (`Sessions`, `OlderAsk`, `TreeRow`, `Head`),
  `SharedSessions`, and `connect` feeding both. 41 claude-tui tests pass (10 new). Notes from it:
  - The main conversation's tree row reads `main`, at depth 0. An agent whose parent isn't known sits at
    depth 1.
  - `Refused` frees pending asks too.
  - A question that closed before its `AskUserQuestion` call row was loaded doesn't show at all. This
    comes from `transcript::items`, which appends only open questions without a call row. It is the
    app's behaviour too, so it stays.
  - `state_of` and `finished` were copied from `board.rs` (to be made shared in step 3).
- Step 3 done by the coder (5163445 shares `state_of`/`finished`; 8b2b3f6 adds `render.rs`, with
  `item_lines(item, width, expanded, tz)` and `markdown_lines`). 60 claude-tui tests pass (19 new).
  - Items carry no blank lines; the viewport puts the gap between them, so the cache doesn't depend on
    an item's neighbours.
  - An open question reads "Open: answering from here comes later" in `--warning`.
  - Not covered: tool images, and `[Image: path]` chips in prompts, which show as text.
- Step 4 done by the coder (145202e, `viewport.rs`). 77 claude-tui tests pass (17 new). With 5,000 items,
  appending one and then `set_items` plus `visible()` took 5.6-6 ms in a debug build. Moving onto an
  item taller than the view shows its start when moving down and its end when moving up.
  `wants_older()` is `!at_start && top_line <= height`; `set_at_start` is fed from `Older::Start` in
  step 5. Its cache holds `Rc` lines, which makes `Viewport` `!Send`, so step 5 switches them to `Arc`
  (the view's closures must be `Send + Sync`).
- 13:58 Step 5's first `--test session` run hung for 9 min (the lead saw it). In the two stuck tests,
  `a_tool_line_expands_and_folds` and `older_history_is_paged_in_when_scrolling_up`, every thread sat
  in `futex_do_wait` with no CPU time, so they were deadlocked rather than slow. `gdb` can't attach
  (ptrace not permitted). The cause is in the code: `SharedSessions::change` (712b63f) sets the
  revision signal while it still holds the sessions mutex. The exact mechanism is unconfirmed.
  At first I took it for lock-order inversion against the UI thread, but the lead pointed out (14:08)
  that tuidom's `run_effect` releases the runtime lock before an effect's body runs. The likelier path
  is `schedule` (tuidom-ui `runtime/mod.rs` near line 330): an effect whose scope has no session, or
  any effect under `INLINE_FLUSH`, flushes inline on the writing thread. The hub task's `set` would then
  run a view effect on its own thread, and that effect's `sessions.read` relocks the mutex the task
  already holds. See `~/repos/tuidom/.plans/ISSUES.md`. The fix holds either way. Fix sent to the coder: release the mutex before touching any
  signal, and keep that rule in `session_ui.rs`. Also a nextest override for `claude-tui`
  (`slow-timeout` 30 s, `terminate-after = 4`), so a hang fails within 2 min.
- 14:02 The lead pointed out that stage 1's `SharedBoard::change` has the same pattern: it sets the
  board clone into the signal under the board mutex, and `connect` calls it from the UI thread at
  start. Sent to the coder as its own fix commit in step 5: the board stays in the mutex, and the signal
  carries a revision from an `AtomicU64`, set after the guard drops. Readers lock to read, so none can
  see an older board after a newer one. If it's cheap, a test that hangs under the old order.
- Step 5 done by the coder: f957d27 fixes the board, 851a7d4 adds the screens and fixes
  `SharedSessions`. `nextest -p claude-tui` passed 86 of 86 in each of 5 runs.
  - **The deadlock mechanism is confirmed as inline flush.** `tests/hubs.rs`
    `an_effect_reading_the_board_runs_inside_a_write_without_deadlock` uses one writer thread, with no
    concurrency, and an effect created outside any scope that reads the board through the mutex.
    Against the old `change`, which set the signal while holding the guard, it hung for the whole 20 s
    deadline; with the guard dropped first, it passes. The Harness variant (4 threads × 500 writes) did
    not hang against the old order, because effects in a Harness scope are queued rather than run
    inline. It is kept as a no-regression test.
  - Board selection is keyed by line, with the last index as the fallback. Enter opens the session or
    the agent. The session screen has a head line, a 40-cell tree pane and a transcript pane titled with
    `following` or `line N/M` and the older-history line. `.config/nextest.toml` adds the `claude-tui`
    timeout.
  - Its history test only shows a page loaded when the live rows are shorter than the pane, not paging
    triggered by scrolling up. A test that scrolls up through several screens went back to the coder.
- 287e488 (the coder): `history_is_asked_for_only_once_the_top_is_near` posts 122 live rows, several
  screens tall. At the bottom no page is asked for; Ctrl-u to the top brings in the fixture's first
  prompt and `Start of the conversation`, and the hub logged one request. 87/87 passed in 3 runs.
  The coder found that when the first kept rows aren't in the transcript file, the `unknown_row` retry
  steps back one row per request (over 100 round trips in its first attempt). That only happens when
  the live rows' uuids are missing from the file, which may not occur with real sessions; it goes
  in the protocol report.
- 14:03 **Real run on jupiter.** The lead agreed to a separate device, because `tui@jupiter` is in use by
  the user's own claude-tui. The hub rotates a device's token on each connect
  (`claude-hub/src/server/devices.rs`), so two clients on one credentials file break each other: the
  one that connects with the pending token kills the other's current token, and the other is refused
  on its next reconnect. The TUI doesn't guard against this yet; it should warn, or refuse a credentials
  file another running client holds. Paired as `tui-s2@jupiter` (03e5c71e) into `/tmp/tui-s2-run/hubs`,
  ran the debug build in a private tmux (`-L tui-s2`, 160x45), then revoked that device alone and
  deleted the dir.
  - The board showed 4 sessions with the lead's agents. Enter on the lead's session showed the tree (main,
    worker, coder ended) and the lead's transcript following live.
  - Scrolling up 30 half-pages on the lead's conversation paged in three pages (100, 100 and 95 rows,
    2-3 ms each at the hub, all in the same second) and reached `Start of the conversation`: 812 lines
    in all. `G` was back at the bottom with `following` within 10 ms (two polls of `capture-pane`).
    The process used no measurable CPU time (`ps` TIME 00:00:00 after the scrolling) and had 35 MB RSS.
  - Tab and `j` in the tree switched to the worker's own conversation, and its rows appeared live as this
    session worked. `g` went to the top, which asked for the one page (76 rows, the start). The page
    landed above, with the anchor item kept on its screen line (`line 69`), and `g` again showed the
    lead's first prompt to the worker. Enter on a Bash line expanded its input and output.
  - Esc returned to the board, and Enter on the worker's agent line reopened that agent.
  - **Faults seen:**
    - Report summaries showed `&amp;&amp;`, `2&gt;&amp;1`. Claude Code escapes a `<task-notification>`'s
      fields as XML (136 summaries in the lead's file), and `transcript::Notification::parse` didn't
      unescape them, so the app shows the same text. Fixed in `claude-transcript` (unescape the fields,
      with a test). This changes the app's text too.
    - A tree line filled the whole 40-cell pane and ran into the transcript gutter (`busy▌`); now cut
      2 cells short.
  - **Not faults, but noted:**
    - `k` on a long transcript moves the selection without leaving `following` while the selected item
      is still on screen, so new rows can push it off. Vim-like enough for now.
    - After Esc and reopening the same agent, the total went from 491 to 623 lines in a few seconds,
      which is more than this session's new rows explain. Not looked into.
    - The tree's `main` row reads `idle` while the head reads `busy` (the head counts busy agents).
- **Final checks** (on 6d4b9e7 plus notes): the lint is clean, and four full `cargo nextest run
  --workspace --no-fail-fast` runs each passed 841 of 841. `nix build .#claude-tui .#claude-hub`
  built, tests included.
- **What the protocol lacks for transcripts:**
  - Permission checks. There is no type or event for one, so only `AskUserQuestion` questions can show
    as open. Stage 3 needs them in the protocol.
  - A question that closed before its call row was loaded doesn't show at all, because only open
    questions are appended without a call row. Seeing it would need the settled question
    (`QuestionClosed` with its questions) or the call row from the hub.
  - Paging can't jump past rows the transcript file doesn't hold: each `unknown_row` costs a round
    trip. A `History` that took "the newest row before time T", or skipped unknown rows itself, would
    avoid the crawl.
  - Tool images and prompt `[Image: path]` chips aren't drawn (`ClientMsg::ToolImage` exists; a
    terminal would need sixel or kitty graphics, or a "saved to a file" action).
- **Open:**
  - The TUI doesn't guard against two clients on one credentials file.
  - The 491 → 623 line jump on reopening an agent wasn't explained.
  - `k` doesn't leave `following` while the selected item is still on screen.
  - The tree's `main` row shows the main turn's busy flag alone.
  - A history request has no timeout; a request out is freed only by a disconnect. The app gives up
    after 20 s.
