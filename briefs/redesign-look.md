# Brief: one look (`redesign` stage 6)

Role: worker. Branch: `worktree-redesign-look` from `main`. Files it may touch: new
`crates/claude-tui/src/style.rs`, every `crates/claude-tui/src/*_ui.rs`, `ui.rs`, `keys.rs`, `footer.rs`,
`toasts.rs`, `palette.rs`, `lib.rs` (its `mod` line), new `crates/claude-tui/tests/look.rs`, and other tests
where a changed word or hint breaks them (say which). Nothing runs at the same time; this stage is alone.

## Where it stands

Not started. Stages 1–5 landed (main b23c60a): the key layer and palette (`keys.rs`, `palette.rs`), the start
modal (`start_ui.rs`), answering on the question card (`question_ui.rs`), and the drawer (`drawer_ui.rs`).
Each stage styled its own views; nothing ties them together yet.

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

## Findings
