# Brief: notices and the queue in a drawer (`redesign` stage 5)

Role: worker. Branch: `worktree-redesign-drawer` from `main`. Files it may touch: new
`crates/claude-tui/src/drawer_ui.rs`, `queue_ui.rs`, `notices_ui.rs`, `inbox_ui.rs`, `side_ui.rs` (the "Needs you"
block and the Locks line), `lib.rs` (its `mod` line), `overlay.rs` and `ui.rs` (small wiring lines only, and say
so), `crates/claude-tui/tests/queue.rs`, `notices.rs`, `inbox.rs` (and other tests only where a moved key breaks
them; say which). Running at the same time: stage 3 (`question_ui.rs`, `answer.rs`, `session_ui.rs`) and stage 4
(`start_ui.rs`, `projects_ui.rs`); don't touch those. Stage 4 also wires `overlay.rs` and `ui.rs`: keep your lines
there few and separate.

## Where it stands

Not started. Stage 2 landed the overlay state, which opens today's queue, notices and inbox screens until now.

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

## Findings
