# Brief: `tui` stage 5b, the transcript on tuidom's scrolling, and the session screen's look faults

Role: worker. Branch: `worktree-tui-s5b` from `main`. Files it may touch: `crates/claude-tui/`, the root
`Cargo.toml` and `Cargo.lock`, `nix/cargo-lock.nix`, and `docs/code.md`. Not `crates/claude-transcript/`,
`crates/claude-hub/` or `crates/claude-app/` without asking the lead. Not `plans/` or `STATUS.md`. Not
`~/repos/tuidom` itself, except adding entries to `~/repos/tuidom/.plans/ISSUES.md`.

## The symptom

The user ran stage 5 (`briefs/done/tui-s5-guide.md`) and sent screenshots, in `/tmp/tui-s5b-shots/`:

1. `1.png`: the `/` menu (`Suggestions`). The description column doesn't line up: each description starts at
   a different offset (`/install-workflow`'s is pushed far right, `/code-review`'s is indented further than
   `/dataviz`'s), and long descriptions run off the right edge instead of being cut with an ellipsis.
   `/claude-api`'s description wraps onto a second row.
2. `2.png`: an empty row between the prompt box and the status/hint line under it ("following ... enter
   send"). The user: "this gap also feels very weird."
3. `3.png`: the footer hints flow off screen (`esc lea` cut at the right edge). Hints must fit: drop the
   lower-priority ones, or shorten, when there isn't room.
4. The prompt box: the user wants its purple accent bar always shown, focused or not, and focus shown by the
   cursor alone. Stage 5 made the bar focus-aware; undo that for the main prompt box.
5. **The main one.** The transcript doesn't scroll with the mouse wheel. It is still stage 2's own
   `viewport.rs` (824 lines): it cuts a window of lines out of the rendered items by hand and draws only those,
   so it gets nothing of tuidom's scrolling (wheel routing, scrollbars, follow-the-end, keyboard scrolling,
   culling). The user: "that's exactly the kind of stuff you lose when you go off on your own component
   adventures."

## The rule for this stage

Where tuidom has a primitive for what the TUI does, the TUI uses it; it doesn't reimplement it. If tuidom lacks
something the TUI needs, file it in ISSUES.md and tell the lead (`SendMessage` to `main`) before building a
workaround. Stage 4's and 5's workarounds were each a reasonable call alone and together they produced a TUI
that behaves unlike tuidom; this stage doesn't add more.

## The evidence

- tuidom: `docs/scrolling.md` (following the end, wheel routing, keyboard scrolling, scrollbars, scrolling to
  content not laid out yet), `docs/virtualization.md` (variable-sized items, anchoring, `Virtualizer`),
  `virtual_list` in `tuidom-ui`, `LogView` (`tuidom-components/src/log_view/`) as an example of a following,
  virtualized view, `docs/look-and-feel.md` ("A transcript", "The prompt box", "Key hints and status lines").
- The TUI: `crates/claude-tui/src/viewport.rs` (what it keeps that must survive: anchoring so a history page
  paged in above doesn't move the view, following the bottom, `k` leaving following, paging history in on
  reaching the top, selection of an item and expanding tool lines), `session_ui.rs` (the pane, the `/` menu
  near line 1224, the prompt box, the footer), `render.rs` (items to lines).
- Stage 2's findings on the viewport and paging: `briefs/done/tui-s2-transcripts.md`.

## What a good answer looks like

- The transcript on tuidom's virtual list / scrolling: wheel scrolls it, it follows the bottom until the user
  scrolls up, history pages in at the top without the view jumping, item selection and tool-line expansion
  still work, and no lag on a long session (stage 2's exit: 800+ lines). `viewport.rs`'s hand-cut window gone;
  what pure logic remains (item selection, paging decisions) is kept only where tuidom has no equivalent.
- Every other hand-rolled scrolling or list drawing in the TUI checked for the same thing, with a line each in
  the findings: moved, or why not.
- Faults 1–4 fixed, each with a headless test where the harness can see it (alignment, no gap, hints within
  the width at 80 and 120 columns, the bar present when unfocused). If fault 1 is `Suggestions`' own layout,
  file it in ISSUES.md and tell the lead rather than drawing around it.
- Lint clean, workspace tests pass, the five nix packages build.
- A real run on jupiter with a separate device in a temp dir, revoked afterwards (not `tui@jupiter`, the user's,
  not their running claude-tui): a long transcript scrolled with the wheel (send the wheel through tmux, or
  say how it was checked), the `/` menu, the prompt box focused and not, the footer at a narrow width. Text
  captures before and after. Don't close the `claude-hub` tmux session or windows that aren't yours.

## Steps

Written 00:50 by the worker. Each step ends with lint clean and `nix develop -c cargo nextest run -p claude-tui`
passing; the step's own check is named. Headless look tests go in a new `crates/claude-tui/tests/look.rs`
(80 and 120 columns, a session with long slash commands).

1. **Look fixes that need no workaround.** Files: `session_ui.rs`, `slash_menu.rs`, `tests/look.rs`.
   - The gap under the prompt box is `main_column()`'s `gap: 1 0` between the box and the footer: put the
     box and the footer together so no blank row sits between them (the row between transcript and box
     stays).
   - The prompt box's bar always on: merge `accent_bar()` with `border_color: --ring` (what `TextArea`
     draws when focused) into the `TextArea`'s `style`, so the unfocused box shows the same bar.
   - A command's description in the `/` menu is its first line only (the hub sends multi-line ones).
   - Check: look tests: no blank row between the box's `▀` row and the footer; the `┃` beside the box's
     text with the transcript focused; the `/claude-api` row on one line.
2. **Footer hints that fit** (after the lead's word on ISSUES "`StatusBar` content runs past its edge").
   Files: `session_ui.rs`, `ui.rs` and the other screens' footers if they overflow at 80, `tests/look.rs`.
   Each hint gets a rank; the footer keeps the best-ranked hints whose total width fits the main column
   after the left facts, drawn in their usual order. Ranks: transcript `i message`, `s stop`, `? keys`,
   `esc board`, `tab pane`; tree `enter show`, `i message`, `? keys`, `esc board`, `tab pane`; box
   `enter send`, `esc leave`, `alt+enter new line`. The left facts give way first down to `following` /
   `line N/M` alone, cut with `…` past that, and the hints keep at least their first two. The left
   facts' room is what is left. Check: at 80 and 120 columns,
   every footer row's text ends inside the screen and holds only whole hints.
3. **The `/` menu that fits** (after the lead's word on ISSUES "`Suggestions` right-aligns long hints").
   Files: `slash_menu.rs`, `session_ui.rs`, `tests/look.rs`. Interim: every hint cut with `…` and padded
   to one width, the room the screen leaves after the widest label and the list's frame, so the
   right-aligned column starts at one place and ends inside the screen; the list's whole width is kept to
   the box's (its anchor's) width, so it isn't moved left over the sidebar. Check: at 80 and 120 columns the
   descriptions start in one column and no menu row passes the screen's edge.
4. **The transcript on tuidom's scrolling.** Files: `viewport.rs` (replaced by `transcript_pane.rs`),
   `session_ui.rs`, `lib.rs`, `tests/session.rs`, `tests/look.rs`.
   - Why not `virtual_list_measured`: it keys items and their measurements by index, so a history page put
     in front rebinds every item and jumps the view (ISSUES "`virtual_list_measured` can't take items added
     before its window"). The guide's transcript is a keyed `each` in a scroll container with
     `scroll_follow_end`, which is what this step builds. Probe (`examples/scroll_probe.rs`, not kept):
     one box per row, release, 160x45: 1 000 rows about 2 ms an append and 3 ms a wheel tick, 7 000 rows
     14 ms and 12 ms, 21 000 rows 60 ms and 90 ms.
   - The pane is the focusable transcript box itself made the scroll container: `overflow_y: Scroll`,
     `overflow_x: Clip`, `gap: 1 0`, `scroll_follow_end` bound to a `following` signal, a scrollbar
     (`WhenScrolling`, thin). It holds `each` over the entries keyed by `(id, version)`, where `version`
     changes when an entry's lines change (new text, width, expansion), so an unchanged item keeps its
     nodes. An item is a column of one-row boxes, one per pre-rendered line (`render::item_lines`, as now);
     its 2-cell selection gutter is one style binding per item (`┃` in `--primary` while the pane has
     focus, `--muted-foreground` when not, blank when unselected), not a span on every line.
   - `transcript_pane.rs` (pure) keeps from `viewport.rs` what tuidom has no equivalent for: entries and
     their lines per width, each entry's first row (`starts`, with the 1-row gap), the selection and its
     fallbacks, expansion, `at_start`, and the key moves as functions of `(offset, viewport height)`
     returning the new offset (`down`, `up`, `first`, `last`, `half_down`, `half_up`, `select_id`,
     `reveal_selected`, `toggle`). It also gives `anchor_at(offset) -> (id, rows into it)` and
     `offset_of(anchor)`. The hand-cut window (`visible`, `Pos`, `top_hint`) goes.
   - Session wiring: `feed` notes the anchor at the current offset before `set_items`, and when not
     following calls `doc.scroll_to` with the anchor's new offset (tuidom re-asks a clamped offset on the
     next layout). `on_scroll` on the pane: `following` = offset ≥ the model's last row minus the height
     (the model's, not the layout's, since a clamped anchor scroll reports the old end), the place fact's
     offset signal, and `ask_older(user = true)` when the offset is within a screen of the top. Keys: `j`
     /`k`/`g`/`G`/Enter/Space/Ctrl-d/Ctrl-u as now through the model, `k`, `g`, Ctrl-u and `select_id`
     setting `following` false, `G` true, `j`/Ctrl-d true when they reach the end; PageUp/PageDown/Home/End
     left to tuidom's keyboard scrolling (not `prevent_default`ed) except where they are bound now. The
     wheel is tuidom's.
   - Check: unit tests ported from `viewport.rs` for what stays; headless: the wheel over the pane scrolls
     it and leaves following, a new reply while scrolled up leaves the view alone and while at the end
     shows it, a history page arriving while scrolled up leaves the same line at the top, `k` then a new
     reply doesn't move the view, Enter on a tool line expands it, the inbox's question opens selected
     and on screen; and a timing test: 800+ lines fill and a wheel tick in under the bar stage 2 set.
5. **The rest of the TUI checked for hand-rolled scrolling or list drawing.** Files: whatever a finding
   moves; else none. A line each in the findings: the start screen's tail lines, the answer modal, the
   `size` signals in inbox, projects and start. Check: the line each.
6. **Notes and final checks.** `docs/code.md`; lint, `cargo nextest run --workspace` three times, the five
   nix packages; the real run on jupiter (step list in "What a good answer looks like").

Who builds: steps 1–5 write code, so a `coder` builds them, one step at a time, in its own worktree; the
worker reviews each diff and check, files tuidom's gaps, does the runs (6) and keeps the notes.

## Findings

- 00:30 Start. Branch `worktree-tui-s5b` at 4a79971; tuidom local `main` is the pin, 9794e12.
- 00:45 All four look faults reproduced headless (`tests/look.rs` probe, 80 and 120 columns):
  - The `/` menu: `ListBody` right-aligns each hint to the widest (`popup_list/mod.rs` `aligned_right`,
    line 385) and has no width limit, so descriptions start at different columns and run off screen; a
    description with a newline draws two rows. `Suggestions`' own layout: filed.
  - The gap: `ui::main_column()`'s `gap: 1 0` puts a blank row between every child, the box and the footer
    included.
  - The hints: `StatusBar` neither shrinks nor drops; at 120 columns with the left fact `following · Older
    history unavailable (unknown_session)` the right side is cut at `alt+en`, at 80 it is off screen.
  - The bar: `TextArea` draws it only while focused (`field.rs` `frame_of`, the bar is `FieldLook::mark`).
- 00:48 Filed in `~/repos/tuidom/.plans/ISSUES.md`: `virtual_list_measured` can't take items added before
  its window; a scroll container doesn't keep its place when content above changes; `Suggestions`
  right-aligns long hints and has no width limit; `StatusBar` content runs past its edge; `TextArea`'s bar
  is only a focus mark. The probe timings are in step 4.
- 00:58 Lead's answer: all four approved. (1) keyed `each` plus the app-side anchor, kept small and in one
  place so it comes out cleanly when tuidom gets anchoring; record the wheel timings and a real long
  session's row count in the run. (2) the `/` menu interim built too (padding and cutting the hints is
  feeding the component). (3) and (4) as proposed. Coder started on step 1.
- 01:00 Step 5's survey, read at 0e606b1 (`each`, `on_size_change`, `one_line`, `Scroll`):
  - The board, inbox and project lists are `Table`s; the start screen's hub and root lists are `List`s,
    and the folder browser is a `FilePicker`. All of these scroll through tuidom.
  - The answer modal's body is a `Scrollable`. Kept.
  - The start screen's tail (`tail_lines`: up to six recent starts under a heading) is a short status block
    of `one_line` rows with no scrolling. Nothing to move.
  - The `size` signals in `inbox_ui`, `projects_ui` (two) and `start_ui` are set by `on_size_change` and
    never read: left over from stage 3's hand paging. They go in step 5.
  - The transcript's `rows`/`visible` window in `session_ui` is step 4.
- Before-run binary: `main`'s debug build at 0e606b1 (no code change yet) copied to
  `/tmp/tui-s5b-run/claude-tui-before`.
- 01:10 Step 1 done by the coder (afae3dd, cherry-picked from its dbf50fa). The box and the footer now
  share a wrapper with no gap. The bar is `accent_bar()` with `--ring` in the `TextArea`'s `style` and
  shows unfocused. Descriptions keep their first line only. 180/180 `claude-tui` tests pass (new:
  `tests/look.rs`, two tests at 80 and 120 columns, plus a unit test), and lint is clean. Seen in its
  captures:
  - At 120 columns the menu, wider than the box, is moved left onto the sidebar (rows start at column
    19).
  - At 80 columns the menu shows no descriptions at all.
  
  Step 3 therefore sizes the hints so the whole list is as wide as the box (the anchor), not the screen.
- 00:55-01:05 **Before run** (`/tmp/tui-s5b-run/claude-tui-before`, i.e. `main`).
  - Setup: device `tui-s5b` (`919a5f26`) paired into `/tmp/tui-s5b-run/hubs`, to be revoked after. Private
    tmux server `-L tui-s5b` at 160x45, `CLAUDE_TUI_LOG=/tmp/tui-s5b-run/before.log`. The user's
    `tui@jupiter` (`c99a1384`) and their TUI were left alone, and no shared-device setting was changed.
  - Session: the idle `tandem` session, read only. In the box only `/` was typed, then removed; nothing
    was sent.
  - The wheel, sent as SGR wheel-up (`send-keys -l $'\e[<64;80;10M'` ×5), changed nothing: the screen
    was identical and still `following`. Whether this way of sending the wheel works at all is confirmed by
    the after run.
  - `k`: `line 525/560`. `g` paged history in: `line 278/837`.
  - The `/` menu: right-aligned descriptions running off screen, with `/claude-api` on two rows.
  - At 80x30 the footer's hints are gone entirely.
  - Captures: `/tmp/tui-s5b-run/cap/before-{transcript,wheel,box,menu,80}.txt`. The log is empty, and the
    tmux server was stopped.
- 01:25 Step 2 done (c5ef94a, from the coder's cb1fdd6).
  - `footer.rs` (pure) has `fit_hints`, `fit_facts` and `fit_footer`. The session footer is one
    `StatusBar` fitted to the width its wrapper reports.
  - The cause of the cut-off hints in the user's screenshots: the session's main column had no
    `min_width: 0`, so the long older-history fact made it wider than its room (55 cells where there was
    36 at 80 columns), and the box and footer ran off screen. It now uses `session_column()`.
  - The other screens' footers fit at 80 columns. A test covers the board's footer; the inbox, projects
    and start footers were checked by hand.
  - Footer rows from the tests: at 80, `following  i message  s stop  ? keys` and `following  enter send
    esc leave`; at 120 all five hints show, and all three in the box.
  - 188/188 `claude-tui` tests on my branch.
- 01:40 Step 3 done (ed7da43, fast-forwarded).
  - `slash_menu::items_for(commands, query, box_width)` ranks with `Suggestions`' own
    `fuzzy::rank`, cuts each first-line description with `…`, keeps the origin tag, and pads every hint to
    one width so the list is the box's width. Measured with `unicode-width`. Below 8 cells there are no
    hints.
  - At 80 and 120 columns the descriptions start in one column, the list's left edge is the box's, and the
    long ones end in `…`. The rows end 2 cells short of the box's right edge (the frame is counted 2 cells
    wide), which I left as it is.
  - Found on the way: a hang in six menu tests came from reading `query` (which reads `menu.with`) inside
    `menu.with`, a nested read of one derived signal. The query is now read first.
  - 192/192.
- 02:05 Step 4 done (af08566 the model, 7426662 the wiring, fast-forwarded).
  - `transcript_pane.rs` (pure, 22 unit tests) replaces `viewport.rs` (deleted).
  - The transcript is the scroll container: a keyed `each` over `id:version`, one gutter style binding per
    item, `scroll_follow_end`, a `WhenScrolling` half-block bar. PageUp and PageDown are tuidom's.
  - The anchor is all in `Session::keep_place`, with the ISSUES reference.
  - `following` comes from on_scroll against the model's end.
  - Six headless tests in `look.rs`: wheel, a reply while scrolled up and at the end, `k` then a reply, a
    history page above keeping the top row, item heights against the model through a tool expanding, and
    timing. 200/200.
  - Timing, 300 replies (900 lines, 1 200 rows), 120 columns:
    - debug: open 1.42 s, worst wheel tick 13.2 ms;
    - release: open 173 ms, worst wheel tick 1.7 ms.
    
    The open's cost is node building and layout, about 3 ms an item in debug (`feed` itself is 9 ms).
  - Sent back: the coder made `k` at the end nudge the view up a row so the engine stops following, since
    `scroll_follow_end` wasn't bound to `following`. That is now being bound, and the nudge removed, along
    with step 5.
- 02:20 The follow-end fix and step 5 (d2b97b8, b58dd82, fast-forwarded).
  - `scroll_follow_end` is now bound to `following`, so `k` at the end stops following without moving the
    view. A new test covers it.
  - The four never-read `size` signals are gone.
  - 201/201 `claude-tui` tests pass.
- **Final checks (02:35, at ad7fc29):** lint clean. `cargo nextest run --workspace --no-fail-fast` passed
  955/955 three times. `nix build .#claude-tui .#claude-hub .#claude-notify .#claude-usage
  .#claude-workflow` built. Cargo files and `nix/cargo-lock.nix` are unchanged.
- 02:40-02:55 **After run** (the nix release build of ad7fc29). Same device and tmux setup as the before
  run, same `tandem` session; the log is `after.log`.
  - The wheel, sent the same way as before, now scrolls. Five ticks went from `following` to
    `line 519/560`.
  - Wheeling to the top paged history in while it scrolled: 560 to 846 rows (`Start of the
    conversation`). Captures 0.3 s and 4 s after the last tick show the same top rows (`after-top-a/b`).
    More wheel reached `line 1/846`.
  - `G` gave `following`. `k` at the end gave `line 810/846` with the view unmoved. PageUp gave
    `line 774/846`.
  - The box unfocused and focused shows the bar either way.
  - The `/` menu at 160 columns: descriptions in one column, cut with `…`, origin tags kept, and the list
    within the box. At 80 columns: the same, cut shorter.
  - The footers fit: at 80 the transcript footer is `line 1969/2160     i message  s stop`.
  - **The lead's question, a real long session's size:** the lead's `claude` session, fully paged in with
    `g` ×12, is 2 435 rows at 160 columns. That sits between the probe's 1 000 rows (3 ms a wheel tick) and
    7 000 rows (12 ms) on the release curve, well under a frame. No lag was seen.
  - Both logs are empty. Captures are in `/tmp/tui-s5b-run/cap/after-*.txt`.
  - Cleanup: the private tmux server was stopped, device `tui-s5b` (`919a5f26`) was revoked, and nothing
    is left running. No session received input; only `/` was typed in `tandem`'s box and then removed.
- **Open:**
  - At 80 columns with the box focused, the place fact is cut (`line 1969/21…`). The two kept hints leave
    it one cell short. Keeping the place whole and dropping to one hint would be better; it is small, and
    I left it.
  - The menu's rows end 2 cells short of the box's right edge.
  - `footer.rs` counts `chars()`, not display width; its facts and hints are ASCII so far.
  - Opening a long conversation builds every item's nodes: 173 ms for 300 items in release. The wheel stays
    cheap.
  - The anchor (`Session::keep_place`) and the menu and footer fitting are interim until tuidom's ISSUES
    entries are fixed.
  - The coder's worktree (`.claude/worktrees/agent-a7e734b640d44170d`) is locked by the running claude
    process and wasn't removed. Its branch is merged into mine.

