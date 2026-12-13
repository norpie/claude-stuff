# Brief: one look (`redesign` stage 6)

Role: worker. Branch: `worktree-redesign-look` from `main`. Files it may touch: new
`crates/claude-tui/src/style.rs`, every `crates/claude-tui/src/*_ui.rs`, `ui.rs`, `keys.rs`, `footer.rs`,
`toasts.rs`, `palette.rs`, `lib.rs` (its `mod` line), new `crates/claude-tui/tests/look.rs`, and other tests
where a changed word or hint breaks them (say which). Nothing runs at the same time; this stage is alone.

## Where it stands

Done at 22:17: steps 1–6 built (e0c6a5f, 850d1b8, dcd05c5, 8349ce2, 61e3303, c2a78bd, 02e7be6), lint clean,
nextest 567/567 on the coder's runs; renders of 21 views at 80 and 160 in `briefs/redesign-look-renders/`
(418cd0a). Seen as text renders only, not in a terminal: colours and surfaces are unchecked by eye. Open: see
the last Findings entry.

## The task

`docs/tui-design.md` § Style: one style sheet, `style.rs`, replacing the helpers spread over `ui.rs` and the
screens, applied to every view: surfaces, text, the one accent, tones with a word or mark, marks, spacing,
no borders but table column rules, empty states, errors beside what failed, footers as tuidom's `StatusBar`,
lists in the side column and drawer and tables in full views. The full views (git, usage, projects, hubs,
help/Keys, Locks placeholder) get one frame. The prototype (`crates/claude-tui/examples/redesign/`) and its
renders (`briefs/redesign-study-renders/`) are the reference the user approved.

Also, left to this stage by the earlier ones (their briefs in `briefs/done/` say more):

1. The start modal's width: the screen less 4, instead of the fixed 76 (`start_ui.rs`).
2. The Start rows of the Keys help (`keys.rs`'s help table).
3. Five screens whose Esc hint still says "board"; it says where Esc goes now (`briefs/done/redesign-keys.md`).
4. The palette's entry for images (open the shown image, `v`).
5. The existing dialogs' keys made consistent: ctrl+s sends in every form; removing a hub asks y/n.
6. After an answer is sent on the card, the prompt box has the keys, so the list is three Esc away (insert,
   normal, out). Make it one or two; say which and why.
7. While a decision's card has the keys in the drawer, two hint lines show (the card's and the drawer's); show
   one.

Known tuidom behaviours: `display: none` on a box at a view switch panicked in taffy ("invalid SlotMap key
used"), and `on_mount` doesn't fire inside a reactive `{ fn() }` block. Message the lead before working round
a tuidom fault.

## What a good answer looks like

Every view drawn from `style.rs`, with no colour, padding or border literal left in a `*_ui.rs`. `tests/look.rs`
renders each view (board, session, card, drawer tabs, start modal, palette, each full view, an empty state, an
error) at 80 and 160 columns against the test hub and checks the rules that text can show: hints in the
footer, empty-state lines, no borders. Save those renders under `briefs/redesign-look-renders/` for the user.
Lint and tests pass; `workflow-land --check` before reporting. Say what was and wasn't seen by eye. Tmux tests:
start tmux with `-f /dev/null` on your own `-L` socket and kill that server when done, so no plugin process is
left with its directory in your worktree (it blocks the landing).

## Steps

Every step ends with: lint clean (the command in `AGENTS.md`), `cargo nextest run -p claude-tui` passing, and a
commit per logical piece. Tests whose asserted words change are named in the step's commit. The theme's
variables (`--warning` and the rest) may appear only in `style.rs` (and in `render.rs`/`images.rs`, outside this
stage's files); the `grep` in step 1's check holds from then on.

1. **The sheet** (`style.rs` new, `lib.rs`, `ui.rs`, every `*_ui.rs`). Move `ui.rs`'s style helpers (`column`,
   `grow`, `main_column`, `group`, `centered`, `no_padding`, `bold`, `muted`) into `style.rs` and collapse the
   copies spread over the screens into them: the `area`s (= `grow`), the `group_style`/`header`/`body`/
   `limit_box`/`card_area`/`panel_area`/`tail_style` copies (= `group`), the five `colored`s, `faint`,
   `warning`, `destructive`, the three `one_line`s, the four `wrapping`s, the rows (`line`, `bar_row`,
   `footer_row`, `hub_row` = `row`), `indented`, `spread_row`. Add: `side_column(width)` (the left and right
   columns: `--card`, padding `1 2`, gap `1 0`; replaces `column_style` and `right_column`), `success()`,
   `accent()` (`--primary`), `toned(LabelTone)`, `heading()` (bold; `bold` may stay as its name), span
   versions for `SpanStyle` users (`span_muted`, `span_destructive`, `span_success`, `span_accent`,
   `span_colour(var)`), `selected_bar(focused)` (the `accent_bar` border used for the selected transcript item
   and the card), and the widths: `LEFT` 30, `RIGHT` 34, `WIDE` 114, `MODAL` 76, `CONFIRM` 50, `DRAWER` 60,
   `modal_width(screen)` = `MODAL.min(screen - 4)`, `drawer_size(screen)` (moved from `drawer_ui.rs`). Where a
   variable's name is data (git's lane colours, usage's inks and meter levels, `Mark::Dot`, side's tag
   colours), `style.rs` holds the names as `pub const`s or a small function and the screen uses those. View
   one-offs stay in their file only when built from the sheet's pieces, with no literal (`EdgeInsets`,
   `FlexGap`, `Color::var`, a `"--…"` string, a border). No look changes in this step.
   Check: `grep -nE '"--[a-z]|Color::var|EdgeInsets|FlexGap|\.border\(' src/ui.rs src/*_ui.rs` prints nothing;
   lint and tests pass unchanged.
2. **The full views' frame** (`style.rs`, `git_ui.rs`, `usage_ui.rs`, `projects_ui.rs`, `hubs_ui.rs`,
   `help_ui.rs`, tests asserting their hints). One `FullView` frame in `style.rs`: a header row with the title
   bold, ` · ` faint, then the view's facts as a muted `FactLine` on the same row; the body; a `StatusBar`
   footer with `esc back` at the left and at the right the view's own hints (2–4, priority falling left to
   right), then `? keys` (left out in Keys itself) and `ctrl+p commands`, lowest priority last but
   `ctrl+p commands` kept longest. Used by Git, Usage, Projects, Hubs, Keys and Locks. Own hints: Git log and
   changes `enter open`, `h l tab`, `r reload`; commit `enter diff`, (`1 2 parent`), `r reload`; diff
   `w wrap`, `r reload`; Usage `j k scroll`, `[ ] window`, `h l readout`; Projects `enter past sessions`,
   `n new session` (past sessions: `enter open`, `m model`, `n new session`); Hubs `p pair`, `x remove`,
   `r reconnect`. Every Esc hint says `back` (ends `esc board` in hubs and usage, `esc session` in git).
   Keys gets the facts `every key, by scope`; Locks `not tracked yet`.
   Check: tests pass with the hint words updated; the 80- and 160-column renders of each view show the header
   on one row and the footer as above.
3. **Empty states and errors** (`style.rs`, the screens named). One `empty(line, hint)` in `style.rs`: the line
   muted, centered in the pane, and under it, when there is one, the key that fills it as a `KeyHint`. Used by:
   Projects (`No projects` / `n new session`; `No past sessions` / `n new session`; `Loading…`), Hubs
   (`No hub paired` / `p pair`), Git's messages (no key), Usage when it has nothing at all, Locks
   (`Locks and landings show here once lockview lands`, no key), the drawer's three tabs (no key: nothing
   fills them by a key; the tab key closes), the session pane's three (`n new session`, `enter open`; the
   unpaired one keeps its `claude-tui pair '<payload>'` line as a second muted line), the start modal's
   `No hub is connected` (`H hubs`). Load failures (Projects' `Couldn't load`, Usage's, Git's refusal) show
   as a destructive line with their words, in the same place, `r` under it. Failures of the action just taken
   move from toasts to beside it: the session keys' (`session_ui.rs` toasts at the watch, image, stop and
   `o` keys) go to the session footer's left for 5 s in `--destructive` (in place of the place facts), the
   hub removal's to the Hubs header facts in `--destructive`; what happened elsewhere stays a toast
   (`toasts.rs`'s rule; also `keys.rs`'s `No open questions` becomes a footer note, since `a` is the action).
   Check: tests updated (name them); renders show each empty state and the error.
4. **Modals and dialog keys** (`start_ui.rs`, `hubs_ui.rs`, `keys.rs`, `palette.rs`, `ui.rs`, their tests).
   The start modal's width is `modal_width(screen)` from the width `ui.rs` already tracks (pass it in or put
   it in a context); the pairing modal uses `modal_width` too. `ctrl+s` sends the pairing form. Remove-hub's
   `ConfirmDialog` takes `y` and `n` as the session's do. The start modal's and the drawer's hint lines become
   `StatusBar`s with `KeyHint`s. The palette's This session group gets `Images of the selected item  v` when
   the selected transcript item has images (as `v` does). The Keys help's Start rows say exactly what
   `start_ui.rs`'s handlers take now, step by step (read the handlers; no row for a key it doesn't take).
   Check: one test each for `ctrl+s` pairing, `y` and `n` on remove-hub, the palette's images entry, and the
   start modal at 60 columns being 56 wide; renders.
5. **The card's keys** (`session_ui.rs`, `drawer_ui.rs`, `queue_ui.rs`, `question_ui.rs`, their tests). After
   an answer sent on the card, the box gets the keys in vim normal mode instead of insert (one Esc fewer; `i`
   types at once). While a decision's card has the keys in the drawer, only the card's hints show: the drawer's hint
   bar is left out. Check: a test that after a digit sends, at most two Esc reach the list (say how many), and one that the drawer
   shows one hint line with the decision card open.
6. **The look test** (`tests/look.rs`). Against the test hub, render at 80×30 and 160×45: home with no session
   shown, a session, the card, the drawer's three tabs, the start modal, the palette, Git (a temp repo as the
   session's folder), Usage, Projects, Hubs, Keys, Locks, an empty state (no hub paired), an error (the pairing
   code refused). Write each render to `$LOOK_RENDERS/<nn-name>-<width>.txt` when that variable is set. Check
   per render: the last row holds `ctrl+p commands` or the view's hints, full views' last row starts with
   `esc back`; no box corners (`┌┐└┘╭╮╰╯`) anywhere and `│`/`─` only in a table's rows; empty-state lines are
   centered (equal margins ±1). Save the renders under `briefs/redesign-look-renders/`.

Who builds: a `coder` builds steps 1–6 in one worktree, resumed per step; I review each diff, run the renders
and look at them, and keep this brief. They write code across many files, so they go to a coder.

## Findings

- 20:44 Before (a probe test, not kept): full views have the title and facts on two rows and a footer with
  hints only at the right; hubs and usage say `esc board`, git `esc session`; Projects' empty state says
  `n new session on the board` and its load failure is muted; the drawer is titled `Inbox` with a plain-text
  hint line; the start modal's hints are a plain row; only Keys and Locks have `esc back` / `ctrl+p commands`.
  `tests/look.rs` already exists (layout tests of the box and footer); step 6 adds to it.
- 20:54 Step 1 (e0c6a5f, one commit: the sheet and its users only build together): grep clean, 560/560. Added
  `style::line()` (a row without `width: 100%`) for usage's Forecast table, which `row()` pushed out of shape;
  `hub_row`, `bar_row`, `footer_row` became `row()` (width 100%), not yet seen in renders.
- 21:07 Step 2 (850d1b8, renders f0345f5): `style::full_header`/`full_footer`; seen in the renders of Git, Hubs,
  Locks, Projects at 80: one header row, `esc back … ? keys  ctrl+p commands`. `tests/queue.rs` waits for
  `esc back` instead of the Locks title. The coder renamed Locks' title to `Locks`; the design says `Locks and
  landings` (palette too), so step 3 puts it back.
- 21:20 Step 3 (8349ce2, renders f4dd888): `style::empty`, `empty_lines`, `failure`; session-key failures in
  the session footer's left for 5 s (`Session::new` lost its toasts), hub removal failure in Hubs' header
  facts, `No open questions` a footer note. Words changed in `board.rs`, `keys.rs`, `prompts.rs`, `images.rs`
  (toast waits became screen waits) and side_ui's unit test. Untested: the hub removal failure and an image
  open failure (no way to provoke either on the test hub). The start modal's `No hub is connected` / `H hubs`
  stays two lines in its head, not centered. Git told refusals from messages by their first words; step 4
  makes the callers say which. Still a toast: a start `Not sent` (machine offline), which the design lists as
  an action's failure; left as is (the modal has closed by then? not checked).
- 21:58 Step 4 (dcd05c5 git's messages say whether they failed, 61e3303, renders af3d693): `modal_width` from
  the screen for the start and pairing modals (`Starter::width`, `HubsScreen::width` filled by `ui.rs`);
  ctrl+s pairs, `y`/`n` on remove-hub (`HubsScreen::dialog_key`); start and drawer hints are `StatusBar`s
  (`style::hint_bar`); palette `Images of the selected item  v` (`Action::Images`, session scope); Keys help
  Start rows rewritten from the handlers, one group per stage. `Not sent` shows in the modal while it is open,
  a toast after (untested: needs a hub going offline mid-send). New tests in `starts.rs`, `hubs_screen.rs`,
  `images.rs`; 565/565. Open: `v` has two help rows and two handlers (session_ui's arm and the key def),
  cleaned in step 5; the start modal's folder step isn't in the renders (the usage hub has no roots), step 6
  adds a scenario with `start_with_starts`.
- 22:09 Step 5 (c2a78bd, renders 3328184): `PromptBox::focus_normal`; whenever the card closes with the box
  wanted, the box gets the keys in normal mode. After a digit sends, **one** Esc reaches the list (normal mode
  → list), down from three; `i` types at once. Chosen over focusing the transcript so the draft keeps the
  focus and the global keys work at once. The drawer's hint bar is left out while a decision's card has the
  keys. `v`: one key def (session scope) and one help row; session_ui's arm dropped. Tests: added
  `answers.rs::after_an_answer_one_esc_reaches_the_list`, `queue.rs::a_decisions_card_in_the_drawer_shows_one_hint_line`;
  changed `answers.rs::a_question_replaces_the_box_and_takes_the_keys_the_box_had` (types `A` then `x` in
  normal mode). 567/567.
- 22:17 Step 6 (02e7be6 rule checks, 418cd0a renders): `look.rs`'s `renders_every_view` checks every render:
  the last row holds a footer hint (`FOOTER_HINTS`; full views' starts with `esc back`), no box corners,
  `│`/`─` only in a table (header, rule, rows to the next blank line) or on usage's chart line, empty-state
  lines centered ±1 (home, no hub, locks). No render broke a rule. Added renders: the start modal's roots,
  folders and form (a second hub with two roots), a decision's card in the drawer (one hint line), the session
  card after an answer (box in normal mode). The start renders hold temp paths, so they differ per run.
- 22:17 Correction to step 5's note: in the box's normal mode plain letters are vim commands
  (`prompt_key`'s `typing_commands`), so the global keys need alt or one Esc first; I had written that they
  work at once. After an answer: one Esc to the list (was three), `i` to type. Focusing the transcript instead
  would give the plain global keys at once with the same one Esc, but moves the keys off the draft; left as
  built, for the lead to weigh.
- Open: the drawer's title still reads `Inbox` (the design calls it the drawer, three tabs); the home footer
  at 80 drops `ctrl+p commands` (StatusBar fitting); the start modal's `No hub is connected` / `H hubs` is two
  dim head lines, and `H` from inside the modal is unchecked; untested: a hub removal failure, an image open
  failure, `Not sent` while the start modal is open; in the render flow the Review tab took `jj` to reach its
  second item (the first `j` didn't move off the problem row; not looked into).
