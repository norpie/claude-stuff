# Brief: waiter and landing records for `lockview` (stage 1)

Role: worker. Branch: `worktree-lockview-s1` from `main`. Files it may touch: `workflow/tools/lock.sh`,
`workflow/tools/lock-test.sh`, `workflow/tools/land.sh`, `workflow/tools/land-test.sh`, `workflow/tools/checkin.sh`
(only if a record change needs it), this brief.

## Where it stands

Not started.

## The symptom

What has to exist: the records the hub will read (stage 2, built at the same time by another worker against the
format below). Today only holders and the head of each gate write a record; runs queued behind a gate write nothing,
and `workflow-land` writes only a `landing` file in the repo's own state directory. Read `plans/lockview.md`
(Where it starts, Decisions 2, 3 and 7, Design) first.

## The format (fixed; stage 2 builds against it)

All in `$XDG_RUNTIME_DIR/workflow-locks/`, written by rename so a reader never sees half a file.

- `<lock>.<pid>.holder`, as now (pid, start ticks, repo, session, process start time, command), plus a 7th line:
  the time this pid took `<lock>`, `YYYY-MM-DD HH:MM:SS` like line 5.
- `<lock>.<pid>.waiter`, new: the same six lines, then the time it started waiting. `<lock>` is the lock it wants
  (`machine.lock` or `need-<name>.lock`), never a gate. Written before it queues on that lock's gate (or `.first`),
  removed once it holds the lock, and on any exit.
- `land.<pid>.run`, new: the same six lines (the command is the `workflow-land` command line), a 7th line with the
  run's start time, an 8th with the branch, a 9th with the current step: one of `waiting`, `rebasing`, `checking`,
  `fast-forwarding`, `cleaning up`. Rewritten at each step, removed on any exit.

If the code shows the format can't work as written, stop and message the lead before changing it, since stage 2
reads it.

## What a good answer looks like

- `lock-test.sh` and `land-test.sh` cover each record: written while waiting or holding, the 7th line, removed on a
  normal exit, on a signal, and on a kill -9 of the waiter (the reader's start-ticks check then drops it; say so in
  the test).
- `show_holders`' "held by" and "next:" lines and `workflow-checkin`'s long-hold check still work, with a 7-line record.
- Used once for real from the branch (`RULES.md`: a script the workflow runs is used for real before `main`): from your
  worktree's copy of `lock.sh`, two `--build` runs held while a `--quiet` and a `--need note20` wait (use a `sleep` as
  the command; don't touch the phone), with the files listed at each point in Findings. Keep the holds short.
- shellcheck clean.

## Steps

<Written by the worker before any code.>

## Findings
