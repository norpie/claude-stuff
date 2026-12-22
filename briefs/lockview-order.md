# Brief: the lock queue's order in the app and the TUI (`lockview` stage 6)

Role: worker. Branch: `worktree-lockview-order` from `main`. Files it may touch: `crates/claude-hub/src/server/locks.rs`
and `protocol.rs` (and the hub's tests), `crates/claude-tui/src/locks_ui.rs` (and what it needs in `side_ui.rs`,
`help_ui.rs`, `tests/look.rs`), `crates/claude-app/src/locks.rs` and the app's Locks sheet and home line, the docs
for the protocol if it has one, `plans/lockview.md` (the stage and a log line), `docs/code.md` (the lines for these
files). Not `workflow/`: `workflow-lock` is done.

## Where it stands

Not started.

## The symptom

`workflow-lock` now serves waiters first come, first served (`locks` stage 4, d932629, `briefs/done/lock-fifo.md`),
but the hub, the TUI and the app were built when the order was not a promise (`plans/lockview.md`, decision 2):
they list waiters "in no fixed order" (the TUI's header says `N queued, served in no fixed order`) and read the
`.waiter` records and the gate holders. The user wants the order visible in both clients: who is first, second,
third, for the machine and for each resource.

## What a good answer looks like

1. **The records.** `lock.sh` now writes a ticket per waiter per lock in
   `$XDG_RUNTIME_DIR/workflow-locks/`: `<base>.<class><12-digit seq>.ticket` (`<base>` is `machine` or
   `need-<name>`; class `0` is a `--first` run and sorts before class `1`), whose lines are the six common lines
   (pid, start ticks, repo, session, start time, command), the time it took the ticket, and its kind (`build`,
   `alone`, `need`). Read `workflow/tools/lock.sh` (`take_ticket`, `sweep_tickets`, `queue_state`) for the exact
   format and rules. A ticket whose pid and start ticks don't match is stale (the script drops it; the hub must
   not show it). A ticket stays until the run holds the lock, so for a short moment a run is both a holder and has a
   ticket: show it as a holder only.
   Copies of `workflow-lock` without the queue (older ones still running) write no tickets: their waiters
   still come from the `.waiter` records and gate holders, as today, and are listed after the ticketed ones, marked
   as not ordered. Say in Findings how you handle a mixed queue.
2. **The hub** (`server/locks.rs`, `protocol.rs`): each resource's and the machine's waiters come in queue order
   with their place (1-based), and builds that can start together (consecutive build tickets at the head, which the
   script lets go side by side) are marked so the client doesn't promise them a strict order. Additive protocol
   changes only, as stage 2 did: older clients drop or ignore what they don't know, and older hubs' messages still
   parse. Follow how the protocol version or `mod` is handled for such additions (see `plans/lockview.md`,
   stage 2, and the hub's tests).
3. **The TUI** (`K` view and the side line): the waiters listed as `1st`, `2nd`... in queue order; the header no
   longer says "served in no fixed order" for a ticketed queue (an unordered tail from older copies keeps a
   short note). The side line's count is unchanged. `--first` runs show as such. Renders at 80 and 160 columns
   in `tests/look.rs`.
4. **The app** (home line and Locks sheet): the same order and places; checked on the Note20 against a test hub
   (`workflow-lock --need note20`, as the other app work does) with a queue of at least four waiters you made
   with a throwaway `workflow-lock` and runtime directory, not the real locks.
5. **Tests**: hub tests with ticket files written into a temp directory (order, `--first` first, a stale ticket
   dropped, a holder with a ticket shown once, a mixed queue, builds at the head marked together); TUI and app
   tests for the rendering.
6. `workflow-land --check` before reporting. The hub and clients are deployed by the user: say in the report what
   they have to switch and what to look at on first use.

## Not in scope

Reordering or cancelling from the clients (decision 4: read-only), anything in `workflow/`, a queue across
machines.

## Steps

<Written by the worker before any code. Heavy builds: run them through `workflow-lock --build`. The last line says
who builds each step, a `coder` or the worker, and why.>

## Findings

<Written by the agent as it goes.>
