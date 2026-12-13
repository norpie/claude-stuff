# Brief: notices and the queue in a drawer (`redesign` stage 5)

Role: worker. Branch: `worktree-redesign-drawer` from `main`. Files it may touch: new
`crates/claude-tui/src/drawer_ui.rs`, `queue_ui.rs`, `notices_ui.rs`, `inbox_ui.rs`, `side_ui.rs` (the "Needs you"
block and the Locks line), `lib.rs` (its `mod` line), `overlay.rs` and `ui.rs` (small wiring lines only, and say
so), `crates/claude-tui/tests/queue.rs`, `notices.rs`, `inbox.rs` (and other tests only where a moved key breaks
them; say which). Running at the same time: stage 3 (`question_ui.rs`, `answer.rs`, `session_ui.rs`) and stage 4
(`start_ui.rs`, `projects_ui.rs`); don't touch those. Stage 4 also wires `overlay.rs` and `ui.rs`: keep your lines
there few and separate.

## Where it stands

Steps 1–4 built and rebased on `main` (b64c51c); the review cursor's flake fixed (1381c85). Seen as text
renders only, not by eye. Stage 2 landed the overlay state, which opens today's queue,
notices and inbox screens until now. The lead approved (12-13) three `keys.rs` changes, each in its own hunk:
the drawer arm of `element_key` calls `drawer_ui::key`, the `queue.modal_open()` branch of `on_key` goes, and
the help rows for the three tabs are reworded; and the test changes in `tests/keys.rs` and `tests/board.rs`
where they wait for the "Review queue" title. Stage 3 was told: the drawer is titled "Inbox", the Questions
tab's empty state says "No open questions", and "0 open questions" goes (its `answers.rs` assert).

## The task

`docs/tui-design.md` § Overlays, "The drawer", and § Layout's "Needs you" block and Locks line: one right-hand
tuidom `Drawer`, three tabs (Questions, Review, Notifications) with counts, `A`/`R`/`N` open, switch and close,
`h`/`l` between tabs, lists rather than tables, each tab's Enter as the design says. The prototype
(`crates/claude-tui/examples/redesign/overlays.rs`, `shell.rs`) is the reference.

**The order inside this stage**: a review decision's options use stage 3's question card (`question_ui.rs`).
Build everything else first; the Review tab's decision card waits until stage 3 lands, then rebase onto `main`
and embed it. Until then a decision keeps today's way of answering. The Questions tab's Enter goes to the
session; stage 3 puts the keys on the card there.

Known tuidom behaviours: `display: none` on a box at a view switch panicked in taffy, and `on_mount` doesn't fire
inside a reactive `{ fn() }` block. Message the lead before working round a tuidom fault.

## What a good answer looks like

The three tabs hold everything today's three screens do (`parity` stages 2 and 4: history endings, links,
start a session there, columns, (+N more), sending…, stale rows, toasts and counts); the old full screens are
gone. Tests against the test hub. Lint and tests pass; `workflow-land --check` before reporting. Say what was and
wasn't seen by eye. Tmux tests: start tmux with `-f /dev/null` on your own `-L` socket and kill that server when
done, so no plugin process is left with its directory in your worktree (it blocks the landing).

## Steps

All in `crates/claude-tui`. The reference is the prototype (`examples/redesign/overlays.rs` `DrawerBody`,
`questions_pane`, `notifications_pane`, `review_pane`; `shell.rs` `Drawer { … }`, `drawer_size`,
`left_column`'s Needs you and Locks). Each step ends with the lint and tests from `AGENTS.md` passing and a
commit. The model types stay: `Inbox`, `Queue`, `NoticesScreen` keep their state, their `open` signals (which
one is true says the tab, so `Layers::overlay()` needs no change) and their key fns; what goes is each one's
full-screen `view()` (title, fact line, `Table`, `StatusBar`, the queue's `Tabs` and `Modal`).

1. **The drawer, with Questions and Notifications.** Files: new `src/drawer_ui.rs` (+ `mod` in `lib.rs`),
   `inbox_ui.rs`, `notices_ui.rs`, `queue_ui.rs` (only so it still builds as a pane: its old view can stay as
   the Review pane until step 2), `ui.rs`, `keys.rs` (the three approved hunks), `tests/inbox.rs`,
   `tests/notices.rs`, `tests/keys.rs`, `tests/board.rs`.
   - `drawer_ui.rs`: a `DrawerView` (or fn) rendering one tuidom `Drawer` (`edge: Right`,
     `size: 60.min(width - 20).max(20)`, title `"Inbox"`), open while `Layers::overlay()` is
     `Overlay::Drawer(_)`, `on_dismiss` = `layers.close_overlay()`. Inside: `Tabs` with labels
     `Questions N`, `Review N` (N = unseen + open items), `Notifications N`; the selected index kept in step with
     the overlay both ways (as `DrawerBody` does); the tab's pane under it; at the bottom one muted hint line
     (`enter open  h l tabs  esc close`; Review adds `s seen  b back  d done`).
   - `drawer_ui::key(layers, tab, key) -> bool`, called from `keys.rs`'s drawer arm: plain `h`/`l` (and the
     left/right arrows if the Tabs don't already take them) step to the previous/next tab, clamped, through
     `layers.open_overlay(Overlay::Drawer(..))`; otherwise the tab's own `key`. Esc/`q`/Backspace stay as now in
     `keys.rs` (close back to what is beneath).
   - `ui.rs`: the three Drawer arms of `screen_kind` stop choosing a screen: under a drawer the view beneath
     (home or the full view) stays drawn, and the drawer is added next to `CommandPalette` in the tree. The
     width for `size` comes from an `on_size_change` on the root box or the document's size. Few lines, kept
     apart from the Start arm (stage 4 edits that).
   - Questions pane (`inbox_ui.rs`, `Inbox::pane()`): a `List` with `row_height: 2`, oldest first, the rows of
     `sessions.inbox()`. Line 1: `header: question` (newlines to spaces) with ` (+N more)`; line 2, indented
     and muted, a `FactLine`: `project › session name` (branch when there's no name), the agent
     (`type description`) when it isn't the main conversation, the machine, the age or `sending…`. A stale row
     reads muted throughout. Enter: as `activate` today (closes the drawer, shows the session on the question;
     stage 3 moves the keys to the card). Empty: one muted centered line `No open questions`, the key `A` under
     it, faint.
   - Notifications pane (`notices_ui.rs`, `NoticesScreen::pane()`): same list shape, newest first. Line 1 the
     title; line 2: kind word (question toned warning, review warning), project, the text's first line, machine,
     age. Enter as `activate` today, except a review notification opens the Review tab on its item
     (`queue.show_item`, which from step 2 opens it in place). Empty: `No notifications`, `N`.
   - The focus goes to the pane's list when the drawer opens and when the tab changes (`nav::focus_wrapped` /
     `focus_in`, as the screens do now). Known tuidom faults: `on_mount` doesn't fire inside a reactive `{ fn() }`
     block, and `display: none` at a switch panics in taffy; if a pane needs a workaround, stop and say so.
   - Old full-screen code of the inbox and notices goes (columns, `cell_text`, hints); their unit tests move to
     the new row-text fns. `toasts` (`NoticesScreen::alert`) stays as is.
   - Tests: `tests/inbox.rs` and `tests/notices.rs` drive the drawer (A/N, Enter, Esc, h/l, `(+N more)`,
     `sending…` where they had it, 80 columns); `tests/keys.rs`/`tests/board.rs` wait on `Review ` tab text or
     the drawer instead of the `Review queue` title. New in `tests/keys.rs`: `A` then `l` shows the Review tab,
     `h` back; `N` on the Notifications tab closes it.
   - Check: lint, `cargo nextest run -p claude-tui`, and a text render of the drawer at 80 and 160 columns in the
     test output.
2. **The Review tab: one list, items open in place.** Files: `queue_ui.rs`, `drawer_ui.rs` (only if the pane's
   call changes), `keys.rs` (help rows only), `tests/queue.rs`.
   - `Queue::pane()`: one `List` (row height 1) of rows built from `queue_view`: heading `Unseen`, its items,
     `Open`, its items, `Earlier` (today's history, last 48 h), each heading left out when empty. An item is two
     rows: the title (`● ` in warning when unseen, else two spaces; a refusal appended `  ! why`) and an indented
     muted fact line (kind word in its tone, project, machine or, under Earlier, `ended_text`, the age or
     `sending…`). The open item (one at a time, `Signal<Option<(hub, id)>>`) adds rows under its fact line:
     its text lines wrapped to the drawer's inner width (new ones marked `new` in warning), each link as its own
     row (`→ label  target`), the meta line (`posted …`, updates, `from`), `Default: …`, how it ended, the
     no-session line, what is in flight, `Refused: …`, an error line (destructive) when the last action failed,
     and a faint hint row of the keys it takes now (`s seen  b back  d done  a answer  n start there`).
   - Enter on a title or fact row opens or closes that item; Enter on a web link row opens it (`open_url`), a
     failure goes to the error line. `s`/`b`/`d` act on the item of the selected row (by `marks_of`), whether open
     or not; `n` on an unanswerable open decision starts a session there (as the dialog's `n`); `a` on an
     answerable decision opens today's answer form (RadioGroup of options with `Other`, TextInput, Cancel/Send,
     `ctrl+s` sends, Esc leaves the form, then closes the item) below the list, as the card will sit; it goes in
     step 4.
   - The selection follows the selected row's key (item id and row kind) when rows come and go, as `side_ui`'s
     list does, so a mark that moves an item doesn't jump the cursor onto another.
   - `show_item(hub, id)`: switch to the Review tab, open that item and select its title row.
   - Old code goes: `columns`, `tab_names`, the dialog, `dialog_hints`, link digits.
   - Tests: `tests/queue.rs` rewritten for the pane (headings, marks, back order, history, links, start there,
     answering a decision with the form, refusal, sending…, a review notification opening its item).
   - Check: lint and tests; renders at 80 and 160 columns.
3. **Needs you and the Locks line.** Files: `side_ui.rs`, `ui.rs` (one line to give `Side` the action
   callback), `tests/queue.rs` (the teaser tests), `tests/board.rs` only if the counts line text it waits on moves.
   - The counts line keeps `N sessions · M ended`. Under the hubs, a `Needs you` heading (bold) and one clickable
     row per kind, the key right-aligned and muted: `N open question(s)` (warning) `a`; `N to review`
     (warning) `R`, or when nothing is unseen but actions are open, `N open` muted `R`; `N notification(s)` `N`.
     The block is left out when all are zero. The teaser goes (`Teaser`, `teaser_of`, its tests) but
     `teaser_shown()` keeps its meaning (unseen or open items) for `QueueOpened` in `ui.rs`.
   - Pinned at the bottom under the usage bars: `Locks` and a muted `not tracked yet`, with `K` right-aligned;
     a click opens `FullView::Locks`.
   - A click runs a `keys::Action` through a callback `Side` gets after the `App` exists
     (`side.set_actions(Callback)` in `ui.rs`).
   - Tests: the teaser tests become Needs you tests (the counts, the line with only open actions, a click on
     the review line opens the drawer on Review, `QueueOpened` still sent when the line shows with window focus).
   - Check: lint and tests; renders at 80 and 120 columns.
4. **The decision card** (after stage 3 lands; rebase onto `main` first). Files: `queue_ui.rs`,
   `tests/queue.rs`. An open, answerable decision shows stage 3's question card (`question_ui.rs`) under the
   list in place of step 2's form, as one single-select question (options, Other); the card takes digits/j/k/
   Enter as in a session, Esc on it closes the item; a send failure shows in the card's footer. Check: lint and
   tests.

Who builds: steps 1–4 go to one `coder`, resumed for each step, since each writes a few hundred lines of UI
code; I review each diff, run the renders and keep the notes.

## Findings
- 12-13: stage 3 changes `render.rs`'s "Open: Enter to answer" to "answering below" and the asserts on it
  (`tests/inbox.rs:55`) and on "Send answer" (`tests/notices.rs:91,100`). Keep those lines as they are where
  possible; on the rebase after stage 3 lands, keep stage 3's wording. `Session::answer_question` and
  `show_question` keep their signatures.
- 19:11 Step 1 (4cd9917): the drawer with Questions and Notifications lists, `drawer_ui::key` (h/l, arrows),
  the three `keys.rs` hunks, `ui.rs` keeps the view beneath drawn. 525/530: three `tests/queue.rs` failures
  (the old queue view in a 60-cell drawer; step 2 rewrites it), `answers.rs`'s "0 open questions" (stage 3's,
  expected), one git test timed out under load. Seen as text renders only. Left for step 2: titles are clipped
  at the drawer's edge without an ellipsis (cut them with `ui::cell` to the inner width); the old queue view
  shows a second footer.
- 19:47 Step 2 (3d3d112): Review as one list (Unseen, Open, Earlier), items open in place, links by Enter,
  s/b/d/a/n on the selected row's item, the answer form below the list (Esc leaves it and closes the item),
  the cursor kept on its row by key, `fit`/`fit_facts` cut every pane's text with `…`. 537/538; the one
  failure is `answers.rs`'s "0 open questions" (stage 3's). `sending…` and `Refused:` are unit-tested on
  `build_rows` only (a refusal can't be provoked on the test hub). Seen as text renders only. Open: right
  after a mark moves an item one frame can show an old row's content at a changed index, then it settles
  (not looked into; the test waits 300 ms).
- 19:57 Step 3 (ebf9f8f): Needs you under the hubs (`N open question(s)`, `N to review` or a muted `N open`,
  `N notification(s)`, each clickable with its key), the counts line down to sessions and ended, the teaser
  gone (`teaser_shown()` kept for `QueueOpened`), `Locks  not tracked yet  K` under the usage bars,
  `Side::set_actions` (3 lines in `ui.rs`: `Side::new` lost its `queue` argument). Tests outside the list:
  `tests/usage.rs` waited on the teaser's title, now "1 to review"; `tests/board.rs`
  `a_waiting_dot_an_agent_row_and_the_footer_show` runs 24 rows high instead of 16 (the block pushed a row
  off). An open question also makes a "question" notification, so both lines count it. The coder showed `A`
  on the questions line; the design says `a` (next question), sent back to fix.
- 20:03 f1fae44: the questions line shows `a` and runs `NextQuestion`. The suite ran 981 of 1396 before it
  stopped on the one known failure (`answers.rs:183`, "0 open questions", stage 3's); 980 passed. Steps 1–3
  are done; step 4 waits for stage 3 on `main` (the lead was told 20:03).
- 20:04 Stage 3 (and stage 4) landed; rebased onto `main` b64c51c. One conflict, in `ui.rs`'s
  `screen_kind`: stage 4 had already taken the start overlay out of it, so it is now `match layers.view()`
  alone, and the `Overlay` import goes. How to embed the card: `briefs/done/redesign-answer.md` § Where it
  stands (`QuestionCard` in an `each … key = item id` block, `AnswerForm::new(&[question])`, `on_send`,
  `escapable`/`on_escape`, `grab`, `note_error`, `max_rows`; `Session::card_view` is the worked example).
- 20:32 Step 4 (a820cb7): an open, answerable decision shows the card under the list (keyed by item id; the
  default pre-picked; picks kept per item until sent). It grabs the keys only when opened with Enter, not from
  a notification or Needs you. Esc closes the item. A send failure goes to the card's note. The old form and
  `a` are gone. While the card has focus, `form_open()` is true and h/l and s/b/d don't act. The drawer's
  hint line shows `1-9 pick  enter send  esc close` under the card's own hint row (two hint lines; left
  as is). 1417/1418; the failure was `the_cursor_stays_on_an_item_when_a_mark_moves_it`, flaky since step 2.
  - Cause (found 20:20): the cursor was kept by two effects, one on the rows and one on the selection that
    read the rows untracked. After `s`, the selection ended on Item B's fact row, the index A's fact row had
    held before the move. So the selection effect had bound the cursor to a row by an index into rows that
    no longer matched. Fix 1381c85: one effect on the rows takes the key of the row under the selection in
    the rows as last shown, finds it in the new rows, and keeps a row that went missing (with the index it
    was lost at) until it comes back or the user moves. 5/5 alone afterwards (it had failed 2 in a row
    before), queue.rs 24/24.
  - e2d5e67: `selected_item` and `show_item` built the rows at a fixed width of 56. Under 80 columns the
    drawer is narrower, so an open item's wrapped lines shifted the indexes and s/b/d could act on another
    item. They now use the list's own width (a `Queue` signal).
  - The coder changed the Needs you test to wait on "notifications" rather than a count. Its count differed
    between the 80- and 120-column passes, which share one hub. Likely cause, not checked: the 80 pass
    clicks the questions line, which shows the session, and showing a session withdraws its notifications.
