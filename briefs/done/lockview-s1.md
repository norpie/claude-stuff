# Brief: waiter and landing records for `lockview` (stage 1)

Role: worker. Branch: `worktree-lockview-s1` from `main`. Files it may touch: `workflow/tools/lock.sh`,
`workflow/tools/lock-test.sh`, `workflow/tools/land.sh`, `workflow/tools/land-test.sh`, `workflow/tools/checkin.sh`
(only if a record change needs it), this brief.

## Where it stands

Done 19:47: waiter records and the 7th line (lock.sh), landing records (land.sh), both tested and used once for real
(Findings). Left: the user's deploy. Stage 2 must accept 6-line holders from older copies (told to the lead).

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

Written 19:41. Times in records are `printf '%(%F %T)T' -1` (same format as line 5, no fork).

1. **Waiter records and the 7th line** (`workflow/tools/lock.sh`, `workflow/tools/lock-test.sh`).
   - `record()` writes the six description lines, then the current time as line 7 (holders of locks and gates).
   - A global `want` names the lock being worked towards: `take_name` sets `want=need-$name.lock` before its first
     `take`, the machine block sets `want=machine.lock` before `take machine.gate`.
   - In `take()`, after `flock -n` fails and before printing: if no waiter record is current, write
     `$dir/$want.$$.waiter` (description + the time now as line 7) by the same `.tmp` + `mv -f` rename as `record`,
     remember its path in `waiter_file`, and first remove stale `$dir/$want.*.waiter` files whose pid's start ticks
     don't match (as `show_holders` does for holders). A run that never has to wait writes no waiter.
   - Right after `record "need-$name.lock"` and after `record machine.lock` (holder written first, so a reader never
     sees neither), remove `waiter_file` and clear it. `cleanup` (EXIT trap) also removes `waiter_file` if set.
   - Tests in `lock-test.sh`: `new_case` also fails on leftover `*.waiter`. New cases: (a) b1 `--build` holds,
     q `--quiet` waits: `machine.lock.<q pid>.waiter` exists with 7 lines, line 1 = q's pid, line 7 matches
     `^[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}:[0-9]{2}$`; b1's `machine.lock.*.holder` has 7 lines with the same
     line-7 format; after `go b1`, once q runs, q's waiter is gone and q's holder exists. (b) `--need alpha` waiter:
     n1 holds alpha, n2 waits: `need-alpha.lock.<n2>.waiter` exists, no `*.gate.*.waiter`; gone once n2 runs. (c) a
     run that doesn't wait leaves no waiter at any point (check none exists while it holds). (d) extend the existing
     `for signal in TERM INT KILL` case: while q waits, its `need-alpha.lock` or `machine.lock` waiter exists; after
     TERM and INT it is gone; after KILL it stays, its pid no longer runs (comment: the reader's start-ticks check
     drops it), and the next run that waits on that lock removes it (the stale sweep), so remove the `rm -f *.holder`
     only for files the sweep covers if needed. (e) `show_holders`' "held by" and "next:" lines with 7-line records:
     the existing `grep 'held by.*--build.*hold b1'` stays; add a "next:" check (b1 holds `--build`, q `--quiet`
     waits holding the gate, b3 waits: b3's err shows `next:.*--quiet`).
   - Check: `bash workflow/tools/lock-test.sh workflow/tools/lock.sh` passes; `shellcheck` on both files clean.
2. **Landing records** (`workflow/tools/land.sh`, `workflow/tools/land-test.sh`).
   - Land mode only (not `--check`, which has no steps and no branch to land). Directory
     `${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/workflow-locks`; if the runtime directory doesn't exist, write nothing
     and carry on (the nix sandbox has none). `mkdir -p` the subdirectory.
   - Record `land.$$.run`: pid, start ticks, repo (`basename` of the main checkout; land runs there), session (same
     lookup as lock.sh's `describe_self`: `.name` of `~/.claude/sessions/$CLAUDE_PID.json`, else
     `$CLAUDE_CODE_SESSION_ID`, else `none`), the process start time (taken once at startup), the command
     `printf '%q ' workflow-land "$@"` of the original args, the run's start time (= line 5), the branch, the step.
     A function `step <name>` rewrites it via `.land.$$` + `mv -f`.
   - Steps: `waiting` in `take_landing_lock` only when `flock -n` fails (before `flock 9 &`); `rebasing` right after
     the landing lock is taken (covers the preflight checks) and at the top of each attempt; `checking` before
     `run_check` in `land`; `fast-forwarding` before the `merge --ff-only`; `cleaning up` at the top of `clean_up`.
   - `on_exit` removes the record (any exit, including the signal paths, which go through `finish`).
   - Tests in `land-test.sh`: export `XDG_RUNTIME_DIR=$tmp/run` (mkdir it). (a) while the held check runs:
     `land.<pid>.run` has 9 lines, line 1 the pid, line 8 `one`, line 9 `checking`, line 7 the time format; after
     the landing, no `land.*.run`. (b) the second landing in the "waits for the first" case: its record says
     `waiting` with branch `two`; the third, stopped by TERM while waiting, leaves no record. (c) the SIGTERM/SIGINT
     case: no record after it ends. (d) kill -9 of a landing during its held check: the record stays, its pid is gone
     (comment: the reader's start-ticks check drops it); remove it and the stranded check, then the next landing
     lands. (e) `--check` writes no record. (f) no runtime dir (`XDG_RUNTIME_DIR=$tmp/none`): lands, writes nothing.
   - Check: `bash workflow/tools/land-test.sh workflow/tools/land.sh` passes; shellcheck clean.
3. **Used for real** (no files but this brief). From this worktree's `lock.sh` (`bash workflow/tools/lock.sh`): two
   `--build sleep 40` runs, then a `--quiet sleep 5` and a `--need note20 sleep 5` started behind them (the `--need`
   one waits only if note20 is held; else hold note20 first with a third short `--need note20 sleep 30`). List
   `$XDG_RUNTIME_DIR/workflow-locks/` and `cat` the records at each point; run `workflow-checkin`'s lock loop against
   them; record in Findings. Then `workflow-land --check`.

Who builds: steps 1 and 2 go to one `coder`, resumed for step 2, since they write code and tests to this spec;
step 3 is runs and stays with me.

## Findings

- 19:42 Step 1 reviewed: waiters are written only when a `flock -n` fails, with a sweep of stale `<want>.*.waiter`
  files first; the holder is written before the waiter is dropped. The kill -9 case needed a second `--quiet`
  waiter (q2) to exercise the sweep, since the old case's `--build` b2 never waits. lock-test.sh passes (4 s).
- 19:43 Live run from the worktree's `lock.sh` (script and full output in `/tmp/claude-1000/lockview-s1-live/`,
  `run.sh`, `run.out`): b1 and b2 `--build sleep 25`, n1 `--need note20 sleep 20` (phone untouched), then q
  `--quiet sleep 3` and n2 `--need note20 sleep 3`.
  - Held: `machine.lock.{b1,b2}.holder`, `need-note20.lock.n1.holder`, each 7 lines, line 7 `2026-12-14 19:43:10`.
  - Waiting: added `machine.gate.q.holder`, `machine.lock.q.waiter`, `need-note20.gate.n2.holder`,
    `need-note20.lock.n2.waiter` (7 lines, line 7 the time the wait began). So a run next in line has both a gate
    holder and a waiter; stage 2 should show it once, as a waiter (or "next").
  - n1 ended: n2's waiter and gate gone, n2 held note20 ("started after waiting 19 s"); q still waiting. After the
    builds ended q ran (waited 24 s); at the end none of my records were left.
  - Other sessions' builds (media and this repo, from `main`'s `lock.sh`) appeared meanwhile with 6-line holders,
    and their runs that queued wrote no waiters: **stage 2 must accept 6-line holders** until every copy is
    redeployed (told to the lead).
  - `show_holders`' "held by" (q, n2) and "next:" (b2 briefly behind b1's gate) lines printed as before.
  - Found: a `--need`-only run's command line began with `''` (`'' --need=note20 sleep 20`), from quoting an empty
    `${mode:+--$mode}`; fixed in lock.sh with a test, since the hub shows this line.
  - `workflow-checkin`: no lock lines at these ages; with a 7-line `--build` record aged 35 min in a temp runtime dir
    it printed `lock: held 35 min by repo (worktree w), session "a session", pid …: --build cargo build`. No change
    needed in checkin.sh.
- 19:46 Step 2 reviewed and taken (landing records, land mode only; nothing written without a runtime dir).
  land-test.sh passes. `land.sh` and `land-test.sh` are mode 100644 in git (before this work too), so the test runs
  against an executable copy; the nix package doesn't care. shfmt flags one older line in land.sh (not ours).
- 19:46 Live landing from the worktree's `land.sh` in a scratch repo with the real runtime dir (script
  `/tmp/claude-1000/lockview-s1-live/land/run.sh`): two landings, `one` and `two`. While `one` checked,
  `land.<one>.run` said `one`/`checking` and `land.<two>.run` said `two`/`waiting`; then `two` said `checking`; after
  both landed no `land.*.run` was left. Line 3 is the main checkout's name, line 6 `workflow-land one `.
