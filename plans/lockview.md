# Plan: `lockview`, the machine's work queue in the app and the TUI (2026-12-14)

PLAN.md's `lockview`: see from the phone or the TUI what `workflow-lock` and `workflow-land` are doing on each
machine: who holds the machine and each named resource, since when, for which repo, session and command, who
waits behind them, and which landings are running.

## Where it starts

- `workflow-lock` (`workflow/tools/lock.sh`) writes `$XDG_RUNTIME_DIR/workflow-locks/<lock>.<pid>.holder`: pid,
  start ticks, repo (with worktree), session name or id, start time, command (6 lines). The start time is the
  process's, not the moment it took the lock. `machine.lock` and `need-<name>.lock` holders have one; so does the
  holder of each gate (`machine.gate`, `need-<name>.gate`, `need-<name>.first`), which is the run next in line. Runs
  blocked on a gate write nothing. `show_holders` and `workflow-checkin` read the records and drop those whose pid's
  start ticks don't match.
- `flock` doesn't wake waiters in order, so any order among waiters is the order they started waiting, not a promise.
- `workflow-land` (`workflow/tools/land.sh`) writes `branch, pid` to `landing` in the repo's own state directory,
  which the hub can't find without knowing every repo.
- The hub's `server/usage.rs` watches a directory with `notify` and sends `ServerMsg::Usage` on change: the shape to
  follow. Each hub sees only its own machine.
- The TUI has a placeholder: the side pane's `Locks  not tracked yet  K` line and a "Locks and landings" view on `K`
  (`side_ui.rs`, `help_ui.rs`); the study's sketch is `briefs/redesign-study-renders/21-locks-80.txt`. The app has
  nothing.

## Decisions

1. **The exit (user, 2026-12-13).** With builds and a `--need` run queued on a machine, both clients show the holder
   and the waiters within a few seconds of each change, and the user finds it useful in a day's work.
2. **Every waiter is listed (user, 2026-12-14)**, in the order they started waiting, shown as unordered since
   `flock` doesn't keep it.
3. **Landings are in (user, 2026-12-14)**: each `workflow-land` run with its repo, branch, step and start.
4. **Read-only (user, 2026-12-14).** No killing, reordering or `--first` from the clients.
5. **Long holds stand out (user, 2026-12-14)**, at `workflow-checkin`'s thresholds: 10 minutes, 30 for a build. They
   are marked in the views only, not posted to the review queue.
6. **In the app, on the home screen (user, 2026-12-14)**: a section that opens the full view, like the TUI's side line.
7. **Records stay compatible (lead's default).** `show_holders`, `workflow-checkin` and older running copies of
   `workflow-lock` keep working on the new records: new lines go after the six existing ones, and new files get
   names the old globs (`*.holder`) don't match.

## Design

- **Waiters**: a run writes `<lock>.<pid>.waiter` (the lock it wants: `machine.lock` or `need-<name>.lock`) before it
  queues on that lock's gate, and removes it once it holds the lock. A holder record gains a 7th line, the time it
  took the lock; a waiter's 7th line is when it started waiting.
- **Landings**: `workflow-land` writes `land.<pid>.run` in the same directory: the six common lines, then the branch
  and the current step (waiting for another landing, rebasing, checking, fast-forwarding, cleaning up), rewritten by
  rename at each step and removed at exit.
- **Hub**: `server/locks.rs` watches the directory, drops records whose pid's start ticks don't match, and sends
  `ServerMsg::Locks` (the machine, each resource with its holders and waiters, the landings) to every client on change
  and after the login. A record's session is matched to the hub's sessions where it can be, so a client links to it.
- **Clients**: a per-machine list across hubs. Each resource shows its holders, then its waiters, with repo,
  session, command and how long; a hold past the threshold is marked. Landings below.

## Stages

1. **Records** (`workflow/tools/lock.sh`, `land.sh`, their tests). Exit: the tests cover the new records and their
   removal on exit and on a kill; used once for real from the branch with two builds and a `--need` waiting; the user's
   deploy. Can run beside stage 2.
   - [x] waiter records and the 7th line
   - [x] landing records with their step
   - [x] `show_holders` and `workflow-checkin` still right
   - [ ] deployed
2. **Hub** (`crates/claude-hub`: `server/locks.rs`, `protocol.rs`). Exit: a test hub with records written into a temp
   directory sends each change within a second; stale records dropped; a record linked to a live session.
   - [x] the watcher and the stale check
   - [x] `ServerMsg::Locks` and the session link
3. **TUI** (`crates/claude-tui`). After stage 2. The `K` view and the side line filled; long holds marked; renders at
   80 and 160 columns.
   - [x] the view and the side line
4. **App** (`crates/claude-app`). After stage 2, beside stage 3. The home section and the full view, checked on the
   Note20 against a test hub.
   - [x] the home section and the view
5. **Live** (the lead). After the deploy: builds and a `--need` run queued on jupiter, both clients watched; then the
   user's day of use.
6. **The queue's order.** After `locks` stage 4 (d932629): `workflow-lock` serves waiters in arrival order, so both
   clients show it (user, 2026-12-22; replaces decision 2's "unordered"). Brief: `briefs/lockview-order.md`.
   - [x] hub reads the tickets and sends the places; TUI and app show `1st`, `2nd`...

## Left open

## Log

- 2026-12-14 19:39 Plan written with the user's answers (decisions 2–6); state active.
- 2026-12-14 19:47 Stage 1 landed (ac95806, `briefs/done/lockview-s1.md`): waiter records, the 7th line, `land.<pid>.run`
  with its step; tests and a live run from the branch with two builds, a `--quiet` and a `--need note20` waiting, and two
  landings in a scratch repo. Older running copies still write 6-line holders and no waiters, which the hub accepts. A
  `--need`-only run's command no longer starts with `''`. Not deployed: held for one deploy with stage 2's hub.
- 2026-12-14 19:59 Stage 2 landed (aee16d0, `briefs/done/lockview-s2.md`): `server/locks.rs` reads the records
  (6- or 7-line, gate holders as waiters, stale pids dropped on a 2 s re-read), `ServerMsg::Locks` after the login and
  on change (0.1–0.5 s), feature `locks`, the session found up the record's process tree. Older clients drop the
  message. 1434 tests. Seen once in a full run: `claude-tui::starts the_start_modal_is_the_screen_less_four...` failed
  after 30 s under load, passing alone and in two other runs (to `timing-tests`). Stages 3 and 4 to workers.
- 2026-12-14 20:14 The tui package build failed on `the_start_modal_is_the_screen_less_four...`: with one root the
  modal skips "pick a folder root" and opens on the folders, so the test passed only when it caught that step in
  passing. It waits for the folders now (ae6602c). The hub, workflow and tui packages build from `main`; the deploy
  is posted.
- 2026-12-14 20:33 Stages 3 and 4 landed. TUI (cebafe2, `briefs/done/lockview-s3.md`): the `K` view per machine,
  holders, then waiters (`N queued, served in no fixed order`), free resources folded, landings; `!` on long holds;
  Enter opens a linked session; the side line `build 4m · 2 wait · 1 landing`. Seen as text renders only. App
  (1d88a68, `briefs/done/lockview-s4.md`): a home line per machine, amber `long`; the Locks sheet with live
  ages; checked on the Note20 against a test hub (a handover in 1.5 s, a killed holder gone in 3 s). Open: the
  home line's ages move on the 30 s tick; an offline machine shows `offline` without its last holds; the TUI's
  160-column columns are wider than needed; landings are never marked long. Stage 5 waits on the deploy.
- 2026-12-22 15:12 Stage 6 briefed (`briefs/lockview-order.md`) on the user's request, after the FIFO lock landed.
- 2026-12-22 15:26 Stage 6 built on `worktree-lockview-order`: the hub reads the queue's tickets and sends each
  waiter's `place` (builds next to each other share one, `together`), `first`; older copies' waiters follow with no
  place. TUI `1st`/`2nd` and a header note; app place and `first` chips, "Waiting, in order", the home line's
  `next`. Checked on the Note20 against a temp hub with a throwaway queue of eight runs (shots in
  `briefs/lockview-order-shots/`). Two small fixes on the way: long repo names now cut in the sheet's rows, and the
  TUI drops `--need=`/`--limit=` from commands.
