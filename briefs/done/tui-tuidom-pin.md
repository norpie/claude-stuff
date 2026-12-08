# Brief: move the tuidom pin to its fixes and replace the TUI's stopgaps with them

Role: worker. Branch: `worktree-tui-tuidom-pin` from `main`. Files it may touch: `Cargo.toml` (the three
tuidom pins), `Cargo.lock`, `flake.nix`/`nix/` only if the pin's hash needs it, `crates/claude-tui/`,
`docs/code.md` (the claude-tui part), this brief. Don't edit `~/repos/tuidom`: its own session works there.
Read its `.plans/ISSUES.md` and `docs/` for how each fix is meant to be used. A new gap found there goes
in this brief for the lead, not into tuidom.

## The symptom

`Cargo.toml` pins tuidom, tuidom-components and tuidom-ui at `2c0c79d`. tuidom's `main` (`9b5058a`, pushed)
is 94 commits on, and every issue the TUI filed (`~/repos/tuidom/.plans/ISSUES.md`) is fixed or documented.
The TUI still carries a stopgap for each (`plans/tui.md` Left open). What has to exist: the pin at
`9b5058a` (or tuidom's `origin/main` when you start, if newer) and each stopgap below replaced by the fix,
with the stopgap's code deleted.

| tuidom fix (ISSUES.md) | The TUI's stopgap today |
| --- | --- |
| `TreeNode::mark` (spans or spinner) | session list and agents are `List`s drawing their own marks (`side_ui.rs`, `agents_ui.rs`); move them to `Tree` if it fits |
| `SuggestionKeys`, `highlight`, `Hints::Descriptions`, width cut | the `/` menu lost Tab and Ctrl-n/p, pads and cuts its own descriptions (`slash_menu.rs`) |
| `FilePicker` `selected`, `FileEntry::detail`/`new`, `refresh`, `keep_root`; `loading…` fix | `N` and `s` act on the root; no detail; no refresh (`start_ui.rs`, `projects_ui.rs`) |
| `Column::grow()` | the board's name column fixed at 30 |
| `.key(\|i\| id)` on a virtual list | the transcript is a keyed `each` that builds every item on open (`transcript_pane.rs`) |
| `scroll_anchor: true` | `Session::keep_place` holds the view when history pages in |
| `StatusBar` `left_min` and `KeyHint` priority | `footer.rs` drops hints by rank itself |
| `TextArea` `bar: BarShown::Always` | the prompt's bar styled on through its `style` prop (`prompt_ui.rs`) |
| `Table` `cell_spans` | the git graph is one colour (`git_ui.rs`) |
| `on_reach_end` with `end_within` | the git log pages in when the selection nears the end |
| `derived` with `T: PartialEq`, equal recomputes stop | `memo::settled` holds each screen's value (`memo.rs`) |
| keyed `each` with a duplicate key: documented | check no list of ours can repeat a key |
| guide: a transcript with selectable items | check the transcript follows it |

Also from stage 7 (`plans/tui.md` log, 12-08), if the new pieces make it easy: `agents working` wraps in the
30-cell sidebar; `agents_ui` marks a main with an idle turn and live agents with the warning dot the list
uses for "waiting on you".

## The evidence

- `plans/tui.md` (Left open, decisions 8 and 10), `docs/code.md`'s claude-tui section, `briefs/done/tui-s5*`,
  `tui-s6*` for where each stopgap went in.
- tuidom's API changes may break the build at the new pin (`FileEntry` is `#[non_exhaustive]`, `TreeNode`
  is no longer `Eq`, `derived` needs `PartialEq`); fix those first.

## What was ruled out, and how

Nothing tried yet.

## What a good answer looks like

The pin moved; each row above done (stopgap deleted, the fix used) or written up here with why not; the
TUI's tests pass and new ones cover what changed in behaviour (Tab in the `/` menu, `N` on a selected
folder, the board's name growing, the git graph's colours, paging at the end). A live run against temp
hubs in a private tmux server with captures in the brief, as stage 7 did: never the user's hubs or sessions.
`nix build .#claude-tui` passes. Lint and the workspace tests pass.

## Steps

Written 17:55 by the worker. Each step's check: `nix develop -c cargo nextest run -p claude-tui` passes and
the lint (AGENTS.md) is clean, plus what the step names. tuidom's API for each fix: its doc comments
(`~/repos/tuidom/tuidom-components/src/<component>/mod.rs`) and `docs/scrolling.md`, `docs/virtualization.md`.
Each stopgap's code is deleted in the step that replaces it, with the comments that pointed at tuidom's
ISSUES. Commit per step (Conventional Commits, scope `tui`).

1. **Pin and build.** `Cargo.toml` (the three tuidom revs to `9b5058a5…`, full hash from
   `git -C ~/repos/tuidom rev-parse 9b5058a`), `Cargo.lock` (`cargo update -p tuidom -p tuidom-components
   -p tuidom-ui` only), `nix/cargo-lock.nix` (the five hashes: put a fake one, run
   `nix build .#claude-tui`, take the hash it reports, stop the build once it starts compiling), and the
   compile fixes in `crates/claude-tui/` and any other crate the pin breaks: `FileEntry::new` (then set
   `detail` on the value) for the struct literal, no `Eq` on types holding `TreeNode`, `PartialEq` for
   `derived` values. No behaviour change. Check: the build and tests as before.
2. **Derived instead of `memo::settled`.** `src/memo.rs` deleted; each `memo::settled(..)` (26, in
   `side_ui.rs`, `git_ui.rs`, `session_ui.rs` and others) becomes `derived(..)`; the docs line in the
   module that says why goes too. Check: the git log's existing test that the table keeps its scroll on a new
   page (`tests/git.rs`) and the side column tests pass unchanged.
3. **The `/` menu.** `src/slash_menu.rs`, the `Suggestions` in `src/session_ui.rs` (and its key handling
   there or in `prompt_ui.rs`). `Suggestions` gets `hints: Hints::Descriptions`, `max_width` the box's
   width, a `highlight` signal if the app needs it, and `keys: SuggestionKeys { up: [Up, Ctrl-p], down:
   [Down, Ctrl-n], choose: [Enter, Tab], dismiss: [Esc] }`. `items_for` stops padding and cutting: the hint
   is the description's first line and the origin, as now, unpadded (`cut`, the width logic and their tests
   go; keep `query_of`). Tab with the menu closed still moves to the next pane. Tests (headless, in
   `tests/prompts.rs` or wherever the menu's tests are): Tab with the menu open completes the highlighted
   command into the box; Ctrl-n then Enter completes the second; a word only in a command's description
   lists it; a 300-character description on an 80-column screen ends inside the screen.
4. **The start screen's picker.** `src/start_ui.rs` (and `src/projects_ui.rs` if it uses the picker).
   `FilePicker` gets `selected: Some(signal)`, `handle: Some(file_picker_ref())`, `keep_root: true`.
   `N` makes the folder inside the selected folder (the root when nothing is selected) and `s` opens the
   start form for the selected folder; after a folder is made, `handle.refresh(parent)` replaces the
   remount-by-counter and fresh source (delete those), and the new folder is selected. A folder's git
   branch goes in `FileEntry::detail`, not in `name`. The source's `outside the root` refusal goes (keep a
   plain error if the hub refuses). Tests: with a subfolder selected, `N` + a name makes `<sub>/<name>` on
   the hub and the picker shows it without losing the subfolder's open state; `s` on a selected subfolder
   opens the form for that path; a branch shows as detail and the entry's name is the bare folder name;
   Backspace at the root leaves the root.
5. **Tables and the git log.** `src/git_ui.rs`, `src/inbox_ui.rs`, `src/projects_ui.rs`, `src/hubs_ui.rs`.
   `Column::grow()` on each table's free-text column (git Subject and both Path columns, inbox Question,
   projects Path and the resume table's Name, hubs Addresses), its current width as the minimum. The git
   graph cells through `cell_spans`, each lane in its own colour (the lane palette the app or `claude-transcript`
   already has for lanes, or a small fixed palette of theme vars if none), ref labels in the Subject cell
   with the current branch in `--primary`. Paging: `on_reach_end` with `end_within` (a screen's worth of
   rows) asks the next page; delete the "selection near the end" rule in the refresh. Tests: on a 200-column
   screen the git Subject (and inbox Question) shows text the fixed width used to cut; two lanes' graph
   cells draw in two different foregrounds; scrolling the table to its end by PageDown or the wheel
   without moving the selection asks the second page (the fake hub sees `skip` = page size).
6. **Footer and prompt bar.** `src/footer.rs`, `src/session_ui.rs`, `src/prompt_ui.rs`. The footer's
   `StatusBar` gets the place facts as `left` with `left_min`, and every hint as a `KeyHint` with
   `priority` from the current ranks; `fit_footer` and its tests go (`fit_ranked` stays: the sidebar uses it).
   The `TextArea` gets `bar: BarShown::Always`; the `accent_bar()`/`--ring` merge in its style goes. Tests:
   the existing footer and look tests, adjusted only where they asserted `fit_footer`'s own cut; at 60
   columns the footer shows whole hints only and the place fact cut with `…`; the bar is drawn on the
   prompt's rows while the transcript has focus.
7. **Agents on `Tree`; marks.** `src/agents_ui.rs`, `src/session_ui.rs`, `src/ui.rs` (state word). The
   right column's agents become a `Tree`: `main` the root node, live agents nested under their nearest live
   parent, `N done` a node holding the finished ones (collapsed by default, Enter or Right opens it); marks
   as `TreeMark::Spinner` for a running turn, else `TreeMark::text("●", tone)`; ended agents
   `LabelTone::Muted`. Selection by node id (`main`, the agent id, `done`) instead of the index; Enter on an
   agent shows its conversation as now. Mark change from stage 7: a main with an idle turn and live agents,
   and an agent with a live child, get a `●` in `LabelTone::Accent`, not `Warning`; `Warning` stays for a
   session waiting on the user. The sidebar's `agents working` stays on one row at 30 cells (a no-break
   space in the word if tuidom's wrap keeps it whole, else another way that does; check by a test).
   The session list (`side_ui.rs`) stays a `List`: see Findings for why. Tests: the agents tree's marks and
   nesting (pure tests in `agents_ui.rs` adjusted to the node shape), Enter on `N done` opens it and on an
   agent opens its transcript (headless), the sidebar fact at 30 cells on one row. Also the two keyed
   `each`es that can repeat a key (Findings, "Keyed each audit"): `side_ui.rs` hub facts and
   `projects_ui.rs` notes, keyed with the hub id or the index as well.
8. **The transcript.** `src/session_ui.rs`, `src/transcript_pane.rs`. 8a: the transcript's scroll box gets
   `scroll_anchor(true)` and `keep_place`'s `Place::Keep` path goes (a selected or fresh place,
   `Place::At`, still scrolls). Check: the history-paging tests (`tests/session.rs`: the view holds when a
   page comes in) pass. 8b: the keyed `each` becomes a `virtual_list` with stride 1 over the pane's lines
   (each item's lines plus its blank gap row, so the pane model's row numbers stay the container's
   offsets), `.key(|i| "<item id>:<version>:<line>")`, the row built from `transcript_pane` (`locate`),
   with the selection gutter, the card fill, the spinner on a running tool's first line and clicks as
   `transcript_item` draws them now. With keys the list holds its place itself, so `scroll_anchor` from 8a
   goes. Tests: the session tests unchanged; a 5000-item transcript opens with fewer than 200 transcript
   rows mounted (count nodes under the pane); a history page in front leaves the top line on its row. If
   8b's line keys or offsets fight the pane model, stop at 8a and write it up.

After the coder: the worker audits keyed `each` keys for repeats and the transcript against tuidom's guide
(Findings), updates `docs/code.md`, runs the workspace lint and tests and `nix build .#claude-tui`, and
does the live run against temp hubs in a private tmux server.

Who builds: steps 1 to 8 write code in many files, so a `coder` builds them, one step at a time; the
worker reviews each diff, does the audits, docs, final checks and the live run.

## Findings

- 17:58 **The session list stays a `List`** (row 1 of the table). `Tree` would lose three things the list
  draws: the open session in bold (a node has a `tone`, no weight), the grey spinner for a session whose
  agents alone are working (`TreeMark::Spinner` is always `--primary`, with no tone), and the machine tag in
  its hub's colour after the name (`detail` is muted only; the tag could go into the mark's spans, ahead of
  the name, which changes the look decision 9 settled). Headings with their counts would fit. New tuidom
  gaps for the lead, not filed there: a tone for `TreeMark::Spinner`; a bold (or spans) label per node.
- 18:00 **Keyed `each` audit** (row 12), at 2c0c79d's code, 19 keyed `each`es in `src/`. Index keys, fixed
  hint keys (`key+label`), bar keys, figure lines by index and the transcript's `id:version` can't repeat
  (item ids are the hub's, unique in a conversation). Two can: `side_ui.rs` hub facts keyed by the hub's
  line text (`mars  connected`), the same for two hubs on one machine name in one state; and
  `projects_ui.rs` notes keyed by text (`Loading…  mars` for two hubs named alike). Fixed in step 7. The
  start screen's head lines are one per stage and differ in text.

- 18:05 **The transcript against tuidom's guide** (row 13; `~/repos/tuidom/docs/look-and-feel.md`, "A
  transcript", at 9b5058a). It follows it: a column on the base that follows its end, a blank row between
  items (`gap: 1 0`), the bar (`accent_bar()`, `--primary`) beside the selected item alone and
  `--muted-foreground` while the pane lacks focus (`session_ui.rs` `item_style`), the user's prompts set
  apart by the `--card` fill alone (`render.rs` `on_card`/`card_row`), no bar on them. One difference: a list
  that has lost focus also puts its muted bar over a `--muted` fill; the transcript's unfocused selection has
  the bar only. The guide's transcript paragraph doesn't ask for the fill, so it stays as it is.
- 18:02 Step 1 (de5267e, coder): pin at 9b5058a (tuidom's origin/main), lock updated for the three crates,
  nix hashes `sha256-GcYMNrCB…`. `derived` needing `PartialEq` broke the `derived(move || Some(this.clone()))`
  screen handles (about 35); they are `state(Some(..))` now, which suits a handle that never changes.
  `FileEntry::new` for the literal. claude-tui 331/331, lint clean. Two tests ran near 40 s on the first build
  (`git the_selection_stays_in_view_while_pages_come_in`, `look the_place_stays_whole_with_the_box_focused`);
  watched in later steps.
- 18:15 Step 2 (efee1db, coder): `memo.rs` gone, each `settled` a `derived` (`Side`'s `questions` and `empty`
  are `Derived` now), its code-map lines removed. 331/331, lint clean. The slow git test timed alone with
  `look` and `usage` at load average 350 (other repos' builds): 85 s against 6–9 s for every other test.
  Its time is the fixture, `long_repo(120)`, 240 `git` processes before the screen opens; the paging loop
  after it has its own 30 s limit and passed. Load, not the pin.
- 18:26 Step 3 (3fc32fb, 2e3b2b9, coder): `Suggestions` with `Hints::Descriptions`, `max_width` the box's
  width and `menu_keys` (Up/Ctrl-p, Down/Ctrl-n, Enter/Tab, Esc); `items_for` no longer pads or cuts. The
  query is now the text after `/`: description search sees hints, which have no `/`. Tests for Tab, Ctrl-n,
  Ctrl-p (the palette's key stays shut while the menu is open), a description word, a 300-character hint at
  80 columns, Tab with the menu closed. Two prompts tests failed once in a full run under load (the menu not
  shown within 30 s) and passed alone and in the next full run: watched.
- 18:26 Step 4 (640f10a, coder): the picker with `selected`, a `FilePickerRef` and `keep_root`; remount
  counter and `outside the root` gone; branch as detail; `N` refreshes the parent and selects the new folder.
  **Corrected**: the picker always has a row selected (its first on open; tuidom moves a selection it can't
  show to the first row), so `N` "inside the selected folder" could never make a folder at the root, the
  common case (a new project in `~/repos`). `FilePicker` doesn't expose which folders are open, so "inside
  when open" isn't possible either (a tuidom gap for the lead: `expanded` not exposed). Step 4b: `N` makes
  the folder beside the selected one, in its parent (the root for a top-level row), and the `New folder`
  modal names where (the path under the root, or the root's own name); `s` keeps starting in the selected
  folder.
- 18:34 Step 4b (46c7bd5, coder): `N` makes the folder beside the selection, the modal titled `New folder in
  <where>`; tests for a top-level row and a child of an open folder.
- 18:34 Step 5 (0ed105f, coder): `grow()` on git Subject and Paths, inbox Question, projects Path, resume Name,
  hubs Addresses; the graph by `cell_spans` (`lane_cells`, same text), refs as spans with the current branch
  bold `--primary`; paging by `on_reach_end`, `end_within` 30, the selection rule gone. Tests: the wheel alone
  reaching the end pages in (asserted on the screen: the fake hub doesn't record asks), wide Subject and
  Question, two lanes in two foregrounds. 339/339, 36.6 s quiet. To correct in the next round: the lane
  palette is `--primary`, `--success`, `--warning`, `--destructive`, `--ring`, muted, which gives lanes the
  guide's status meanings; the chart series `--chart-1`…`--chart-5` instead.
- 18:40 Lane fix (89d3c9b): the chart series. Step 6 (3994a1e, coder): the footer a `StatusBar` (`left_min`
  the first fact's width, `KeyHint` priorities from the ranks via `footer::with_priority`), `fit_footer` and
  its tests gone, `fit_ranked` kept; the prompt's `bar: BarShown::Always`, `prompt_bar()` gone. 334/334,
  36.2 s. **tuidom gap for the lead**: a `StatusBar` whose left side is empty never hides a hint (`fit` takes
  `least = min(left, left_min)` = 0), so the empty middle's `? keys` ran off at 80 columns; the TUI gives it
  a one-cell blank left with `left_min: 1`, commented.
- 18:45 Step 7 (0418764, coder): the agents a `Tree` (`main` root, live agents under the nearest live
  parent, a `done` node closed by default; ids `main`/agent id/`done`), marks by `TreeMark`, accent `●` for a
  main or agent waiting on its live agents, warning only for a session waiting on the user. Hub facts and
  project notes keyed `{index}:{text}`. `agents working` kept on one row by a zero-width joiner after the
  space (`state_word`, used only by the sidebar fact): tuidom's wrap breaks after any whitespace grapheme,
  U+00A0 included (`row_end` in its `text.rs`), a gap for the lead. Also new: Left on `main` folds every agent
  (tuidom's default). 337/337, 42.1 s.
- 18:53 **Step 8 dropped** (rows 5 and 6 of the table stay as they are: a keyed `each` and
  `Session::keep_place`). 8a, `scroll_anchor(true)` on the transcript with `Place::Keep` removed, failed
  `look a_history_page_arriving_above_keeps_the_top_row`: after `g` the view is at offset 0, and tuidom's
  anchor holds nothing at offset 0 by design (`~/repos/tuidom/docs/scrolling.md`, "At offset zero nothing is
  held"), so the page that arrives shows above and the row the user was on moves down by its height. The
  keyed virtual list of 8b has the same rule (`VirtualList::key` docs: "a list at offset zero holds
  nothing"). Offset 0 is the transcript's usual case for a page arriving: history is asked within a screen
  of the top, so `g`, or a wheel faster than the hub, gets there first. Holding offset 0 in the app beside
  tuidom's anchor double-moved the view (an attempt kept the old anchor for offset 0 only and landed at
  row 30 against the page's 12: the engine's anchor re-applied after the app's `scroll_to`). Not committed.
  **tuidom gap for the lead**: an anchor mode that holds at offset 0 too (a chat paging history in at the
  top wants it), for `scroll_anchor` and for `VirtualList::key`. Until then the transcript builds every
  item on open (fine to a few thousand rows, stage 5b's figures).
- 18:57 **Open: a rare slash-menu failure under load.** Seen four times in about 25 full `claude-tui` runs
  since step 3 (twice by the coder in steps 4 and 6, once in my `--stress-count 4` run: `prompts
  a_word_only_in_a_description_lists_the_command`, `the_menu_ranks_a_prefix_first_and_esc_closes_it`,
  `ctrl_n_then_enter_completes_the_second_command`), each a 30 s `wait_for` with the menu not showing the
  command. The coder's capture: the menu open over `/staging` showing `No matches`, so `Menu::Items` was
  there and ranked to nothing. Not reproduced since: 15 runs of `prompts` alone, 12 full runs
  (`--stress-count 4` then 8), and 6 runs of `prompts`+`session`+`look` at 96 test threads, all passed. One
  of the failing tests (`the_menu_ranks…`) predates this branch; whether it failed at the old pin is
  unknown. Hypotheses, untested: the menu items reaching `Suggestions` after its ranking ran and the new
  equal-skip in `derived` (f7e3ae9 on) leaving the ranking stale; or the commands answer arriving from a
  request asked before the test's `slash_commands` event landed. Next look: a probe logging `Suggestions`'
  `items` and `query` as its `order` recomputes, run under `--stress-count`.
- 19:06 Checks at 776b13e's code: workspace lint clean; workspace nextest 1124/1124 (45 s, one slow).
  `nix build .#claude-tui` **failed** in its check phase on the slash-menu flake: `prompts
  tab_completes_the_highlighted_command_while_the_menu_is_open` (`/tmp/tuipin/nix.txt`), the screen again
  the menu open over `/p` with `No matches` though `ping` and `pong` were sent. The hub's log in that
  failure: the client connected twice (the pairing connection, then the TUI's) and `history s1 before u1:
  unknown_session`; nothing else. So `Menu::Items` reached the screen (the menu only opens on items) and
  `Suggestions` ranked them to nothing and stayed so for 30 s. My reading: `Suggestions`' `order` derived
  kept a ranking from before its `items` arrived. Unproven; it needs a probe inside tuidom, which this brief
  can't edit. A second `nix build` runs to see how often it bites the package build.
- 19:06 Live run (debug build of 776b13e, then fae0ed3 for the footer): two temp hubs (`claude-hub serve`,
  `alpha` :47931 and `beta` :47932, `--config` files with roots `/tmp/tuipin/run/roots`, `tmux` and `claude`
  set to `/bin/false`, an empty usage dir, a private hub tmux socket), sessions posted through their mod
  sockets (`/tmp/tuipin/run/populate.sh`, from stage 7's), device `tuipin` paired into a temp dir, the TUI
  in tmux server `-L tuipin` at 120x36. No real hub, session or tmux server touched. Captures in
  `/tmp/tuipin/run/cap/`.
  - Agents tree (`01`): `▾ ● main` / `▾ ● coder  Step one` / `⠼ Explore  Find the cal` / `▸ 1 done`; main's
    and coder's `●` in `--primary` (162,119,255), not warning; the sidebar reads `claude · main · alpha ·`
    then `agents working` whole on the next row. The Explore label is clipped at the column's edge with no
    `…` (the tree clips; the old list cut with `…`).
  - `/` menu (`02`, `03`): `/deploy   Ships the build to staging`, the hints in one column, long ones cut
    with `…` inside the box's width; `staging` lists `/deploy`; `/`, Ctrl-n, Tab put `/review` in the box.
  - Footer: in the box after a Tab the footer read `line 1/…  enter send  alt+enter new line  esc normal`:
    `left_min` was the first fact's width, and `StatusBar`'s `…` took its last cell. Fixed (fae0ed3:
    `first_fact_width` adds the ellipsis's cell; `look at_60…` now asserts the first fact whole); live after:
    `following …  enter show  i message  esc list  ? keys`.
  - Start screen (`05`–`07`): `▸ claude/  main`, `▸ tandem/  dev` (branch as detail); Enter on `claude`
    opened the form there; with `tandem` open and `sub` selected, `N` titled `New folder in tandem` and made
    `tandem/made-live` on disk, shown under the still open `tandem`. **Not met**: the made folder isn't
    selected, the selection goes to the first row (`claude`). `FilePickerRef::refresh` keeps the old listing
    until the new one arrives and a selection naming no row then moves to the first row; only a folder still
    `Loading` holds a pending selection (`file_picker/mod.rs`, the effect after "The root's `loading…`").
    A tuidom gap for the lead: a selection written for an entry a refresh is about to bring. The write stays
    in `start_ui.rs` with a comment (c507c3e) so it works once tuidom holds it. The coder's test checks the
    folder is made and shown, not selected.
  - Git (`08`): the Subject column takes the width (to 120); lanes in `--chart-1`/`-2`/`-3` on unselected
    rows, the selected row in its own colours. The graph's shape for this repo (`side` forked from `main 3`
    drawn joining at `main 4`'s row, `●─┼─╯`) is `lane_text`'s, unchanged here.
  - Cleanup: tmux server `-L tuipin` killed, hubs stopped by PID (256030, 256031), hub state and the TUI's
    credentials deleted; `ps` shows nothing from the run; no warnings or errors in the TUI's or hubs' logs.
- 19:22 Fix after the live run (ae28cfc): agent labels cut to the tree's room with `…` again (the coder's
  step 7 had dropped the width; the tree clips without one). Unit test, claude-tui 338/338.

## Investigator's brief: the `/` menu's `Suggestions` flake (cause found: a tuidom race; fix waits on the pin)

**Symptom.** Tests that open the `/` menu fail now and then, and the nix package build fails on them: two of
three `nix build .#claude-tui` runs at this branch's code failed in the check phase (`/tmp/tuipin/nix.txt`:
`prompts tab_completes_the_highlighted_command_while_the_menu_is_open`; `/tmp/tuipin/nix2.txt`: `look
the_slash_menus_rows_reach_the_boxs_right_edge`), the third passed (`nix3.txt`). Under nextest it is rarer
(about 4 in 40 full `claude-tui` runs); under `cargo test`, where a test binary's tests share one process
and so one tuidom runtime, `--test prompts --test look` failed once in 9 runs (`/tmp/tuipin/ct-fail-ctrl-n.txt`)
and `--test prompts` once in 3. Two failure modes:

1. **The menu open with `No matches`** where its items must match, and staying so for 30 s. In `nix2.txt` the
   box holds just `/`: an empty query shows every item in `Suggestions`, so `Suggestions` held no items while
   `open` was true. The TUI opens the menu only when `Menu::Items` exists (`session_ui.rs`, `menu_open`), and
   `menu_items` is derived from the same `menu`.
2. **Enter not taken by the menu** (`ct-fail-ctrl-n.txt`, `ctrl_n_then_enter_completes_the_second_command`):
   the rows were shown (`Pongs` on screen), then Ctrl-n and Enter sent `/p` as a prompt. A probe effect in
   `session_ui.rs` (removed) printed the app's side right: `open=true items=2 menu=Items(2) query="p"`, then
   `Hidden` after the send. So the app gave `Suggestions` its items and it was open; Enter fell through to the
   `TextArea`, which `Suggestions` leaves it only when no row is highlighted (`suggestions/mod.rs`, `choose`).

**Evidence and where.** tuidom at 9b5058a: `tuidom-components/src/suggestions/mod.rs` (`order`, `shown`
and the `row` effect setting the first match), `tuidom-ui/src/runtime/computed.rs` (`ensure_fresh`) and
`runtime/mod.rs` (`mark_dirty`, `mark_subscribers_changed`, `resolve_check`). One reading of the runtime,
unproven: `ensure_fresh` marks a derived `Clean` before it computes, so a second thread reading it
meanwhile takes the old value as fresh; if that reader is itself a derived it stores a value from the old
input and is `Clean`, and `mark_subscribers_changed` leaves `Clean` subscribers alone ("it is the one
reading `id` right now, or it has read the new value already"), so it stays stale. That would give mode 1
(a stale `order`/`shown`) and possibly mode 2 (a stale `row`). The hub tasks write the store's revision
signal from Tokio worker threads; `cargo test` puts every test's runtime into one process, which fits the
nix check phase failing more often than nextest. Not shown: whether two threads really compute one derived
at once here.

**Ruled out.** Load alone: 15 runs of `prompts` and 6 runs of `prompts`+`session`+`look` at 96 threads
under nextest all passed. The app's inputs to `Suggestions` (probe above, mode 2). The commands arriving
late: in both captures the hub had the list before the menu opened (mode 1 shows `/`, mode 2 shows the rows).
**Not known**: whether it happens at the old pin (2c0c79d); the menu was on `Suggestions` there too, with
Enter only, and `the_menu_ranks_a_prefix_first_and_esc_closes_it` predates this branch and failed once.

**A good answer.** The mechanism, shown by a probe in tuidom (a test in `runtime/tests.rs` with two threads,
or logging in `Suggestions`' `order` under `cargo test -p claude-tui --test prompts` repeated), and a fix in
tuidom, or a TUI change that avoids it with the reason; then 3 of 3 `nix build .#claude-tui` passing. Repro
command: `for i in $(seq 1 15); do nix develop -c cargo test -p claude-tui --test prompts --test look >
/tmp/out.txt 2>&1 || break; done` (fails within about 10 iterations here).

### Investigator's findings

Investigator from 19:23, on branch `worktree-agent-a2f397b00799dc11d` reset to `b1dd503`. tuidom probes in
`/tmp/tuidom-probe` (a clone at 9b5058a), pointed at by an uncommitted `[patch]` in `Cargo.toml`; a copy
for unit tests in `/tmp/tuidom-unit`. Repro loops: `/tmp/flake-scripts/loop.sh` and `probe-loop.sh`,
outputs in `/tmp/flake-out/`.

- 19:29 **Reading at the new pin: a lost write in `resolve_check`** (hypothesis, under test). The old
  pin's runtime (2c0c79d, `computed.rs`) has a dirty bit only; 9b5058a's has `Clean`/`Check`/`Dirty`.
  `resolve_check(X)` refreshes X's sources in order, then takes the write lock and sets X `Clean`. A hub
  task's write on a Tokio worker that lands between the refresh of a source D and that lock runs
  `mark_dirty`: D goes `Dirty`, and D's subscribers are pushed as `Check`; X is `Check` already, so the
  walk stops there and queues nothing. Then `resolve_check` sets X `Clean`. X holds a value from before
  the write and nothing will move it: D's later recompute only moves `Check` subscribers to `Dirty`
  (`mark_subscribers_changed`), and with the equal-skip a D whose value doesn't change again never
  passes anything on. In the TUI, D is `menu` (reads `revision`, which the hub writes from its tasks),
  X is `menu_items` (or the `Suggestions` `items` prop effect), while `menu_open`, also under `menu`,
  is recomputed fresh: the menu open with no items, mode 1. The same lost write on the prop effect
  behind `submit_on_enter` or on `Suggestions`' `row` effect would give mode 2. This needs no second
  thread computing a derived, only a write from another thread, which the hub does all the time.
- 19:30 **The lost write reproduced in a tuidom unit test** (`/tmp/tuidom-unit`, `runtime/tests.rs`,
  `a_write_landing_while_a_check_settles_still_reaches_the_reader`). The TUI's shape in five nodes:
  `menu` (reads `revision`), `items` (reads `menu`, then a derived `later`), `open` (reads `menu`), an
  effect on each of `items` and `open`, in a session. A write dirties `later`; on the drain, `items`'
  check refreshes `menu` (clean), then `later`, whose compute writes `revision` from a spawned thread
  and joins it: the write lands exactly in the window. At 9b5058a it fails every time with `(items,
  open) = (false, true)`, the effects having seen `open` true and `items` stale, and `items.get()`
  afterwards still false: mode 1's shape.
- 19:31 **Fix in tuidom** (`/tmp/tuipin/tuidom-resolve-check.patch`, against 9b5058a): `resolve_check`
  checks, under the lock where it would set the node `Clean`, whether any source it refreshed has gone
  stale again (not `Clean`); if so it sets the node `Dirty`, so it recomputes or reruns and reads the
  source afresh. (A first version looped back over the sources instead; it passed too, but could spin
  on a derived whose compute writes a signal it reads.) With it the new test passes; tuidom's workspace
  tests 1996 passed, 0 failed (`cargo test --workspace` in `/tmp/tuidom-unit`); fmt and clippy
  (`-p tuidom-ui --all-targets -D warnings`) clean.
- 19:33 The Check state and the equal-skip came in with tuidom fd6f11e (`fix(ui): stop a derived's
  readers rerunning when its value is unchanged`, 12-08 16:44), between the two pins.
- 19:34 **The TUI fails the same way when the window is widened.** `/tmp/tuidom-widen` is the probe
  clone with three env switches in `resolve_check`: `TUIDOM_PROBE` prints a line when a node about to
  leave `Check` has a source that is stale again (the lost write, caught in the act), `TUIDOM_WIDEN`
  sleeps 200 µs just before the final lock (a wider window for the hub's writes to land in), and
  `TUIDOM_FIX` turns the fix on. Run from a second checkout of the branch, `/tmp/flake-widen`, with the
  `[patch]` pointing there. Arm A, widened, no fix: the first run failed four slash-menu tests in
  `prompts` (`ctrl_n_then_enter…`, `down_then_enter…`, `enter_completes_from_the_menu`,
  `the_slash_menu_filters…`), each in mode 2 (`/p` or `/pi` sent where the menu should have completed
  `/pong` or `/ping`), and 9 probe lines were printed, from those four tests' threads
  (`/tmp/flake-out/widenA-1.txt`; see 19:45: passing tests' lines were hidden). **Mode 2's likely chain** (read from the code; the probe
  names slot ids, not nodes): the `TextArea`'s `submit_on_enter` prop is kept by an effect reading
  `!menu_open`; it settles `Clean` over a `menu_open` the hub's write has just made stale, then
  `menu_open` turns true through `Suggestions`' own `open` prop effect, and `mark_subscribers_changed`
  passes the `Clean` effect by. The menu shows open (the `Suggestions` side is fresh) while the box
  still submits on Enter.
- 19:36 **Caught unwidened.** The detector alone (`TUIDOM_PROBE`, no widening, no fix) on this branch,
  `cargo test -p claude-tui --test prompts --test look` repeated: runs 1–11 passed with no probe line;
  run 12 failed `ctrl_n_then_enter_completes_the_second_command` in mode 1 (the menu open over `/p`
  with `No matches` for 30 s), and its one probe line came from that test's thread: a node left `Check`
  while its source was `Check` again (`/tmp/flake-out/probe-12.txt`). (The 0s for runs 1–11 are void:
  see 19:45.)
- 19:38 Arm B, widened with the fix on: 6 of 6 runs passed, with no probe line shown (void too, 19:45). A first run of
  the exact patch (`/tmp/tuidom-probe` now 9b5058a plus the patch) failed only
  `look a_long_transcript_fills_and_scrolls_quickly` (worst wheel tick 125 ms against its 100 ms) at
  load average 16 from four of my loops at once: load, not the race. Loops now run fewer at a time.
- 19:39 **The package's check phase with the patch: 5 of 5 passed.** The nix build's check runs
  `cargo test -j 24 --profile release --target x86_64-unknown-linux-gnu --offline -p claude-tui`
  (`cargoCheckHook flags` in `/tmp/tuipin/nix3.txt`): every test binary, each binary's tests in one
  process. The same command in `/tmp/flake-fix` (a checkout of this branch with the `[patch]` on
  `/tmp/tuidom-unit`, 9b5058a plus the patch) passed 5 runs of 5, about 17 s each. A real `nix build`
  can't take a `[patch]` to a path outside the source, so the package itself waits for the pin to move
  to a tuidom commit with the fix. Baseline at 9b5058a unpatched, same command, next.
- 19:42 Baseline, the same check-phase command at 9b5058a unpatched (this worktree, no `[patch]`):
  0 of 5 failed. Outside nix, at today's load (about 8), the check phase doesn't fail often enough
  for 5 runs to tell the patch from no patch; nix's two failures in three came at an unknown load
  (the worker saw 350 earlier in the day). The evidence that discriminates is the unit test, the
  probe in the failing run, and the widened runs.
- 19:45 **Taken back: the probe's counts for passing tests.** The probe printed with `eprintln!`, which
  libtest captures per test and shows only for a test that fails. So a passing test's probe lines never
  reached the output: the "no probe line" in natural runs 1–11 and in arm B, and "none from the 39 that
  passed" in arm A, measured nothing. What stands: a failing test printed the probe's signature each
  time (arm A, and the natural failure at run 12). A second alternating A/B round at 1 ms widening
  (19:44) showed the same: arm A failed 7 tests with 15 lines, arm B passed with none shown. The probe
  now writes to stderr directly, past the capture, and the A/B runs again.
- 19:50 **A/B with the probe uncaptured, 1 ms widening, alternating** (`/tmp/flake-scripts/ab-loop.sh`,
  `/tmp/flake-out/ab2-*`), `--test prompts --test look`, three rounds:

  | Round | Arm A (no fix) | Arm B (fix) |
  | --- | --- | --- |
  | 1 | failed 6 tests, 33 probe lines | passed, 34 probe lines |
  | 2 | failed 5 tests, 35 probe lines | passed, 42 probe lines |
  | 3 | failed 7 tests, 34 probe lines | passed, 33 probe lines |

  Both arms hit the window as often; without the fix the hits turn into failures every run, with it
  none do. Arm A's failures are the slash-menu tests (`ctrl_n…`, `ctrl_p…`, `down_then_enter…`,
  `enter_completes…`, `the_slash_menu_filters…`, `the_slash_menus_rows…`) and also
  `look the_place_stays_whole_with_the_box_focused` and `the_prompt_box_lines_up_with_the_cards_above_it`:
  the lost write isn't the menu's alone, any view two steps below an off-thread write can keep a stale
  value. That holds for the app too: `main.rs` runs on Tokio's multi-thread runtime, so the hub tasks
  write `revision` on other threads than the event task's.
- 19:51 **The old pin doesn't flake.** `main` (96b275e, tuidom 2c0c79d) in a detached checkout at
  `/tmp/flake-main`: the repro loop, `cargo test -p claude-tui --test prompts --test look`, passed 40
  runs of 40 (19:24–19:51, running beside my other loops, load 5–16). This branch at 9b5058a failed 1
  in 12 in the same period (19:36), the worker's 1 in 9 before. `main` lacks the Tab and Ctrl-n tests,
  but has the other slash-menu tests that failed here (`enter_completes…`, `down_then_enter…`,
  `the_slash_menu_filters…`, `the_menu_ranks…`, `look`'s two). With the mechanism absent from 2c0c79d's
  runtime, the cause is the new pin, not this branch's TUI code.
- 20:04 **`nix build .#claude-tui` with the patch: 3 of 3 passed; without it: 1 of 3 failed.** A real
  nix build can't reach a path outside its source, so in the throwaway checkout `/tmp/flake-fix` the
  patched tuidom was copied to `crates/zz-tuidom` (excluded from the workspace), the `[patch]` pointed
  there, `outputHashes` emptied (importCargoLock refuses a hash for a git dependency the lock no longer
  has) and all of it staged, never committed. Each build was forced fresh by a throwaway `probeRunId`
  attribute in `nix/claude-tui.nix`. Patched builds 1–3 (19:54–20:01) passed, the log showing tuidom
  compiled from `crates/zz-tuidom`. Unpatched, the branch's own code with only the run id added,
  built at the same time: builds 1 and 2 passed, build 3 failed
  `prompts down_then_enter_runs_the_second_command_and_the_box_keeps_the_keyboard` in mode 1 (the menu
  open over `/p` with `No matches`; `/tmp/flake-out/nixbase-3.txt`). With the worker's two failures in
  three, unpatched builds have failed 3 times in 6, patched 0 in 3.

**For the tuidom session, through the lead** (patch: `briefs/tui-tuidom-pin-resolve-check.patch`, against
9b5058a, two files). `resolve_check` (`tuidom-ui/src/runtime/mod.rs`) can lose a write made on another
thread, which the runtime supports (a spawned task's `set` marks the graph on its own thread and
defers the effects to the session's mailbox). The check refreshes a node's sources, then takes the
lock and sets the node `Clean`. A write landing between the two marks the source stale again; its
walk reaches the node, finds it `Check` already and stops, as `mark_dirty` does for any node already
stale; then the check sets it `Clean`. Nothing reaches it after that: the source's next recompute
moves only `Check` subscribers to `Dirty`, and while the source's value stays equal nothing is passed
on at all. Readers then see a stale value until something else dirties the node itself. Since
fd6f11e; 2c0c79d's dirty-bit runtime never set a node clean without running it. The patch checks the
sources under that last lock and sets the node `Dirty` instead when one is no longer `Clean`, so it
runs and reads the source afresh; the cost is one extra run in the race only. Its test,
`a_write_landing_while_a_check_settles_still_reaches_the_reader`, lands the write in the window by
having a compute that runs in the window join a thread that writes; it fails every time without the
fix. tuidom's workspace tests pass with it (1996). One race of the same family is left alone, as the TUI
doesn't reach it: two threads reading one stale derived at once. `ensure_fresh` marks it `Clean`
before computing, so the second thread takes the old value as fresh, and a derived reading it there
keeps that value (`mark_subscribers_changed` skips it as `Clean`). It needs deriveds read off the
event task.

**Where it stands** (20:05). The flake is tuidom's, from 9b5058a's `resolve_check`, and it isn't only a
test flake: the app's event task and its hub tasks run on different threads of Tokio's multi-thread
runtime, so a view can keep a stale value there too. Confidence is high: a deterministic tuidom test
shows the loss and the fix; widened, the TUI fails every run without the fix and never with it at the
same hit count; the probe's signature was printed by the natural failure; the old pin passed 40 of 40.
The weakest link is mode 2's exact chain, read from the code rather than traced. Next, for the lead:
pass the patch to the tuidom session; when it lands, move the three pins to that commit, update the
hash in `nix/cargo-lock.nix`, and run `nix build .#claude-tui` three times. A TUI-side stopgap was
weighed and not made: the hub's writes could go through a signal only one effect reads, which then
sets `revision` on the event task, but it covers only the writers routed that way (the board's, the
store's), and a write made inside an effect would no longer show to a read later in that effect. Until
the pin moves, this branch's package build fails about one time in two. Scratch left in `/tmp`:
`tuidom-probe` (9b5058a plus the patch), `tuidom-widen` (the switches), `tuidom-unit` (the patch and
its test, where tuidom's tests ran), the scripts in `flake-scripts/` and outputs in `flake-out/`.
