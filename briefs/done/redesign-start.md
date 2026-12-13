# Brief: starting a session as an overlay (`redesign` stage 4)

Role: worker. Branch: `worktree-redesign-start` from `main`. Files it may touch: `crates/claude-tui/src/start_ui.rs`,
`projects_ui.rs`, `overlay.rs` and `ui.rs` (small wiring lines only, and say so), `crates/claude-tui/tests/starts.rs`
(and other tests only where a moved key breaks them; say which). Running at the same time: stage 3
(`question_ui.rs`, `answer.rs`, `session_ui.rs`) and stage 5 (`drawer_ui.rs`, `queue_ui.rs`, `notices_ui.rs`,
`inbox_ui.rs`, `side_ui.rs`); don't touch those. Stage 5 also wires `overlay.rs` and `ui.rs`: keep your lines
there few and separate.

## Where it stands

Done (19:19): steps 1 to 3 built, whole claude-tui suite passing, screens checked in harness renders. Waits
on `workflow-land --check` and the lead. Not seen in a real terminal (colours, the dimmed backdrop).

Decision (mine, for the lead to overrule): the modal closes on a start, as the design says, so the progress steps
and worded reasons that parity stage 4 put on the start screen stay in the modal's starts tail, seen by opening
it again with `n`; the list row gives the state word and a failure still toasts its worded reason. Watched starts
are now followed with the modal closed, which also opens the session End + new starts once it is ready (it
didn't before, since the screen was closed).

## The task

`docs/tui-design.md` § Overlays, "New session": today's start screen as a centered tuidom `Modal` over whatever
is shown, with its steps (hub and root skipped when single, the folder picker, the form), Esc back a step then
closed, focus back where it was; opened by `n`, the palette and `n` on a project (at that folder); on a start it
closes and the start shows as a `starting` row as today. The prototype (`crates/claude-tui/examples/redesign/
overlays.rs`) is the reference. Known tuidom behaviours: `display: none` on a box at a view switch panicked in
taffy, and `on_mount` doesn't fire inside a reactive `{ fn() }` block (so each step that needs focus is a
component). Message the lead before working round a tuidom fault.

## What a good answer looks like

Every way in and out works, from home and over a full view; the start screen's old full-screen path is gone;
stage 4 of `parity` (progress, worded reasons, model on resume, descriptions) still works. Tests against the test
hub. Lint and tests pass; `workflow-land --check` before reporting. Say what was and wasn't seen by eye. Tmux
tests: start tmux with `-f /dev/null` on your own `-L` socket and kill that server when done, so no plugin process
is left with its directory in your worktree (it blocks the landing).

## Steps

Paths are under `crates/claude-tui/`. Test command for a step: `workflow-lock --build nix develop -c cargo nextest
run -p claude-tui --test <name>`; lint as in `AGENTS.md` before each commit.

1. **The start screen becomes the New session modal** (`src/start_ui.rs`, `src/overlay.rs`, `src/ui.rs`,
   `tests/starts.rs`, `tests/board.rs` only for the start test below).
   - `Starter::view()` returns a tuidom `Modal` (`open: self.open`, `title: "New session"`, `dismissible: false`,
     width `76.min(screen width - 4)`, `max_height` 24; the width can come from `use_document()`'s size or a fixed
     76 if no width is to hand, say which). Inside: one box with an `on_key_press` that takes plain Esc
     (`prevent_default` + `stop_propagation`; the Modal's card stops Esc itself, so keys.rs never sees it): with
     the New folder step showing, back to the folders; otherwise `back()`. Under it: a muted step line (`pick a
     machine`, `<machine> · pick a folder root`, `<machine> · folders`, `<machine> · start here`, `<machine> · new
     folder in <place>`), the head lines, the step's content in a box of fixed height (about 12 rows), the starts
     tail (cut to 6 lines), and a hint row (KeyHints in a row, no StatusBar) with `esc back`.
   - Each step that takes focus is its own `#[component]` (on_mount doesn't fire inside a reactive `{ fn() }`
     block), chosen with `if` arms as in `examples/redesign/overlays.rs` `StartBody`, or keep today's `match` if
     the tests show focus lands; say which.
   - New folder is a step inside the modal (the second `Modal` and `dialog_style` go): a `TextInput` (`Folder
     name`), the wrapped error, the `Making the folder…` note; Enter makes it (the Modal's `on_submit`), Esc goes
     back to the folders. Keep `naming` as the flag, so `modal_open()` and keys.rs's early return still hold.
   - `back()`: Form → Browse; Browse → Root when the hub has more than one root, else Hub when more than one hub
     is connected, else close; Root → Hub when more than one hub, else close; Hub → close. `q` in `key()` does
     the same as Esc. Closing is `hide()`, which keeps the watched starts.
   - Watched starts are followed while the modal is closed: move the ready/failed part of `drive` (today
     `open_ready`, gated on `open`) into its own effect over every hub in `watched`, so a ready start opens its
     session (`session.show`) and a failed one toasts once, with the modal open or not. A ready start no longer
     closes the modal. `reset()` no longer clears `watched` (drop the keep-and-restore in `begin_at`/`begin_in`);
     `close()` goes (use `hide()`).
   - `start_from_form`: on a sent start, bump a new `pub started: Signal<u64>` and hide the modal. A start not
     sent keeps the modal open (send_start's toast stays as today).
   - `overlay.rs`: in `Layers::new`'s effect, a close of `Overlay::Start` is always a close back (views stay);
     a second effect on `starter.started` closes the views (`untracked`), so a start goes home where its
     `starting` row is. Keep these lines apart from the drawer's.
   - `ui.rs`: `screen_kind` treats `Overlay::Start` as `Overlay::None` (the view beneath shows); the `3 =>` arm
     goes; `{ start_screen.get().expect(..).view() },` is mounted once beside `CommandPalette`.
   - Remove what only the full screen used (`start_bar`, the `main_column`/`no_padding` imports if unused).
   - Tests: `tests/starts.rs` follows the new behaviour (after Start the modal is gone and the list shows
     `starting`; the hello test reopens with `n` to see the steps and the worded reason, which stay in the tail);
     `tests/board.rs::a_start_that_failed_stays_on_the_board_with_its_word` waits for the modal to close instead
     of pressing Esc twice. Check: `--test starts --test board --test keys --test queue` pass, lint passes.
2. **Projects** (`src/projects_ui.rs`, `tests/starts.rs`). `n` on a project, or in its past sessions, opens the
   modal at that folder on the form over the projects view (projects stays open beneath; drop
   `self.open.set(false)` there). A resume (Enter on a past session that isn't live) closes projects and sends
   the start without opening the modal; its row shows `starting` and the session opens when ready. Check: the
   resume and `m` tests in `starts.rs` pass with the row instead of the old screen.
3. **Every way in and out** (`tests/starts.rs`). New tests: `n` at home opens it over the list, Esc steps back
   then closes, and the home has the keys again (`j` moves the list); `n` over a full view (`U`) keeps the view
   beneath and Esc returns to it; the palette's `New session` opens it; `n` on a project opens the form at its
   folder, Esc to the folders, Esc again back to Projects; a start from over Projects lands home with the
   `starting` row; with two roots, Esc from the folders goes to the roots (if the test hub can have two roots,
   else say so). Check: the whole `claude-tui` suite passes.

Who builds: a `coder` (steps 1 to 3 write code; the spec is fixed above), resumed per step; I review each diff,
run the checks and look at it by eye in tmux.

## Findings

- 19:06 Step 1 (0cd8f88): the modal, steps as five components with `if` arms (focus lands), New folder as a
  step with the picker kept mounted at height 0 so open folders stay open (not `display: none`), starter
  provided by context through the Modal's portal, `follow()` effect drops a start from `watched` once opened.
  Width a fixed 76 (the card caps at 100% of the screen; no 4-cell margin on a narrow terminal). No tuidom fault.
  `starts board keys queue`: 71/71. Shared lines: `overlay.rs` +9 (Start closes are back; `started` effect
  closes views), `ui.rs` 3 (Start shares the None arm, the `3 =>` arm out, the modal mounted beside the palette).
- 19:08 Step 2 (a6193bf): `n` in projects opens the modal over the view (3 lines out of `projects_ui.rs`);
  a resume only sends the start. 71/71. Width stays 76: the only screen width is `ui.rs`'s `on_size_change`
  (shared with stage 5), so it waits for stage 6's style pass.

- 19:19 Step 3 (c169a12, d2d3cec): six tests in `starts.rs` (home: Esc steps back then closes and Enter opens a
  session; over Hubs and back to it; the palette; `n` on a project, Esc to folders, Esc to Projects; a start
  from over Projects lands home with `starting`; two roots, Esc to the roots). `tests/common/mod.rs` got
  `start_with_two_roots` (single-root hub unchanged). The coder's 500 ms sleep in the two-roots test hid a test
  race, not a focus fault: the step line `pick a folder root` shows while the roots load, and Enter on the empty
  list does nothing; the test now waits for the `/second` row (3/3 passes). Full suite 535/535.
- 19:19 Looked at harness renders (a throwaway test, not committed) at 120x36 and 80x24: folders, new folder,
  form, after the start (modal gone, `⠋ proj  starting` row), reopened after the failure (starts tail with the
  four steps and the worded reason; the picker reloads), over Hubs. At 80 the 76-wide modal leaves 2 cells
  each side and fits 24 rows. Text renders don't show the backdrop's dimming or colours.
- Tests touched outside `starts.rs`: `tests/board.rs::a_start_that_failed_stays_on_the_board_with_its_word`
  (waits for the modal to close instead of Esc twice) and `tests/common/mod.rs` (the two-roots helper).
