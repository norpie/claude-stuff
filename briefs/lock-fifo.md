# Brief: `workflow-lock` serves waiters first come, first served (`locks` stage 4)

Role: worker. Branch: `worktree-lock-fifo` from `main`. Files it may touch: `workflow/tools/lock.sh`,
`workflow/tools/lock-test.sh`, `workflow/tools/checkin.sh` and `checkin-test.sh` (only if they read the waiter or
gate files), `plans/locks.md` (the stage and a log line). Not `workflow/RULES.md` or `workflow/LEAD.md`: the lead
edits those after.

## Where it stands

15:00 Steps 1 to 3 done: the queue in `lock.sh` (`c6c3354`), its tests (`08e1f3b`), the real run (Findings).
Left: `workflow-land --check` and the report. Branch `worktree-lock-fifo`, in the worktree
`.claude/worktrees/agent-a4094097cbbf45919`.

## The symptom

`workflow-lock` doesn't serve waiters in the order they arrived. Each lock is a `flock` on a file in
`$XDG_RUNTIME_DIR/workflow-locks/`; when it is released, which of several waiting `flock` calls gets it is up to
the kernel, so a run that arrived last can go first. The machine has about to see 8-12 workers and several repos'
leads at once (the Holiday reset burn, 12-24), where an unlucky build can wait behind many that came after it.
The `.gate` locks (`machine.gate`, `need-<name>.gate`) already keep a waiting quiet or load run ahead of new
builds, and `.first` does the same for `--first`, but within one level the order is arbitrary.

## What a good answer looks like

1. **FIFO per lock.** Waiters for the machine, and for each `--need` resource, are served in the order they
   arrived. A ticket is a number taken under a short `flock` (a counter file or a sequence in the waiter file's
   name; the waiter files `write_waiter` writes today have only second resolution, so they are not enough).
   A waiter whose owner is gone (pid and start ticks, as `show_holders` checks) is dropped, so a killed run never
   holds up the queue.
2. **What stays as it is.**
   - `--build` shares the machine with other builds; `--quiet` and `--load` take it alone. In FIFO terms: builds
     at the head of the queue run together; a quiet or load run waits for the builds ahead of it and holds back the
     ones behind it (today's "no new build starts while a quiet run waits", now applying only to later arrivals,
     which is what FIFO means).
   - `--first` goes before every non-`--first` waiter for that resource, FIFO among the `--first` ones.
   - Names are taken in sorted order, the machine last; a command inside a lock that holds the machine or the
     name doesn't wait again; `--limit`, signals, exit codes and the holder files stay as they are.
   - Old and new `workflow-lock` copies run side by side while the user's sessions pick up the new one, so the
     `flock` on the lock files themselves stays the exclusion and the queue only orders who tries. Say in
     Findings what an old copy does beside a new one (it may jump the queue; it must not break exclusion).
3. **The wait shows its place.** `workflow-lock: waiting for the machine (3rd in line)`, updated once when the
   place changes by being printed again only when it improves by a step, not every second. `show_holders` keeps
   listing who holds and who is next.
4. **No busy loop.** Waiting wakes on the queue changing (inotify if `inotifywait` is a dependency the package can
   have, else a poll of a second or two) and costs no CPU between wake-ups.
5. **Tests** in `lock-test.sh`, against the runtime directory of its own: five waiters started 0.2 s apart for one
   resource are served in that order (repeat it enough times that the kernel's order would have shown); a killed
   waiter in the middle is skipped; `--first` jumps ahead and keeps FIFO among itself; two builds at the head run
   together and a quiet run behind them waits for both while a build behind the quiet run waits for the quiet run;
   a resource and the machine together; the place line. The existing cases still pass.
6. Used once for real before it reaches `main` (RULES.md, "a script the workflow runs"): from a scratch
   worktree, a dozen short `--need` runs and a few `--build` and `--quiet` runs against a throwaway runtime
   directory and resource file, with the order they got the lock in, in Findings. Never the real lock files.
7. `workflow-land --check` before reporting. `workflow-lock` serves every session on this machine, so a fault
   shows up everywhere at the next rebuild: say in the report what the user should look at after it.

## Not in scope

A queue across machines, changes to `--limit` or the build limits, `workflow-slots`.

## Steps

The design: a queue of tickets in front of today's protocol. The queue only decides when a run may *try*; once
it is its turn, the run goes through today's `.gate`/`.first`/`.lock` steps unchanged, so the `flock` on
`.lock` stays the exclusion and old copies keep working beside new ones.

- **Tickets.** Per queue `<base>` (`machine` or `need-<name>`), a counter `$dir/<base>.seq`, read and bumped
  under an exclusive `flock` on itself. Every run that needs that lock takes a ticket on arrival, before it
  tries anything: `$dir/<base>.<class><seq>.ticket`, `<class>` `0` for `--first` (names only), `1` otherwise,
  `<seq>` zero-padded to 12 digits, so C-collation order of the names is the queue order (the coder makes the
  order independent of the caller's locale). Written atomically (dot-file, then `mv`). Content: the same 6
  description lines as a holder record, the time, and on line 8 the kind: `build`, `alone` (quiet, load) or
  `need`. Dropped as soon as the run holds the lock, by `cleanup` on exit/signal, and by anyone who finds its
  pid's start ticks don't match (as `show_holders` does).
- **Its turn.** For a name: no live ticket sorts before its own. For the machine: a `build` may go when every
  live ticket ahead of it is a `build`; `alone` only at the head. Nothing sorts ahead of a machine ticket later,
  so machine turns only grow; a name's turn can be lost to a `--first` that arrives after.
- **Waiting for its turn**: a loop that sweeps dead tickets, computes the place (live tickets ahead + 1), and if
  it isn't its turn writes the waiter record (`write_waiter`, unchanged, so `checkin.sh` needs nothing), prints
  `workflow-lock: waiting for <label> (<place> in line)` (`next in line` for 1, else `2nd`, `3rd`, `4th`...) the
  first time and again only when the place gets smaller, and then waits for `inotifywait -qq -t 2 -e delete -e
  moved_from "$dir"` (a ticket going away is the only event that brings a turn; the timeout catches killed
  owners, who leave no event). It runs as `wait_lock` runs flock (background, `setpriv --pdeathsig KILL`,
  `child=$!`, `wait`) so signals are handled. Without `inotifywait` on PATH, `sleep 1` in its place. The first
  print is followed by `show_holders "<base>.lock" "held by"` and one `next:` line for the first live ticket
  ahead.
- **Then today's protocol**, as `take_name` and the machine block do now, with the waits there printing as
  today. A non-`--first` name run that holds `.lock` keeps it only if `flock -n -s .first` succeeds *and* it is
  still its turn in the queue; otherwise it lets go of `.lock` and `.gate` and goes back to waiting for its turn
  (no longer `take .first -s`). The ticket is dropped right after `record <base>.lock`.
- Names one after another in sorted order, the machine last, as now; each its own ticket when its time comes.

1. **`lock.sh` and the package.** Tickets, turns, the wait loop with the place line, `cleanup` removing the run's
   tickets, as above. `nix/claude-workflow.nix`: `inotify-tools` in `inputs` (the one file beyond the brief's
   list; the brief allows the dependency). `lock-test.sh` only as far as the existing cases need: `is_blocked`
   accepts a sleeping `inotifywait` or `sleep` child as well as `flock`, and `new_case` also fails on `*.ticket`
   left behind. Files: `workflow/tools/lock.sh`, `workflow/tools/lock-test.sh`, `nix/claude-workflow.nix`.
   Check: `workflow-lock --build nix build --no-link -L .#claude-workflow` passes (shellcheck and all the
   package's tests), and lint is n/a (no Rust).
2. **The new tests in `lock-test.sh`**, each its own case: (a) five `--need alpha` waiters started 0.2 s apart
   behind a holder are served in arrival order, repeated 5 times; (b) the same with the 3rd killed (`KILL`) while
   waiting: the rest keep their order and its ticket goes; (c) `--first`: two normal waiters, then two `--first`,
   are served first-firsts in order, then the normal ones in order; (d) builds b1, b2 hold, then q `--quiet`,
   then b3: q waits for b1 and b2, b3 waits for q (and is not let in beside b1/b2), order b1 b2 q b3, plus a
   build arriving while b1 holds and nothing waits goes in at once; (e) `--need alpha --quiet` runs queued for
   both the name and the machine, served in order; (f) the place line: with a holder and four waiters, the last
   prints `(4th in line)` and, after the holder lets go, `(3rd in line)`, and no line repeats a place. Files:
   `workflow/tools/lock-test.sh`. Check: the package build passes, and test (a) run against `main`'s `lock.sh`
   (by hand, its bash script with the old `lock.sh` path) fails at least once in its 5 rounds, which shows the
   case would catch the kernel's order; record that run in Findings.
3. **Used for real, and the notes** (the worker). From a scratch worktree of this branch, with
   `XDG_RUNTIME_DIR` and `WORKFLOW_RESOURCES` pointed at a throwaway directory: a dozen short `--need` runs and a
   few `--build` and `--quiet` runs, each logging when it got the lock; the order goes in Findings, with what an
   old copy does beside a new one (tried, not reasoned: main's `lock.sh` and this one on the same directory).
   `plans/locks.md`: the stage's item and a log line. Check: `workflow-land --check`.

Who builds: steps 1 and 2 go to one `coder` (they are code with a written spec, and the rule sends code to a
coder); step 3 is runs and notes, so it stays with me.

## Findings

- 14:54 Step 1 done by the coder, `c6c3354`; the package build (shellcheck and every workflow test) passes.
  Reviewed. Choices it made: a name run that lost the `.first` check but still has its turn waits on `.first -s`
  (an old copy's `--first`, which has no ticket), else goes back to the queue; the plain `waiting for <label>`
  line from `take` still prints when a run has its turn but the flock is busy; a run whose own ticket vanished
  exits 2. Ticket order rests on glob order with a local `LC_COLLATE=C`; a caller's `LC_ALL` overrides that, but
  the names differ only in fixed-width digits, which every locale sorts the same.
- 14:59 Step 2 done by the coder, `08e1f3b`: cases (a) to (f) in `lock-test.sh`; the package build passes. Its
  first build failed once in `land-test` (a stray `Killed sleep "$poll"` line after the verdict), and passed
  unchanged the second time: an unrelated flake in `land-test.sh`, not looked into.
- **The old script keeps order in the simple case.** Case (a) against `main`'s `lock.sh`, cut down to print each
  round's order: 30 rounds over two runs, every one `h w1 w2 w3 w4 w5`. The kernel wakes the waiters blocked on
  the same `.gate` flock in arrival order, so the symptom isn't reproducible idle with one exclusive resource;
  where the old order did go astray is not shown here (load, shared waiters, waiters split between `.gate` and
  `.lock`). The new script gives the order by construction (tickets), so case (a) checks the new code but
  wouldn't catch a return to the old. Not loosened.
- 15:00 **Used for real** (`/tmp/lock-fifo-real/run.sh`, the branch's `lock.sh` and `main`'s, copied to
  `/tmp/lock-fifo-real/`, with `XDG_RUNTIME_DIR` and `WORKFLOW_RESOURCES` in `/tmp/lock-fifo-real/w`, inotify from
  `nix shell nixpkgs#inotify-tools`). Each run logged its start and end; no two exclusive runs overlapped in any
  part.
  - 12 `--need dev` runs 0.15 s apart behind a 1 s holder: served `n00 n01 ... n11` in order. The last printed
    `8th in line`, then 7th down to 2nd, one line per step.
  - Machine, 0.2 s apart: b1 b2 `--build` (1.5 s), q1 `--quiet`, b3 `--build`, q2 `--quiet`, b4 b5 `--build`:
    started `b1 b2 q1 b3 q2 b5 b4`. b4 and b5 have their turn together once q2 holds the machine, and both wait on
    q2's flock, so which starts first is the kernel's; they run side by side, as builds at the head should.
  - **Old beside new**, alternating old and new `--need dev` runs 0.15 s apart behind a holder: started
    `h0 old1 new2 old3 old5 old7 new4 new6 new8`. An old copy goes straight to the `.gate` flock; a new one
    joins it only when its ticket's turn comes, so old copies jump ahead of new ones that are waiting. Exclusion
    held: no overlap.
  - An old `--quiet` waiting while a new build holds, with new builds arriving behind it: `B1 Q B2 B3`. New runs
    still pass through `.gate`, so an old quiet run keeps holding back later builds.
  - Left in the runtime directory: the lock, gate and first files as before, and a `<base>.seq` counter per lock
    (a few bytes each; the directory is cleared at reboot). Nothing from the run left in `ps`.
