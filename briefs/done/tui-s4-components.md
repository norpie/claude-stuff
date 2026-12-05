# Brief: `tui` stage 4, components: rebuild the TUI's hand-drawn pieces on tuidom's components

Role: worker. Branch: `worktree-tui-s4` from `main`. Files it may touch: `crates/claude-tui/`, the root
`Cargo.toml` and `Cargo.lock`, `nix/cargo-lock.nix`, and `docs/code.md`. Not `crates/claude-transcript/`,
`crates/claude-hub/` or `crates/claude-app/` without asking the lead. Not `plans/` or `STATUS.md`, which are
the lead's. Not `~/repos/tuidom` itself, except adding entries to `~/repos/tuidom/.plans/ISSUES.md`.

## The symptom

The user: "why does it feel like the tui doesnt use the pre-existing components from the library?" It
doesn't. Stages 1 to 3 used only `CommandPalette`, `KeyHelp`, `StatusBar`, `KeyHint`, `TextArea` and
`virtual_list`. Everything else is styled text lines from pure functions, with one key dispatcher in the
view deciding what each key does. So focus and Tab don't move between pieces, there are no real dialogs,
and the TUI looks and behaves unlike tuidom's own components. Stage 1 set that pattern and later stages
copied it; no brief asked for components.

At the end of this stage, wherever tuidom has a component for a piece, the TUI uses it:

| The TUI's own code now | tuidom's component |
| --- | --- |
| y/n confirmations in `session_ui.rs` (`Confirm`, `confirm_text`) | `ConfirmDialog` / `Modal` |
| the answer form (`answer.rs` form state, its drawing in `session_ui.rs`) | `RadioGroup`, `Checkbox`, `TextInput` |
| the `/` menu (`slash_menu.rs`) | `PopupList` / `FilteredList`, tuidom's fuzzy ranking |
| folder browsing on the start screen (`start_ui.rs`) | `FilePicker` or `List` |
| model and agent choice on the start screen | `Select` / `Combobox` / `SegmentedControl` |
| the project list (`projects_ui.rs`) and the inbox (`inbox_ui.rs`) | `List` / `Table` / `FilteredList` |
| the board's rows (`board.rs`, `ui.rs`) | `Table` (or `List`) |
| the agent tree (`session_ui.rs`) | `Tree` |
| markdown and code in transcripts (`render.rs`) | `MarkdownView`, `CodeView` |
| failures drawn inline (start failed, answer refused, ...) | `Toast` |
| screen layout | `Split`, `Panel`, `Tabs` where they fit |

The table is the lead's reading of the file list, not a spec: check each against the component's API and
pick the fitting one. Keep the pure logic that isn't drawing (what an answer is, `claude_transcript` rules,
the stores and their mutex-plus-revision rule, the transcript viewport's paging and follow rules) where it
is; it's the drawing and per-piece key handling that move onto components.

## The evidence

- tuidom: `~/repos/tuidom`, components in `tuidom-components/src/` (exports in `lib.rs`), docs in `docs/`
  (including `docs/reactive-ui.md`, "Which thread runs what"). Its own examples and component tests show the
  intended use; read them before choosing.
- The TUI: `crates/claude-tui/src/` (about 10,000 lines), tests in `crates/claude-tui/tests/` (headless
  `Harness` against temp hubs: `board`, `hubs`, `session`, `answers`, `prompts`, `starts`, `lock`,
  `inline_flush`). `docs/code.md` maps the modules.
- Stage briefs: `briefs/done/tui-s1-board.md`, `tui-s2-transcripts.md`, `tui-s3-acting.md` (findings on
  key listeners, `prevent_default`, `edits_input()`, the inline-flush race on screen switches).
- Known gaps in tuidom: `fuzzy` ranking is `pub(crate)` (`tuidom-components/src/fuzzy.rs`); the dispose race
  (ISSUES.md entry 3).

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- Every row of the table moved onto a component, or a line in the findings saying why not (the component
  lacks X), with an ISSUES.md entry in tuidom for that gap. Work around a gap only where it would otherwise
  block a row, and say so.
- No behaviour lost: every key and flow from stage 3 still works. The existing headless tests stay; tests
  that only asserted on the old hand-drawn text may change their expectations, but each such change is
  listed in the findings. Add tests for focus moving between pieces where it now does.
- The lint and the full tests from `AGENTS.md` pass over three full runs; `nix build .#claude-tui` builds.
- A real run on jupiter with a separate device paired into a temp dir and revoked afterwards (not
  `tui@jupiter`, the user's): go through the board, a transcript, the inbox, a start in a scratch folder, an
  answer, the `/` menu, a confirmation. Screenshots of each screen (text captures from tmux are fine) in the
  findings, before and after, so the lead can show the user the difference.
- `CLAUDE_TUI_LOG` checked for tuidom warnings in the real run.
- Line counts before and after, per module.

## Steps

Written 16:00 by the worker. Agent id `a551b702dfeb9b1f2`, branch `worktree-tui-s4`. The component facts behind
these choices are in "Findings" (15:59). Every headless test waits with a deadline (as `tests/session.rs`
`wait_for`, 30 s). Each step lists the tests whose expectations it changes, and why, in "Findings". Toasts: the
headless clock is frozen, so a test that waits for a toast calls `h.advance(...)` (as tuidom's
`toast/tests.rs` does) before looking. Every step ends with the lint and `cargo nextest run -p claude-tui`.

1. **Groundwork: vim keys over components, toasts, the confirmations.**
   - `src/nav.rs` (new): `vim_move(code, modifiers, current, last, page) -> Option<usize>` for `j`/`k`/`g`/`G`
     and Ctrl-d/Ctrl-u (half a page); `scroll_row_into_view(doc, frame, index)`: the workaround for tuidom's
     `List`/`Table`/`Tree` not scrolling when the app writes `selected` (their scroll container is the frame's
     last child, rows one cell tall: scroll the least that shows the row, as `VirtualListRef::scroll_into_view`
     does); `within(doc, node, ancestor) -> bool`; `focus_in(doc, wrapper)` focusing the first focusable node
     under a wrapper box (depth first, `is_focusable`). Unit tests for `vim_move`.
   - `ui::root` adds `j`/`k` to the document's `FocusKeys` (`down`/`up`), so in forms and dialogs `j`/`k` move
     focus as the arrows do; lists keep them for their selection through `nav` (the root handler takes them
     first, with `prevent_default`).
   - Toasts: the root's view is wrapped in `Toaster`; a small component under it hands `use_toaster()` to a
     `Toasts` handle (`src/toasts.rs`: `Signal<Option<ToasterHandle>>`, `fail(title, description)` in
     `Tone::Destructive`, `info(title)`), passed to `Session`, `PromptBox`, `Starter` and `Projects` in place of
     the failure lines they draw. Failures become toasts: `PromptBox::note`'s `Not sent · …` and `Nothing
     running` (the note line goes), the start screen's `Not sent · machine offline`, `Couldn't make …`, `The
     folder isn't loaded yet`, and a start that fails (once per start id, with its reason). `Made <name>` is an
     `info` toast. State that persists (a start's state in the starts list, an answer's `Sent` line) stays drawn.
   - `C` and `E` open a `ConfirmDialog` (`Clear the conversation?` / `The session ends and a new one
     starts.`, confirm `Clear`; `End the session?` / `claude exits in its pane.`, confirm `End`; both
     `destructive`) in place of the y/n notice line (`Confirm`, `confirm_text`, `confirm_key` go). `y` confirms
     and `n` cancels while it is open (root handler, `prevent_default`), as before; its buttons, Enter, Esc and
     a press outside work as the component's. The palette's `Clear`/`End` open the same dialog. While a dialog
     or modal is open, the root handler leaves every key to it except those two.
   - Files: `src/{nav,toasts,lib,ui,session_ui,prompt_ui,start_ui,projects_ui}.rs`, `tests/prompts.rs`,
     `tests/starts.rs` (only what moves to toasts). Check: unit tests for `vim_move`; headless: `C` shows the
     dialog, `n` and Esc send nothing, `y` sends `/clear`, `E` then Enter on the focused (cancel) button sends
     nothing, `E` then Tab Enter sends `stop`; a prompt with the hub down shows the `Not sent` toast; the lint
     and `nextest -p claude-tui`.
2. **The answer form in a `Modal`.**
   - Enter or `a` on an open question opens a `Modal` titled with the first question's header (or
     `Answer`): for each question its header (bold) and text as `Label`s, `Choose any` for multi-select, then
     a `RadioGroup` (single: one option per answer, `label  description`, then `Other`; `selected` starts
     past the end, so nothing is picked) or one `Checkbox` per option and one for `Other` (multi); a
     `TextInput` (placeholder `Other answer`) under a question while its `Other` is on; then a `Button`
     `Send answer`, and `Label`s for the form's error (`--destructive`: `Answer every question`, `can_send`'s
     reason) and the `Sent` state (`render::sent_text`). Focus starts on the first question's first option.
     Typing in `Other`'s input is the input's own (no hand-made editing). Esc or a press outside closes it and
     keeps the form per question; it closes itself when the question is no longer open (as now). A send that
     can't go (`Not sent · machine offline`) is a toast and the modal stays.
   - `answer.rs` keeps `answer_of` and the per-question state (`AnswerForm`: picked, other on and its text,
     `answers()`), losing its cursor (`Row`, `down`, `up`, `cursor`, `on_other`, `toggle` by cursor) for
     setters the components' signals write through (pick one, set a pick on or off, set other on or off, set
     other text); its unit tests follow. `session_ui.rs` loses `Panel`'s editing, `panel_key`, `panel_lines`
     and the panel rows.
   - Files: `src/{answer,session_ui,ui}.rs` (help text), `tests/answers.rs`. Check: the answers tests through
     the modal: single (Space on `Red`, then Tab to `Send answer`, Enter), multi (`A` and `C` with Space and
     `j`), Other's text typed into the input, settled elsewhere closing the modal, an incomplete form showing
     `Answer every question`; a test that Tab and `j`/`k` move focus between the options, the input and the
     button; the lint and `nextest -p claude-tui`.
3. **The `/` menu as a popover list.**
   - While the menu has something to show, a `Popover` (`trap_focus: false`, placed `Above` the prompt box's
     wrapper node) holds a `List` of the ranked commands (`name  description` rows; `Loading commands…` or a
     message as a muted `Label` instead) whose `selected` is the menu's selection. The box keeps the keyboard:
     `PromptBox::key` still moves the selection (Up/Down, Ctrl-n/p), completes (Tab) and runs (Enter); the list
     only draws (and a click on a row picks it). Ranking stays in `slash_menu.rs` (tuidom's `fuzzy` is
     crate-private). The menu rows in `session_ui.rs` go.
   - Files: `src/{prompt_ui,session_ui,slash_menu}.rs`, `tests/prompts.rs`. Check: the `/` menu tests (`/con`
     lists `/context` first, Down then Enter runs the second, Tab completes, Esc closes), now finding the rows
     in the popover; the lint and `nextest -p claude-tui`.
4. **Board, inbox and project list on `List` and `Table`.**
   - Board: a `List` over `board_lines` (rows drawn as now, tone per row: `--warning` for waiting,
     `--muted-foreground` for stale), focused when the board shows; the selection is kept by line key as now
     (the index derived from the key; the List's writes go back to the key). Enter is the List's
     `on_activate`. `j`/`k`/`g`/`G`/Ctrl-d/u through `nav`. The header line stays above it. (`Table` has no
     per-row tone, so it isn't used here.)
   - Inbox: a `Table` with columns Machine, Project, Agent, Question (`header: text`), Age; `on_activate`
     opens the question. Projects: a `Table` for the project list (Project, Path, Sessions, Live, Last, and
     Machine with more than one hub) and one for the past sessions (When, Name, live); Enter and `n` as now.
     All focused when shown, vim keys through `nav`. `row_text`, `project_line`, `past_line` give way to cell
     functions (their unit tests follow).
   - Files: `src/{ui,inbox_ui,projects_ui,nav}.rs`, `tests/{board,answers,starts}.rs`. Check: the board,
     inbox and projects tests; a test that `j`/`G` on the board move the selection and a board taller than
     the screen scrolls to keep it in view; the lint and `nextest -p claude-tui`.
5. **The start screen on components.**
   - Hub, root and folder steps: a `List` each (the folder rows from `folder_rows`, `..` first below the
     root), Enter/`l` into a folder or pick, `h`/Backspace up, `r` asks again, as now. `N` opens a `Modal`
     `New folder` with a `TextInput`; Enter makes it, Esc cancels. The form (`s`): a `SegmentedControl` for the
     model (`default` and the hub's models, the default marked), a `Combobox` for the agent (`none` first, then
     `name  (source)`), and a `Button` `Start`; Tab and `j`/`k` move between them. (`FilePicker` reads the
     local file system only, so it can't browse a hub's folders.) The starts list under it stays as lines.
   - Files: `src/start_ui.rs`, `src/projects_ui.rs` (only for `begin_at`), `tests/starts.rs`. Check: the starts
     tests (folders, a made folder, a start reaching ready and opening, a failed start as a toast and in the
     list, resume, a live past session); a test that the form's Tab order is model, agent, Start, and that
     picking an agent sends it in the start; the lint and `nextest -p claude-tui`.
6. **The session screen: the agent `Tree` and real focus.**
   - The agent tree is a `Tree` (`TreeNode`s from `Sessions::tree`, ids `main` and each agent id, children
     by depth, every node expanded; labels as `tree_text`); its `selected` drives `agent` both ways. The
     transcript pane is a focusable box; the prompt box's `TextArea` the third stop. Focus is the document's:
     `Pane` follows `on_focus` (no hand-kept focus), Tab/Shift-Tab move as the engine does, `h`/`l` (and
     Left/Right where the tree doesn't take them) focus the tree or the transcript through `nav::focus_in`,
     `i`/`p` the box. `PromptBox::has_focus` checks the focused node is under the box's wrapper (no longer "any
     node"). The session key handler calls `prevent_default` only on keys it takes, so Tab reaches the engine.
     Transcript keys stay as now (`Viewport` and its rules untouched).
   - Files: `src/{session_ui,prompt_ui,ui}.rs`, `tests/{session,prompts}.rs`. Check: the session tests (tree
     rows, switching agents with `j`/`k` in the tree and Enter, live rows, paging); a test that Tab goes tree →
     transcript → box and back, and that `i` then Esc leaves the box; the lint, `nextest --workspace` three
     times, `nix build .#claude-tui`.
7. **Gaps, docs, the run (worker).** ISSUES.md entries in tuidom for each gap; `docs/code.md`; line counts;
   the real run on jupiter with a separate device (before: the `main` build; after: this branch), text
   captures of each screen; `CLAUDE_TUI_LOG` read for warnings; device revoked.

Steps 1–6 write code, so a `coder` builds them one step at a time; step 7 is runs and notes, so it stays with me.

## Findings

- 15:59 What tuidom's components can and can't do here (read from `~/repos/tuidom/tuidom-components/src`
  at b1bd033 and `docs/components.md`, `docs/events.md`, `docs/focus-and-selection.md`):
  - `List`, `Table`, `Tree` move their selection on the arrows, PageUp/PageDown and Home/End only, and scroll
    only on their own moves (`select` calls their internal `scroll_into_view`); an app write to `selected`
    doesn't scroll, and there is no key map. So vim keys need the app to write `selected` and scroll the
    list's container itself (`nav.rs`, step 1). Gap.
  - A key a component doesn't take bubbles to the root listener, then to the engine's defaults (focus
    movement on Tab, the arrows and `FocusKeys`). `FocusKeys` can take `j`/`k`, which gives forms vim
    movement for free.
  - `FilteredList`, `PopupList` and `fuzzy` are `pub(crate)`: no filtered popup list driven from an outside
    input. Gap; the `/` menu becomes a `Popover` with a `List`, ranked by `slash_menu.rs`.
  - `FilePicker` reads the local file system on the event task; it can't list a hub's folders. Gap; the
    folder browser is a `List`. (`Tree` with `expandable` and `on_expand` could load a hub's folders lazily,
    but the start screen's go-into-a-folder model, with `N` and `s` acting "here", fits a list.)
  - `Table` cells are plain strings with no per-row style, so the board's tones (waiting in `--warning`,
    stale muted) can't be drawn in one. Gap; the board is a `List`.
  - `Tree` labels are plain strings (an ended agent can't be muted); acceptable, the label says `ended`.
  - `MarkdownView` and `CodeView` are scrolling, focusable documents (`Scrollable`, `virtual_list`); neither
    gives markdown or code as lines at a width for an app's own list. The transcript's viewport (anchors,
    following, paging, per-item line counts) needs lines, so `render.rs` stays. Gap.
  - `RadioGroup` selects nothing while `selected` is past the end, so "nothing picked yet" survives.
  - `ConfirmDialog` starts focus on cancel; `on_result` isn't called when code closes it.
  - Toasts: `Toaster` around the app, `use_toaster()` in a component body (`ToasterHandle` is `Copy`); a
    toast shows 4 s. The headless clock is frozen, so tests `advance` it.
  - `Split`'s divider is a tab stop of its own, which would put a stop between the agent tree and the
    transcript, and the tree's width is fixed: not used. `Tabs` doesn't fit (screens switch by keys).
    `Panel`: `Modal` already is one.
- Line counts before (`wc -l crates/claude-tui/src/*.rs`, cf7e0df): lib 14, main 91, slash_menu 153,
  requests 215, inbox_ui 290, hubs 320, answer 326, prompt_ui 376, projects_ui 544, board 783, viewport 819,
  ui 840, start_ui 1047, session_ui 1172, render 1329, sessions 1691; total 10010.
- 16:02 Coder started on step 1. For the runs: the `main` build (cf7e0df) copied to
  `/tmp/tui-s4-run/claude-tui-before`; paired as device `tui-s4` (`ceb3e7da`) into `/tmp/tui-s4-run/hubs`, to
  revoke after (`claude-hub clients`). The user's `tui@jupiter` (`c99a1384`) and its running claude-tui are
  left alone. The scratch folder will be `~/repos/tui-s4-scratch`; the private tmux server `-L tui-s4`.
- 16:03-16:05 **Before run** (the `main` build, 160x45, `CLAUDE_TUI_LOG=/tmp/tui-s4-run/before.log`): `n`,
  `N tui-s4-scratch`, into it, `s`, `sonnet`, Enter: the session opened. A prompt asking for a markdown list, a
  code block, an agent running `date` and an `AskUserQuestion`; the inbox listed it, the panel answered `Blue`,
  `answer.txt` held `Blue`. `/con` menu, `E` (then `n`), `P`, then `E` `y` ended the session. Text captures in
  `/tmp/tui-s4-run/cap/before-*.txt` (board, start-browse, start-newfolder, start-form, transcript, inbox,
  answer, slash, confirm, projects), copied into this file at the end. The log had the one known inline-flush
  warning (the `dispose_scope` race, ISSUES entry 3).
- 16:07 Step 1 done by the coder (8e9838a, cc14887 here, cherry-picked from its d84f9a0, 4b7d7cf): `nav.rs`
  (`vim_move` with unit tests; `scroll_row_into_view`, `within`, `focus_in` unused until later steps),
  `toasts.rs` (`Toasts`, `ToastsFill` under `Toaster`; `show` runs `untracked`, since `ToasterHandle::show`
  reads a counter and `Starter::drive` is an effect), `j`/`k` in `FocusKeys`, failures as toasts, `C`/`E` in a
  `ConfirmDialog` with `y`/`n`. 168/168 `nextest -p claude-tui`, lint clean. Differences: `Projects::note`
  was never set and went (resume failures toast through `Starter::send_start`); `Starter` keeps its note for
  `Making the folder…` only; `j`/`k` don't move between the dialog's buttons (side by side; the focus keys are
  spatial up/down). Test changes: the clear and end tests go through the dialog (n, Esc, y; Enter on cancel;
  Tab Enter); `s` with nothing running and the start tests wait for toasts; `starts.rs` looks for the toast
  `Couldn't make bad/name` instead of the old line. New: the palette's `Clear` opens the dialog, `jk` typed
  in the box, a prompt to a stopped hub toasts `Not sent`. Note for step 2: the root handler now
  `prevent_default`s plain `j`/`k` everywhere after `edits_input`, which would stop them moving focus in a
  form; it has to leave them alone while a modal is open.
- 16:13 Step 2 done by the coder (54a32b4): the answer `Modal` (`RadioGroup` with `selected` at
  `usize::MAX` until a pick, `Checkbox`es for multi-select, a `TextInput` while `Other` is on, a `Send
  answer` button, error and `Sent` labels; focus starts on the first option through `nav::focus_in` in
  `on_mount`; each field's signal writes the kept `AnswerForm` through an effect; the root leaves every key to
  the modal). `answer.rs` lost its cursor for `pick_one`, `set_picked`, `set_other_on`, `set_other_text`.
  169/169, lint clean. What a user sees: Up/Down in the radio group move focus and the pick together; `j`/`k`
  move focus only (Space or Enter picks); the group is one tab stop. Test changes (`tests/answers.rs`): single
  select is Space on `Red`, Tab, Enter (was `jjj` Enter); multi select's mark is `[✓] C` (was `[x] C`) and
  its header is the modal's title; `Other` is Down Down, Tab into the input, type, Tab, Enter (was Enter on
  `Other`, typing, `Other: Green` drawn inline); the incomplete-answer test only changed comments. New: Tab
  and `j`/`k` move focus between options, input and button; a send that can't go toasts and the modal stays.
  Open: the modal doesn't scroll, so a long question on a short terminal overflows; sent back with step 3.
- 16:19 Modal scroll fixed (f2f525a): the questions sit in a vertical `Scrollable` (`min_height(0)` on it, the
  panel and the body), the button and labels below stay visible. `Scrollable` doesn't scroll a focused child
  into view, nor does the engine: `nav::reveal(doc, container, node)` does, from an `on_focus` on the
  questions' wrapper (focus bubbles). Gap. `Scrollable` is a tab stop of its own ahead of the options. Spatial
  focus (`j`, so likely the arrows too) skips rows clipped out of view: `j` ×11 stalled at the 7th of 12
  options; Tab reaches them. Gap. Tests: a 12-option form on a 120x16 screen sends after Space Tab Enter, and
  Tab ×11 shows the last option.
- 16:19 Step 3 done (016edca): an untrapped `Popover` `Above` a wrapper round the `TextArea` holds a `List`
  (height = rows, width = the longest line + 2, 20..100) bound to `PromptBox`'s menu selection, scrolled with
  `nav::scroll_row_into_view`; `Loading`/messages as a muted `Label`. The untrapped popover leaves focus alone
  (it adds a root Esc listener and a mouse-down capture). No test expectation changed; new: `/p`, Down, Enter
  completes `/pong `, Enter sends it. 172/172, lint clean. As before, the menu stays while the box is left
  with a `/` draft; now a floating popover, so it is shown only while the box has the keyboard (with step 4).
- 16:26 Step 4 done (137ea03 popover only while the box has the keyboard, with a test; bf9db72; 91d6d75):
  the board on a `List` (`sel` and the line key kept in step by two effects; tone only on unselected rows;
  Enter is `on_activate`; `j`/`k`/`g`/`G`/Ctrl-d/u through `nav::vim_move` and `nav::scroll_wrapped`; Esc is
  `prevent_default`ed so it doesn't blur the list), the inbox on a `Table` (Machine, Project, Agent,
  Question, Age; `Inbox::new` takes the `Session`), the projects on two `Table`s (the list, the past
  sessions). 173/173, lint clean. No existing expectation changed; `row_text`, `project_line`, `past_line`
  became cell functions with their unit tests. New: a 30-row board on a 16-row screen scrolls with
  `G`/`g`/`j`/Ctrl-d/u/End. Findings: a `List`'s frame has three children and the scroll container is the
  first (the last two are empty), so `scroll_row_into_view` now takes the tallest child. The project tables'
  focus on mount didn't hold when the level switched (two `starts.rs` tests failed on a dead Enter); the
  coder's workaround refocuses in `key` when nothing has focus. Likely cause: both arms share one
  `NodeRef` (`self.wrap`), so the old arm's teardown can clear it after the new arm mounts; sent back with
  step 5 to check.
- 16:31 Projects focus fixed (46599a7): one `NodeRef` per table; focus holds, the workaround went. (The exact
  mechanism wasn't logged; the shared ref was the only change.)
- 16:31 Step 5 done (269b19b): hub, root and folder steps on a `List` each (own `NodeRef`s; the `> ` marker
  dropped, the List highlights), the form a `SegmentedControl` (model), a `Combobox` (agent, `none` first) and
  a `Start` `Button`, `N` a `New folder` `Modal` whose content box catches Enter. The root's `j`/`k`/Esc
  `prevent_default` skips the form. 174/174, lint clean. What a user sees in the form: `j` goes from the
  model to the agent; in the `Combobox` every printable key (`j`, `k`, `q`) is typed as its filter and Down
  opens it, so Tab is the way to `Start`; Left/Right change the model; Enter on the model only picks it.
  **Behaviour change:** Enter anywhere in the form used to start; now only on `Start` (Tab Tab Enter from the
  model). Test changes (`tests/starts.rs`): the made-folder start is Right Right (haiku), Tab, Enter, Down,
  Enter (agent `helper`), Tab, Enter (was `jj` Enter) and now also checks `--agent helper` reaches tmux; the
  never-says-hello start is Tab Tab Enter (was Enter). New: `j`/`k` between model and agent; the new-folder
  dialog cancelled with Esc keeps the screen's keys (`q` typed in it doesn't leave). Also found: an `each`
  keyed by index reuses its row and its captured text doesn't update, so the head lines are keyed by text.
- 16:32 Six entries added to `~/repos/tuidom/.plans/ISSUES.md` (entries 4-9): `List`/`Table`/`Tree` don't
  scroll to an app-written selection and take no other keys; `Scrollable` doesn't follow focus and spatial
  focus skips clipped nodes; no filtered popup list for an outside input (`FilteredList`, `PopupList`,
  `fuzzy` crate-private); `FilePicker` local only; `Table`/`Tree` rows can't be styled; `MarkdownView` and
  `CodeView` can't give lines for an app's own list. Each names the workaround here.
- 16:40 Step 6 done (de4ec4e, 3201ba9 here, cherry-picked from 94990d0, 8c037d8). (a) `SegmentedControl`
  stops Enter, Space, Left and Right itself, so Enter on the model can't start any more: Ctrl-s starts from any
  control of the form (help and status bar say so; also from inside the open agent list). New test:
  `ctrl_s_starts_from_the_model_bar`. (b) The agent tree is a `Tree` (ids `main` and agent ids, nested by
  depth, kept expanded by an effect: Left on `main` collapses and it opens again; Right on `main` goes to the
  first agent, Left back to the parent, Enter gives the transcript the keyboard); its `selected` and `agent`
  follow each other. The transcript pane is a focusable box; `Pane` follows the panes' `on_focus`;
  `PromptBox::has_focus` is the focused node under the box's wrapper. `Session::key` leaves Tab/BackTab to the
  engine. Esc in the box blurs it and focus goes back to the last pane; Tab in the box (no menu) moves to the
  tree or transcript, since the `TextArea` takes Tab as an edit. **Behaviour changes:** Tab from the
  transcript goes to the box (it used to swap panes; `h`/`l` still do); an ended agent's row is no longer
  muted (the label says `ended`). Test changes: `a_note_to_a_running_agent_carries_its_id` presses `h` to
  reach the tree (was Tab). New: Tab walks tree → transcript → box and back, `i` then Esc lands on the
  transcript, `h`/`l`; Right/Left in the tree. Coder's final checks on its branch: lint clean,
  `nextest --workspace` 931/931 three times, `nix build .#claude-tui` built (`nix/cargo-lock.nix` unchanged,
  no dependency changed).
- 16:42 On this branch (7617256): lint clean, `nextest --workspace` 931/931.
- 16:42-16:44 **After run** (the branch's debug build, same device, 160x45,
  `CLAUDE_TUI_LOG=/tmp/tui-s4-run/after.log`): `n`, `N` `tui-s4-scratch2` (toast `Made tui-s4-scratch2`), into
  it, `s`, Right Right (sonnet), Ctrl-s: the session opened. Same prompt; board, inbox (`Table`), Enter, Enter:
  the answer modal; Down Down Up picked `Blue`, Tab, Enter: `→ Blue`, `answer.txt` held `Blue`. `/con` showed
  the popover list; `E` showed the dialog, `n` closed it; `P` the projects `Table`; `h` focused the tree
  (`Agents (focused)`); `E` `y` ended the session. Captures in `/tmp/tui-s4-run/cap/after-*.txt`. The log had
  the same one inline-flush warning as before, nothing else. Faults seen, sent to the coder:
  - the `New folder` modal's `TextInput` is about 8 cells wide (the typed name scrolls in it);
  - the start form's `Start` button stretches the full screen width;
  - the agent tree's labels aren't cut at the pane: `general-purpose  Run date and report` runs into the
    transcript beside it with no gap (the old lines were cut two cells short);
  - the answer modal shows the first question's header twice (the title and the bold label).
- 16:48 Look fixes by the coder (7881e82: the `New folder` modal 46 cells, its input 40, the form's controls
  their own width; 863ffe8: tree labels cut two cells short of the transcript counting marker and indent, a
  lone question's header shown once). Headless tests for each (at 120 wide). Checked again in a real terminal
  at 16:51: a 20-character name shows whole, `Start` is its label's width.
- **Final checks (16:50, 863ffe8 plus the code map):** lint clean; `cargo nextest run --workspace
  --no-fail-fast` 935/935 three times; `nix build .#claude-tui` built (`nix/cargo-lock.nix` unchanged: no
  dependency changed).
- **Cleanup:** device `tui-s4` (`ceb3e7da`) revoked; `~/repos/tui-s4-scratch` and `~/repos/tui-s4-scratch2`
  removed with their two leftover hub windows (claude had exited in both; closing them ended the then-empty
  `claude-hub` tmux session, which the hub makes again on its next start); the private tmux server is gone.
  The coder's worktree (`agent-a97526c826a6c5623`) is locked by the harness for its agent, so it's left for
  the lead; its code is identical to this branch.
- **Line counts after** (`src/*.rs`): lib 16, toasts 59 (new), main 91, slash_menu 153, nav 196 (new),
  requests 215, answer 220 (326), inbox_ui 267 (290), hubs 320, prompt_ui 388 (376), projects_ui 617 (544),
  board 783, viewport 819, ui 900 (840), start_ui 1169 (1047), render 1329, session_ui 1403 (1172), sessions
  1691; total 10636 (10010). Hand drawing went, but key routing, focus helpers and the fields' signal plumbing
  came in its place; the tests grew from 168 to 181 in `claude-tui` along the way (from 160 at stage 3's end).
- **The table, row by row:**
  - y/n confirmations: `ConfirmDialog` (`y`/`n` still work).
  - answer form: `Modal` with `RadioGroup`, `Checkbox`, `TextInput`, `Button`, in a `Scrollable`.
  - `/` menu: `Popover` + `List`; not `PopupList`/`FilteredList`/fuzzy (crate-private, ISSUES).
  - folder browsing: `List`; not `FilePicker` (local only, ISSUES).
  - model and agent: `SegmentedControl` and `Combobox`.
  - project list, past sessions, inbox: `Table`.
  - board: `List`; not `Table` (no per-row tone, ISSUES).
  - agent tree: `Tree` (labels unstyled, ISSUES).
  - markdown and code in transcripts: not moved; `MarkdownView`/`CodeView` are scrolling documents, the
    viewport needs lines (ISSUES).
  - failures: `Toast`s.
  - layout: no `Split` (its divider is a tab stop between the panes) or `Tabs`; `Modal` is the `Panel`.
- **Behaviour that changed** (nothing lost; all listed above per step): the answer form's keys (Tab, Space,
  arrows; `j`/`k` move focus); the start form starts with Ctrl-s or Enter on `Start` (not Enter on the model);
  Tab on the session screen walks tree → transcript → box (was a pane swap; `h`/`l` still swap); an ended
  agent's tree row isn't muted; the `/` menu shows only while the box has the keyboard.
- **Open:** the tuidom gaps in its ISSUES.md 4-9 (the `nav.rs` scroll workaround depends on the components'
  node layout and should go when tuidom scrolls on an app-written selection); the inline-flush warning on a
  screen switch (ISSUES 3) still fires once per run; the stage 3 opens are unchanged.

### Captures, before (`main`) and after (this branch), 160x45, blank lines dropped

Colours, selection fills and the dimmed backdrop behind modals don't show in text captures. The board and
projects include the user's own sessions (read only). The after start-form and new-folder captures are from
after the look fixes; the after answer and transcript ones from before them (the header shown twice, the
long tree label).

```
#### before-board
 claude-tui  2 sessions  0 ended    1 open question
 jupiter  connected
  PROJECT         BRANCH            MACHINE   STATE    NAME
  claude          main              jupiter   busy     TUI planning
      worker        TUI stage 4: components                           busy
      coder         Coder for tui stage 4 step 1                      busy
> tui-s4-scratch  -                 jupiter   waiting
  j/k move  Enter open  i inbox  n new session  P projects  : commands  ? keys  q quit
#### after-board
 claude-tui  2 sessions  1 ended    1 open question
 jupiter  connected
  PROJECT         BRANCH            MACHINE   STATE    NAME
> claude          main              jupiter   busy     TUI planning
      worker        TUI stage 4: components                           busy
  tui-s4-scratch2 -                 jupiter   waiting
  j/k move  Enter open  i inbox  n new session  P projects  : commands  ? keys  q quit
#### before-start-browse
 New session  jupiter  folders
/home/norpie/repos
> 99/
  ads/
  alice/  main
  analytical/  main
  art/  main
  atv/
  betting/
  bus/  main
  Carbon/  trunk
  ccns/  main
  claude/  main
  codecompanion.nvim/  main
  completionist/
  connective-plugin-linux/  main
  constellation/  main
  cover/
  crates/
  cs2-config/  main
  cv/  main
  dataverse/  git
  dc/
  dc-backup/
#### after-start-browse
 New session  jupiter  folders
/home/norpie/repos
99/                                                                                                                                                   
ads/                                                                                                                                                  
alice/  main                                                                                                                                          
analytical/  main                                                                                                                                     
art/  main                                                                                                                                            
atv/                                                                                                                                                  
betting/                                                                                                                                              
bus/  main                                                                                                                                            
Carbon/  trunk                                                                                                                                        
ccns/  main                                                                                                                                           
claude/  main                                                                                                                                         
codecompanion.nvim/  main                                                                                                                             
completionist/                                                                                                                                        
connective-plugin-linux/  main                                                                                                                        
constellation/  main                                                                                                                                  
cover/                                                                                                                                                
crates/                                                                                                                                               
cs2-config/  main                                                                                                                                     
cv/  main                                                                                                                                             
dataverse/  git                                                                                                                                       
dc/                                                                                                                                                   
dc-backup/                                                                                                                                            
#### before-start-newfolder
 New session  jupiter  folders
/home/norpie/repos
> 99/
  ads/
  alice/  main
  analytical/  main
  art/  main
  atv/
  betting/
  bus/  main
  Carbon/  trunk
  ccns/  main
  claude/  main
  codecompanion.nvim/  main
  completionist/
  connective-plugin-linux/  main
  constellation/  main
  cover/
  crates/
  cs2-config/  main
  cv/  main
  dataverse/  git
  dc/
  dc-backup/
#### after-start-newfolder
 New session  jupiter  folders
/home/norpie/repos
99/                                                                                                                                                   
ads/                                                                                                                                                  
alice/  main                                                                                                                                          
analytical/  main                                                                                                                                     
art/  main                                                                                                                                            
atv/                                                                                                                                                  
betting/                                                                                                                                              
bus/  main                                                                                                                                            
Carbon/  trunk                                                                                                                                        
ccns/  main                                                                                                                                           
claude/  main                                                                                                                                         
codecompanion.nvim/  main                                                                                                                             
completionist/                                                                                                                                        
connective-plugin-linux/  main                                                                                                                        
constellation/  main                                                                                                                                  
cover/                                                                                                                                                
crates/                                                                                                                                               
cs2-config/  main                                                                                                                                     
cv/  main                                                                                                                                             
dataverse/  git                                          ▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄                                               
dc/                                                        New folder                                                                                 
dc-backup/                                                  tui-s4-a-long-name-x                                                                      
#### before-start-form
 New session  jupiter  start here
/home/norpie/repos/tui-s4-scratch
Model  (j/k, Tab for the other)
> default
  opus
  sonnet
  haiku
Agent
> none
  chore  (user)
  coder  (user)
  investigator-fable  (user)
  investigator  (user)
  strategist-opus  (user)
  strategist  (user)
  triage  (user)
  worker  (user)
  j/k move  Enter in/start  h up  N new folder  s start here  Esc back
#### after-start-form
 New session  jupiter  start here
/home/norpie/repos
Model
  default    opus    sonnet    haiku
Agent
 none                       ▾
▄▄▄▄▄▄▄▄▄
  Start
▀▀▀▀▀▀▀▀▀
  j/k move  Enter in/start  h up  N new folder  s start here  Ctrl-s start (form)  Esc back
#### before-transcript
 tui-s4-scratch  -  jupiter  waiting
 Agents                                  Transcript  main  following
 > main  busy                            Start of the conversation
   general-purpose  Run date and repor…    You · from tui-s4  16:03
                                           First reply with a short markdown list of three fruits and a bash code block containing echo hi. Then start
                                           general-purpose agent that runs date and reports it. Then ask me with AskUserQuestion which colour I like (
                                           Red and Blue). After I answer, write the answer to answer.txt and stop.
                                           • Apple
                                           • Mango
                                           • Pear
                                           echo hi
                                           general-purpose  Run date and report  background
                                           Colour
                                           Which colour do you like?
                                           • Red — Choose red
                                           • Blue — Choose blue
                                           Open: Enter to answer
                                         ▌ general-purpose  Run date and report ✓ Agent "Run date and report" finished
                                         ▌ Sat Dec  5 04:03:25 PM CET 2026
                                          Queue a prompt
  Enter send  Alt-Enter new line  Esc leave  Tab complete
#### after-transcript
 tui-s4-scratch2  -  jupiter  waiting
 Agents                                  Transcript  main  following
 ▾ main  busy                            Start of the conversation
     general-purpose  Run date and report  You · from tui-s4  16:43
                                           First reply with a short markdown list of three fruits and a bash code block containing echo hi. Then start
                                           general-purpose agent that runs date and reports it. Then ask me with AskUserQuestion which colour I like (
                                           Red and Blue). After I answer, write the answer to answer.txt and stop.
                                           • Apple
                                           • Mango
                                           • Pear
                                           echo hi
                                           general-purpose  Run date and report  background
                                           Colour
                                           Which colour do you like?
                                           • Red — Red
                                           • Blue — Blue
                                           Open: Enter to answer
                                         ▌ general-purpose  Run date and report ✓ Agent "Run date and report" finished
                                         ▌ Output of date:
                                         ▌
                                         ▌ Sat Dec  5 04:43:16 PM CET 2026
                                          Queue a prompt
  Enter send  Alt-Enter new line  Esc leave  Tab complete
#### before-inbox
 Inbox  1 open question
> jupiter    tui-s4-scratch   main         Colour: Which colour do you like?                                                                          
  j/k move  Enter open  Esc board  ? keys
#### after-inbox
 Inbox  1 open question
Machine    │ Project          │ Agent        │ Question                                                     │ Age
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
jupiter    │ tui-s4-scratch2  │ main         │ Colour: Which colour do you like?                            │ now
  j/k move  Enter open  Esc board  ? keys
#### before-answer
 tui-s4-scratch  -  jupiter  waiting
 Agents                                  Transcript  main  line 1/21
 > main  busy                            Start of the conversation
   general-purpose  Run date and repor…    You · from tui-s4  16:03
                                           First reply with a short markdown list of three fruits and a bash code block containing echo hi. Then start
                                           general-purpose agent that runs date and reports it. Then ask me with AskUserQuestion which colour I like (
                                           Red and Blue). After I answer, write the answer to answer.txt and stop.
                                           • Apple
                                           • Mango
                                           • Pear
                                           echo hi
                                           general-purpose  Run date and report  background
                                         ▌ Colour
                                         ▌ Which colour do you like?
                                         ▌ • Red — Choose red
                                         ▌ • Blue — Choose blue
                                         ▌ Open: Enter to answer
                                           general-purpose  Run date and report ✓ Agent "Run date and report" finished
                                           Sat Dec  5 04:03:25 PM CET 2026
                                         Colour
                                         Which colour do you like?
                                         > ( ) Red  Choose red
                                           ( ) Blue  Choose blue
                                           ( ) Other
#### after-answer
 tui-s4-scratch2  -  jupiter  waiting
 Agents                                  Transcript  main  line 1/23
 ▾ main  busy                            Start of the conversation
     general-purpose  Run date and report  You · from tui-s4  16:43
                                           First reply with a short markdown list of three fruits and a bash code block containing echo hi. Then start
                                           general-purpose agent that runs date and reports it. Then ask me with AskUserQuestion which colour I like (
                                           Red and Blue). After I answer, write the answer to answer.txt and stop.
                                           • Apple
                                           • Mango
                                           • Pear
                                           echo hi
                                           general-purpose  Run date and report  background
                                         ▌ Colour
                                         ▌ Wh▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄
                                         ▌ •   Colour
                                         ▌ •   Colour
                                         ▌ Op  Which colour do you like?
                                               ( ) Red  Red
                                           ge  ( ) Blue  Blue                                                      hed
                                           Ou  ( ) Other
                                               ▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄
                                           Sa                              Send answer
                                               ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀
                                             ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀
#### before-slash
 tui-s4-scratch  -  jupiter  idle
 Agents                                  Transcript  main  line 1/25
 > main  idle                            Start of the conversation
   general-purpose  Run date and repor…    You · from tui-s4  16:03
                                           First reply with a short markdown list of three fruits and a bash code block containing echo hi. Then start
                                           • Apple
                                           • Mango
                                           • Pear
                                           echo hi
                                           general-purpose  Run date and report  background
                                         ▌ Colour
                                         ▌ Which colour do you like?
                                         ▌ • Red — Choose red
                                         ▌ • Blue — Choose blue
                                         ▌ → Blue
                                         ▌ Answered · from tui-s4
                                         ▌ Sent
                                           general-purpose  Run date and report ✓ Agent "Run date and report" finished
                                           Sat Dec  5 04:03:25 PM CET 2026
                                           ✓ Write  answer.txt
                                           I wrote "Blue" to answer.txt. The agent's date output was Sat Dec  5 04:03:25 PM CET 2026.
                                         > /context  Show what fills the context
                                           /install-workflow  Installs the lead-and-workers workflow in the current repo, or converts a repo's old cop
                                           /code-review  Review the current diff, or a PR number/branch/path target, for correctness bugs (plus broken
#### after-slash
 tui-s4-scratch2  -  jupiter  idle
 Agents                                  Transcript  main  line 1/29
 ▾ main  idle                            Start of the conversation
     general-purpose  Run date and report  You · from tui-s4  16:43
                                           First reply with a short markdown list of three fruits and a bash code block containing echo hi. Then start
                                           general-purpose agent that runs date and reports it. Then ask me with AskUserQuestion which colour I like (
                                           Red and Blue). After I answer, write the answer to answer.txt and stop.
                                           • Apple
                                           • Mango
                                           • Pear
                                           echo hi
                                           general-purpose  Run date and report  background
                                         ▌ Colour
                                         ▌ Which colour do you like?
                                         ▌ • Red — Red
                                         ▌ • Blue — Blue
                                         ▌ → Blue
                                         ▌ Answered · from tui-s4
                                         ▌ Sent
                                           general-purpose  Run date and report ✓ Agent "Run date and report" finished
                                           Output of date:
                                           Sat Dec  5 04:43:16 PM CET 2026
                                           ✓ Write  answer.txt
                                           I wrote "Blue" to answer.txt. The agent also finished: date returned Sat Dec  5 04:43:16 PM CET 2026.
#### before-confirm
 tui-s4-scratch  -  jupiter  idle
 Agents                                  Transcript  main  line 1/25
 > main  idle                            Start of the conversation
   general-purpose  Run date and repor…    You · from tui-s4  16:03
                                           First reply with a short markdown list of three fruits and a bash code block containing echo hi. Then start
                                           • Apple
                                           • Mango
                                           • Pear
                                           echo hi
                                           general-purpose  Run date and report  background
                                         ▌ Colour
                                         ▌ Which colour do you like?
                                         ▌ • Red — Choose red
                                         ▌ • Blue — Choose blue
                                         ▌ → Blue
                                         ▌ Answered · from tui-s4
                                         ▌ Sent
                                           general-purpose  Run date and report ✓ Agent "Run date and report" finished
                                           Sat Dec  5 04:03:25 PM CET 2026
                                           ✓ Write  answer.txt
                                           I wrote "Blue" to answer.txt. The agent's date output was Sat Dec  5 04:03:25 PM CET 2026.
                                          Message the session
                                         End the session? y/n
  j/k move  Enter expand/answer  i message  s stop  Tab pane  Esc board  ? keys
#### after-confirm
 tui-s4-scratch2  -  jupiter  idle
 Agents                                  Transcript  main  line 1/29
 ▾ main  idle                            Start of the conversation
     general-purpose  Run date and report  You · from tui-s4  16:43
                                           First reply with a short markdown list of three fruits and a bash code block containing echo hi. Then start
                                           general-purpose agent that runs date and reports it. Then ask me with AskUserQuestion which colour I like (
                                           Red and Blue). After I answer, write the answer to answer.txt and stop.
                                           • Apple
                                           • Mango
                                           • Pear
                                           echo hi
                                           general-purpose  Run date and report  background
                                         ▌ Colour
                                         ▌ Which colour do you like?
                                         ▌ • Red — Red            ▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄
                                         ▌ • Blue — Blue            End the session?
                                         ▌ → Blue
                                         ▌ Answered · from tui-s4   claude exits in its pane.
                                         ▌ Sent
                                                                          ▄▄▄▄▄▄▄▄▄▄  ▄▄▄▄▄▄▄
                                           general-purpose  Run da          Cancel      End    te and report" finished
                                           Output of date:                ▀▀▀▀▀▀▀▀▀▀  ▀▀▀▀▀▀▀
                                                                  ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀
                                           Sat Dec  5 04:43:16 PM CET 2026
#### before-projects
 Projects
> claude               claude                   32 sessions  1 live   now
  tui-s4-scratch       tui-s4-scratch           1 sessions   1 live   now
  ky-asset-management  dc/ky-group/ky-asset-ma… 1 sessions            1h
  tandem               Leonida/tandem           18 sessions           1h
  tuidom               tuidom                   9 sessions            1h
  keyboard             keyboard                 1 sessions            16h
  dc                   dc                       11 sessions           16h
  ky-bi                dc/ky-group/ky-bi        1 sessions            18h
  dc-utils-extended    dc/mods/dc-utils-extend… 1 sessions            40h
  nix                  nix                      17 sessions           47h
  atv                  atv                      1 sessions            47h
  Leonida              Leonida                  5 sessions            6d
  nixpkgs              nixpkgs                  2 sessions            6d
  llama.cpp            llama.cpp                2 sessions            7d
  j/k move  Enter open  n new session here  r reload  Esc back
#### after-projects
 Projects
Project              │ Path                     │ Sessions     │ Live     │ Last
──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
claude               │ claude                   │ 32 sessions  │ 1 live   │ now
tui-s4-scratch2      │ tui-s4-scratch2          │ 1 sessions   │ 1 live   │ now
tui-s4-scratch       │ tui-s4-scratch           │ 1 sessions   │          │ 39m
ky-asset-management  │ dc/ky-group/ky-asset-ma… │ 1 sessions   │          │ 1h
tandem               │ Leonida/tandem           │ 18 sessions  │          │ 1h
tuidom               │ tuidom                   │ 9 sessions   │          │ 2h
keyboard             │ keyboard                 │ 1 sessions   │          │ 16h
dc                   │ dc                       │ 11 sessions  │          │ 17h
ky-bi                │ dc/ky-group/ky-bi        │ 1 sessions   │          │ 19h
dc-utils-extended    │ dc/mods/dc-utils-extend… │ 1 sessions   │          │ 41h
nix                  │ nix                      │ 17 sessions  │          │ 2d
atv                  │ atv                      │ 1 sessions   │          │ 2d
Leonida              │ Leonida                  │ 5 sessions   │          │ 6d
nixpkgs              │ nixpkgs                  │ 2 sessions   │          │ 6d
llama.cpp            │ llama.cpp                │ 2 sessions   │          │ 7d
  j/k move  Enter open  n new session here  r reload  Esc back
```
