# Brief: `workflow-lock` serves waiters first come, first served (`locks` stage 4)

Role: worker. Branch: `worktree-lock-fifo` from `main`. Files it may touch: `workflow/tools/lock.sh`,
`workflow/tools/lock-test.sh`, `workflow/tools/checkin.sh` and `checkin-test.sh` (only if they read the waiter or
gate files), `plans/locks.md` (the stage and a log line). Not `workflow/RULES.md` or `workflow/LEAD.md`: the lead
edits those after.

## Where it stands

Not started.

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

<Written by the worker before any code. The lock has many cases, so the last line says who builds them, a
`coder` or the worker, and why.>

## Findings

<Written by the agent as it goes.>
