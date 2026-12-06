# Brief: `tui`, the small look faults left by stages 5b and 6

Role: worker. Branch: `worktree-tui-look` from `main`. Files it may touch: `crates/claude-tui/` and
`docs/code.md`. Not other crates, `plans/` or `STATUS.md`. Not `~/repos/tuidom` except ISSUES.md entries.

## The symptom

Each was found in a real run and left open in its brief (`briefs/done/tui-s5b-fixes.md`,
`briefs/done/tui-s6-rest.md`, their Findings and Still open):

1. The session sidebar's fact line is cut at its width, so the session's state can drop off. The state must
   always show; cut or drop the less important facts first.
2. The usage screen's account line names the machine twice.
3. No blank row before "Sessions by share" on the usage screen.
4. The queue names a project by its worktree folder while notifications say `claude`: use one name, the
   project's (as notifications do), unless the app does otherwise on purpose (check `claude-transcript`'s
   `queue.rs`, moved from the app, and say what it does).
5. The pair modal defaults the device name to the user's `tui@<host>`; a second device from the same machine
   needs a different default (or none), so the user doesn't pair a duplicate by accident.
6. The Hubs table's device column runs past the edge at 80 columns.
7. A git branch tip draws as `├─●`; it should read as a tip (as `git log --graph` or the app's graph draws it).
   The graph's colour waits on tuidom (cells are plain text); leave that.
8. At 80 columns with the prompt box focused, the transcript's place fact is cut (`line 1969/21…`): keep it
   whole and drop to one hint instead.
9. The `/` menu's rows end 2 cells short of the box's right edge.
10. `footer.rs` counts characters, not display width; use the display width (as tuidom measures text).

## What a good answer looks like

Each fixed with a headless test at 80 and 120 columns where the harness can see it (in `tests/look.rs` or
the area's test file), or a line in the findings why not. Lint clean, workspace tests pass, the five nix
packages build. No real run needed unless a fix can only be checked by eye; then a separate device in a temp
dir, revoked after, read-only on the real hub, not `tui@jupiter`, not the `claude-hub` tmux session's windows.
A worker may do this alone without a coder if it judges the steps small.

## Steps

Each step ends with its tests passing (`cargo nextest run -p claude-tui`) and lint clean, then a commit.

1. Items 10 and 8, `src/footer.rs`, `tests/look.rs`: measure facts and hints with `unicode-width` (as
   tuidom's layout does), cutting by cell; when the first fact doesn't fit beside the two best hints, keep
   one hint and the fact whole. Unit tests (a wide-glyph fact, the one-hint case) and a look test with the
   box focused at 80 and 120 columns: the place fact whole.
2. Item 1, `src/footer.rs` (a ranked fit), `src/session_ui.rs` (`head_facts_of` fitted to the sidebar's
   room), test in `tests/look.rs`: a long branch at 80 and 120 columns still shows the state.
3. Items 2 and 3, `src/usage_text.rs`, `src/usage_ui.rs`, `tests/usage.rs`: no `by <machine>` when it is
   the account line's own machine; the blank row before `Sessions by share` (check the cause first: the
   blocks' `each` key is `{block:?}`, so two `Gap`s share one key). Test at 80 and 120.
4. Item 4, `src/sessions.rs` or `src/queue_ui.rs`, `tests/queue.rs`: the queue's project named as the
   board and notifications name it (`board::project_name` over the item's path), after reading what
   `claude-transcript`'s `queue.rs` and the hub's `QueueProject::of` do. Test with a worktree path.
5. Items 5 and 6, `src/hubs.rs`, `src/hubs_ui.rs`, `src/main.rs`, `tests/hubs_screen.rs`: the default
   device name names the hubs dir when it isn't the default one; the Hubs table's columns fit 76 cells (80
   less the column's padding). Test at 80 and 120.
6. Item 7, `src/git_ui.rs` (`lane_text`), its unit tests and `tests/git.rs` if it shows there: a node whose
   line goes down-left into the next lane draws `╱` between them, not `├─●`.
7. Item 9, `src/slash_menu.rs`, maybe `src/session_ui.rs`, `tests/look.rs`: measure where the rows end
   against the box (text and highlight cells), then make the list's rows reach the box's right edge.
8. `docs/code.md` for what changed; final checks: lint, workspace tests three times, the five nix packages.

Built by me, without a coder: each step is a small change in one or two files, and the brief allows it.

## Findings

- 02:52 Start. Branch `worktree-tui-look` at 0d5038c; tuidom pin 9794e12. Worked alone (see Steps).
- Step 1 (5785517): `footer.rs` measures with `unicode-width` (tuidom's layout uses
  `UnicodeWidthStr::width`; tuidom exports no helper) and cuts by cell. `fit_footer` keeps only the best
  hint when the two best would cut the first fact. Look test `the_place_stays_whole_with_the_box_focused`:
  80 columns `line 2407/2429            enter send`, 120 `line 1057/1079 … enter send  alt+enter new line
  esc leave`. A four-digit place needs about 1 000 lines, which one page of short replies can't give (the
  page is ~150 items, long replies fold), so the test uses 90 replies of one 750-character line; it takes
  ~33 s in debug.
- Step 2 (749e146): `footer::fit_ranked` (the worst-ranked fact cut with `…`, or left out under 6 cells;
  the best only cut). The sidebar ranks state, watched, machine, project, branch, fitted to `TREE_WIDTH`
  (36). At 80 and 120: `worktree-a-very-lo… · testbox · idle`.
- Step 3 (750d949): the account line says `by <machine>` only when another machine read it (the app's
  `usage.js` always says it, but it has no machine heading). The missing blank row: the blocks' `each` was
  keyed `{block:?}`, so the second `Gap` had the first one's key and wasn't drawn; keyed `{i}:{block:?}`
  now. Checked by putting the old key back: the new test fails. tuidom doesn't warn on duplicate keys
  (filed in its ISSUES.md).
- Step 4 (bec8899): what `queue.rs` does: `view` takes each item's `project.name` from the hub, one per
  `project.id` across hubs (the newest). The hub's `QueueProject::of` names it by the remote's last part
  (`claude-stuff` for this repo) or, with no remote, the folder (a worktree's own `agent-…`). The app's
  `queue.js` shows that same `project_name`, so the app differs from its own notifications too; not on
  purpose as far as the code says. The TUI now names each item `board::project_name(None, path)` in
  `Sessions::queue_view`, as the board and notifications do. Open: the app and the hub still use the hub's
  name (outside this brief's files).
- Step 5, item 5 (c286ca5): `hubs::default_device_name(dir)`: `tui@<host>` for the default hubs dir,
  `tui@<host>:<folder>` for another (the dir's folder, or its parent's when it is called `hubs`:
  `/tmp/tui-s6-run/hubs` gives `tui@jupiter:tui-s6-run`). A second device on a machine always has its own
  dir (`lock_dir`), so the dir is what tells them apart. Used by the pair modal and `claude-tui pair`. Test
  `the_pair_modal_names_a_second_device_by_its_folder` at 80 and 120.
- Step 5, item 6 (f53b842): the table was 85 cells (14+30+22+10 and three 3-cell separators) in 76, plus
  the row bar's cell. `columns(width)`, from the table wrapper's `on_size_change`: machine 12, addresses
  22, device 8 (an id's 8 characters), the status the rest (25 at 80 columns, 65 at 120, at least 16).
  This feeds `Table` its widths; "`Table` columns can't grow" is filed already. At 80 and 120 the header
  ends `Device` and the row's device id is whole.
- Step 6, item 7 (9f79568): `lane_text` draws a commit's line into the lane just left of it as `╱`
  between them (`│╱●`), as `git log --graph` draws `|/`; as a corner it merged with that lane's `│` into
  `├─●`. Only that case: a reach of two lanes or more still draws `├─┼─●`, and lane shifts keep their
  corners (`●─╯`). The graph model (`claude-transcript`'s `git.rs`) is unchanged. Colour still waits on
  tuidom.
- Step 7, item 9 (fcb539c, a test only): measured by cell background at 80, 120 and 160 columns, the
  menu's rows (highlighted or not) are filled to the same column as the box's last cell (its `▀` row); the
  text stops one cell short, the list's right padding, which matches its 1-cell left lead
  (`Density::Comfortable`). Nothing is short of the box, so no change: the s5b note counted that padding
  and the lead (`FRAME`, 2). The test keeps it so.
- tuidom ISSUES.md: "A keyed `each` with two items under one key draws only one of them" (appended,
  uncommitted there).
- Step 8 (c401d69): `docs/code.md`.
- Final checks at a27d287 (`/tmp/tui-look/final.txt`): lint clean; workspace 1048/1048 three times (the
  one slow test is `the_place_stays_whole_with_the_box_focused`, ~33 s); the five nix packages build
  (claude-tui `/nix/store/nqbnnddj3f8k6v8davphm2zsfm5m7sim-claude-tui-0.1.0`). No real run: every fix is
  seen by the headless tests. Nothing left running.
