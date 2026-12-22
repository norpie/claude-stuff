# Brief: the lock queue's order in the app and the TUI (`lockview` stage 6)

Role: worker. Branch: `worktree-lockview-order` from `main`. Files it may touch: `crates/claude-hub/src/server/locks.rs`
and `protocol.rs` (and the hub's tests), `crates/claude-tui/src/locks_ui.rs` (and what it needs in `side_ui.rs`,
`help_ui.rs`, `tests/look.rs`), `crates/claude-app/src/locks.rs` and the app's Locks sheet and home line, the docs
for the protocol if it has one, `plans/lockview.md` (the stage and a log line), `docs/code.md` (the lines for these
files). Not `workflow/`: `workflow-lock` is done.

## Where it stands

Done (15:26): steps 1-5 built, checked on the Note20 and noted; see Findings. Branch `worktree-lockview-order`. Branch `worktree-lockview-order`.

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

Spec (written before any code). Paths under `crates/` unless said otherwise. Builds and tests through
`workflow-lock --build nix develop -c ...` (`AGENTS.md`).

**The model.** A waiter's place is a tied rank: 1-based, the count of waiters ahead of it plus one, except that a
maximal run of two or more consecutive `build` tickets on the machine shares the place of its first member (they
start together: `queue_state` lets a build go when every ticket ahead is a build). Places are counted over the
waiters as shown (a pid that holds the resource is left out, ticket or not). So build, build, alone, build reads
1, 1, 3, 4. A group behind an alone run (alone, build, build: 1, 2, 2) is marked too, since those two start together
once the alone run is done. Waiters of copies without the queue (`.waiter` records and gate holders of a pid with
no ticket on that resource) come after the ticketed ones, by `(since_ms, pid)`, with no place.

1. **Hub and protocol** (`claude-hub/src/protocol.rs`, `claude-hub/src/server/locks.rs`; the `LockRun { .. }`
   literals in `claude-tui/src/locks_ui.rs` and `claude-app/src/locks.rs` tests only to compile).
   - `LockRun` gains, all `#[serde(default, skip_serializing_if = ...)]` so older messages parse and older clients
     see nothing new: `place: Option<u32>` (waiters in the queue only; equal places start together),
     `first: bool` (a `--first` ticket, class `0`), `together: bool` (in a group of builds sharing a place). Doc
     on `LockResource.waiters`: the queue's order, then those of copies without the queue (no `place`), by when
     they started waiting.
   - `pub fn ordinal(n: u32) -> String` in `protocol.rs` (`1st 2nd 3rd 4th ... 11th 12th 13th 21st 101st 111th`,
     as `lock.sh`'s `ordinal`), for both clients.
   - `server/locks.rs`: `classify` also takes `<base>.<class><12 digits>.ticket` (`<base>` `machine` or
     `need-<x>`; the part after the last `.` is 13 ASCII digits, class `0` or `1`) as `Kind::Ticket` with its sort key
     (the 13 digits) and `first` (class `0`). A ticket needs at least 8 lines and the same pid/start-ticks check;
     its pid is line 1 (not in the name). `since_ms` from line 7 (the ticket time), else the mtime; line 8 is its
     kind (`build`, `alone`, `need`); `mode` from the command as for other machine records. A `need-<x>` base also
     adds the resource to the list.
   - In `load`: per resource, the ticketed waiters sorted by key, dropping pids that hold it; then the legacy
     waiters (today's `Waiting` map) whose pid has no ticket on that resource and doesn't hold it, sorted by
     `(since_ms, pid)`. Places and `together` as in the model above (only `build` kind groups; `need` tickets never
     group). A pid with two tickets on one resource can't happen; keep the first by key if it does.
   - Unit tests (temp dir, `sleep` children as now; a `ticket(dir, base, class, seq, pid, kind, time)` helper):
     order by seq whatever the write order; a `--first` (class 0) need ticket before an earlier class-1 one, with
     `first` set; a stale ticket (wrong ticks; a killed child) dropped and not counted in places; a holder that still
     has its ticket shown once, as a holder, and the next waiter is 1st; a mixed queue (two tickets, a `.waiter` of
     a third pid and a gate holder of a fourth, plus a `.waiter` of a ticketed pid listed once with its place):
     placed ones first, the two old ones after with `place: None`; builds at the head `build, build, alone, build`
     -> places 1, 1, 3, 4 with `together` on the first two only; `alone, build, build` -> 1,2,2. `ordinal` cases. Protocol: the round-trip test with the new fields set,
     and a `locks` message without them (an older hub) parses with `place: None`, `first`/`together` false.
   Check: `cargo nextest run -p claude-hub` passes and `cargo build --workspace` builds.
2. **TUI** (`claude-tui/src/locks_ui.rs`, `claude-tui/tests/locks.rs`; `side_ui.rs` and `help_ui.rs` only if a
   text there says "no fixed order").
   - A waiter's state cell is `ordinal(place)` when it has a place, else `queued` (as today). A `--first` waiter's
     command cell starts with `--first ` (command_text drops it otherwise). State style: muted as today for both.
   - `Line::Resource` carries `queued`, `unordered` (waiters with no place) and `together` (any waiter has it).
     Header text after the label, when `queued > 1` (as today) or `unordered > 0`: ticketed only:
     `N queued`; with a group: `N queued, builds at one place start together`; with an unordered tail:
     `N queued, the last M not in order (older workflow-lock)`; all unordered (older copies only): the old
     `N queued, served in no fixed order`. Both notes: joined with `; `. Cut by the row's width as other text is.
   - `summary` (the side line) unchanged.
   - Unit tests: places and states for a ticketed queue, a group, `--first`, a mixed queue, and the header texts.
     `tests/locks.rs`: `the_view_renders_at_two_widths` writes its machine waiters as tickets
     (`machine.1<seq>.ticket` with lines 7-8 the time and kind) so the renders show `1st`/`2nd`, plus one need
     waiter with a `--first` ticket and one old `.waiter`; asserts `1st`, `2nd`, `--first`, the not-in-order note.
     A new test: a ticketed waiter moves from `2nd` to `1st` when the ticket ahead is removed. Renders go to
     `$LOCKS_RENDERS` at 80 and 160 columns as now (the brief said `tests/look.rs`; the locks renders live in
     `tests/locks.rs`).
   Check: `cargo nextest run -p claude-tui locks`.
3. **App** (`claude-app/src/locks.rs`, `claude-app/ui/locks.js`, `claude-app/ui/style.css` for one chip class,
   `claude-app/tests/locks.test.mjs`).
   - `RunView` gains `place: Option<u32>`, `place_text: Option<String>` (`ordinal`), `first: bool`, `together: bool`.
   - Sheet: waiters with a place under `Waiting, in order`, each row with a place chip (`lk-place`, before the
     repo) and a `first` chip (`lk-mode` style) for `--first`; when any has `together`, the sub-heading reads
     `Waiting, in order (builds at one place start together)`. Waiters with no place after them under
     `Not in order (older workflow-lock)`; a resource with only those keeps `Waiting (no set order)`.
   - Home line: after the holders, per resource whose waiters include a place-1 run: `<label> next: <repo>[ mode]`
     (the first such run), then `N waiting` as today.
   - Tests in `locks.test.mjs`: the chips and headings for an ordered queue, a group, `--first`, a mixed queue and
     an all-unordered one; the home line's `next`. Rust: `place_text` and the flags carried in `view`.
   Check: `node --test crates/claude-app/tests/` and `cargo nextest run -p claude-app locks`; then the lint.
4. **On the Note20 (me)**: APK built from the branch; a temp hub (own socket, port, state dir, `locks_dir` a temp
   dir) as stage 4 did (`briefs/done/lockview-s4.md` step 3), paired by typed payload over `adb reverse`, under
   `workflow-lock --need note20`. A queue of at least four waiters made by the real `workflow-lock` script from the
   branch with `XDG_RUNTIME_DIR` a temp dir and a temp `WORKFLOW_RESOURCES`: a holder `--quiet sleep`, two
   `--build` and one `--quiet` waiting, a need holder and a `--first` need waiter; screenshots of the home line
   and sheet; the order moving when one is killed. Also the TUI on the same temp hub in `workflow-tmux`. Clean up by
   PID, unpair, `adb reverse` removed.
5. **Notes (me)**: `docs/code.md` lines for the files, `plans/lockview.md` stage 6 and a log line, Findings here;
   then `workflow-land --check`.

Who builds: steps 1-3 go to one `coder`, resumed step by step, since they write code to this spec; steps 4-5 and
the review of each step stay with me, as they are runs on the device and notes.

## Findings

- **Step 1 (coder, reviewed; 2dda650).** `LockRun.place`/`first`/`together` (serde default, skipped when empty),
  `protocol::ordinal`, `Kind::Ticket` and `place_queue` in `server/locks.rs`. claude-hub: 356 tests pass.
  **A mixed queue**: tickets first in name order (class, then seq), holders left out; then the `.waiter` and gate
  records of pids with no live ticket on that resource, by `(since_ms, pid)`, with no place. A pid with a ticket
  is never listed again from its `.waiter`/gate record. The protocol has no version number to bump; old hubs'
  messages parse with no places (`a_locks_message_from_an_older_hub_has_no_places`).
- **Step 2 (coder, reviewed; c406ca5).** `locks_ui.rs`: state `1st`/`2nd` or `queued`, `--first ` before a first
  run's command, `queue_note` for the header; the side line unchanged; `side_ui.rs`/`help_ui.rs` had no "no fixed
  order" text. `cargo nextest run -p claude-tui -E 'binary(locks) or test(locks)'`: 36 pass (the bare `locks`
  filter misses most of the `locks` binary). Renders in `briefs/lockview-order-renders/` (80: `machine  3 queued,
  the last 1 not in order (older workflow-lock)`, rows `1st`, `2nd`, `queued`; note20 `1st ... --first adb shell`).
- **Step 3 (coder, reviewed; d1b44d7).** `RunView.place`/`place_text`/`first`/`together`; the sheet's `Waiting, in
  order` with an `lk-place` chip and a `first` chip, `Not in order (older workflow-lock)` after; the home line's
  `<label> next: <repo>[ mode]` before `N waiting`. node tests 70 pass, `claude-app` locks 4 pass, APK builds.
- **Step 4, the Note20 (15:21-15:26).** USB `R5CN807MWEY`. Settings read, not changed: `screen_off_timeout` 600000,
  `zen_mode` 1. Temp hub `lkorder` (`/tmp/lockview-order/hub`, `127.0.0.1:47992` through `adb reverse`, `locks_dir`
  `/tmp/lockview-order/rt/workflow-locks`), paired by typing the payload (the part after `?` first, then the prefix
  at the start: the keyboard adds a space after `?`). Queue made by the branch's `workflow/tools/lock.sh` with
  `XDG_RUNTIME_DIR=/tmp/lockview-order/rt` and a temp `WORKFLOW_RESOURCES` (`/tmp/lockview-order/queue.sh`,
  `more.sh`): a `--quiet` holder, builds, a `--quiet` and a build waiting; a `db` holder, a waiter and `--first`
  waiters; plus a hand-written old-copy `.waiter`. Shots in `briefs/lockview-order-shots/`:
  - `s06-home`: `machine next: ... build · db next: ... · 6 waiting`.
  - `s07-sheet`: machine `1st, 1st, 3rd, 4th` under "Waiting, in order (builds at one place start together)"; db
    `1st` (the `--first` run, though queued after the plain one) then `2nd`.
  - `s09-after-kill`: the first build and the `--first` run killed; within 2.5 s machine reads `1st, 2nd, 3rd` with
    no group note, db's waiter `1st`.
  - `s11-sheet-mixed`: the old-copy waiter under "Not in order (older workflow-lock)" after the placed ones.
  - `s12-sheet-first-group`: a group behind a `--quiet` (build, quiet, build, build, build: `1st, 2nd, 3rd, 3rd,
    3rd`) and a new `--first` run going 1st on db with its `first` chip.
  - `tui-120-b.txt`: the TUI on the same hub (`workflow-tmux -L lkorder`, 120 columns): `machine  6 queued, the
    last 1 not in order (older workflow-lock); builds at one place start together`, rows `1st 2nd 3rd 3rd 3rd queued`.
  Found and fixed on the way: with the place chip, a long repo name (`claude (worktree agent-...)`, which every
  worker's run has) pushed the session, chips and age off the sheet's right edge (`.lk-repo` was `flex: none`;
  3c50cc7 lets it shrink with an ellipsis, `s11` onwards); and the TUI showed `--need=db`, since `lock.sh` records
  `--need=<name>`/`--limit=<min>` with `=` and `command_text` dropped only `--need <name>` (6b4d31f, with a test).
  Clean-up: `lkorder` removed in the app, `adb reverse` removed, test tmux killed, the hub, queue runs and sleeper
  stopped by PID. An unreachable hub `narr` was already paired on the phone and was left alone.
- **Open, small:** the home line's `next` names the repo only, so a long worktree repo name makes the line long
  (holders were already so); the app shows commands raw (`--need=db sleep 905`), as before.
- **To deploy (the user):** the hub (`claude-hub`) and both clients. A new hub with an old client: nothing changes
  (unknown fields ignored). An old hub with a new client: waiters show as before, unordered. On first use, with
  builds queued, check the `K` view and the app's Locks sheet show `1st`, `2nd` in the order `workflow-lock` prints
  (`(Nth in line)`), and that a copy of `workflow-lock` started before the FIFO deploy shows under "not in order".
