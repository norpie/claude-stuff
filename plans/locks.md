# Plan: `locks`, one lock for the whole machine (2026-12-10)

PLAN.md's `locks`: timing runs and stress tests get the machine to themselves, shared things such as the test
phone are used by one session at a time across repos, and everything else runs side by side as it does now.

## Where it starts

- `workflow-lock` (`workflow/tools/lock.sh`) keeps its lock in the repo's git directory, so it queues only that
  repo's sessions. The Note20 has a lock of its own, `flock /tmp/note20.lock`.
- 12-06: a tui build here spoiled timed benchmarks tandem ran on the same machine. This repo had no rule about them.
- Tandem's queue counted compilers beside 326 of 1,122 title runs (29%), its own builds included. It pins those
  builds to two cores.
- 12-10 00:46: a stress test here took the load to 378 on 24 threads. Its script killed a process group, but
  `timeout` gives each child a group of its own, so the busy loops ran on. A ky-legal worker lost 40 minutes and
  another repo's tests failed (`briefs/done/timing-tests.md`, Findings).
- Agents follow a lock that is written into the commands they copy. Since tandem's GPU lock landed (11-28), 749 of
  819 commands running tests from its GPU crate took the lock or had the GPU off. The other 70 each named a few
  tests, many of which look CPU-only (not checked); none ran the whole suite. Tests started from agents' own
  scripts aren't in the count.

## Decisions

1. **The exit (user, 2026-12-10).** A tandem timing series runs while other repos have builds to do, with no build
   beside any of its runs, and a stopped stress test leaves no process behind.
2. **No wrappers or hooks (user, 2026-12-10).** Commands take the lock because the command tables and scripts say
   so. A wrapper is added for one repo only if its builds keep spoiling timing runs.
3. **Who gets the machine alone (user, 2026-12-10)**: timing runs that ask for it and stress runs. Tandem's other
   title runs share it.
4. **Builds go on while the user plays (user, 2026-12-10)**, pinned to two cores.
5. **Named resources are registered in one list (user, 2026-12-10)**, `workflow/resources.toml`, which every repo
   sees through `~/.claude/workflow`. An unregistered name is refused, since a misspelt one would be a second lock.
6. **Postgres suites run one at a time across repos (user, 2026-12-10)**; allow more if the waits get long.
7. **Tandem's graphics card is a named resource like the phone (user, 2026-12-10)**, `gpu`, in place of its own
   `gpu.lock`.
8. **Out of scope (user, 2026-12-10)**: a cap on ordinary builds, Postgres's connection limits and old schemas, and
   disk space.

## Design

| Command | Holds |
| --- | --- |
| `workflow-lock --build <command>` | The machine, shared with other builds |
| `workflow-lock --quiet <command>` | The machine, alone |
| `workflow-lock --load <command>` | The machine, alone, in a systemd scope stopped after 3 minutes |
| `workflow-lock --need <name> <command>` | A registered resource; combines with the others |
| `workflow-lock --first --need <name> <command>` | The same, going before everyone else who waits for it |

- Locks are in `$XDG_RUNTIME_DIR/workflow-locks/`, so they hold for one machine. A phone reached from mars and
  jupiter at once isn't protected.
- Once a quiet or load run waits, no new build starts (a second lock that each build passes through first).
- Named resources are taken first, in name order, and the machine last. Taken the other way round, a timing run
  holding the machine would deadlock with a GPU test that holds the card and waits for the machine.
- `--first` is for runs the user starts by hand, as tandem's `gpu.next` does now (user, 2026-11-30).
- A command inside one that already holds the machine doesn't wait for it again. Asking for `--quiet`, `--load` or
  a new `--need` from inside is refused, as it could wait for its own parent.
- The lock ends with the command. Background processes it leaves (an adb server, a Gradle daemon) don't inherit
  it, so a script waits for its own background work.
- A file beside each lock gives the holder's repo, session, command and start time, and a waiting command prints it.
- The form without options is refused inside the new locks: a build waiting for its repo's lock, whose holder waits
  to build behind a quiet run, would deadlock. `--quiet` and `--load` are allowed inside a command that holds only
  a named resource, since the machine comes last.
- A long-running program (an app, a server) is built under `--build` and started outside it.

## Stages

1. **The lock, in this repo.** Exit: the checks below pass for real from the branch, and after the user's deploy
   this repo's commands use it.
   - [x] `--build`, `--quiet`, `--load`, `--need`, `--first`, the holder file and `resources.toml` with `note20`. The form
     without options stays until no repo uses it.
   - [x] Checked: a waiting quiet run goes before new builds; nested commands don't deadlock; the refusals; exit
     codes and signals pass through; a killed holder frees the lock.
   - [x] Checked: a load run of busy loops under `timeout` is stopped with nothing left in its scope.
   - [x] Checked: what a Bash call that waits past the 2-minute default does, in a lead and in a subagent. Raise
     the default if the build is cut off.
   - [x] Deployed by the user. Only then do the commands change: the installed version takes `--build` for a
     command name and fails.
   - [x] `AGENTS.md`'s commands take `--build`, and the Note20 goes through `--need note20`, switched while no
     agent uses the phone, since the old and new locks don't see each other.
   - [x] `RULES.md` (`briefs/done/locks-rules.md`): one-off builds and tests take `--build`; deliberate load goes through `--load`, and a session
     slowed by another's load messages its lead. The file is at 178 of its 180 lines, so something is merged or cut.
2. **Tandem.** Exit: the plan's exit.
   - [x] `gpu` registered; `run.sh`, `tools/gpu.sh` and `tools/queue.sh` take it through `workflow-lock`, with
     `--first` for a run by hand. Waiting for a leftover wineserver stays in tandem's scripts. Switched while no
     title run or GPU test is going, since worktrees on older commits still take `gpu.lock`.
   - [x] `queue.sh add --quiet`, with the wait outside the run's time limit and the machine given back between runs.
   - [x] `AGENTS.md`'s builds and tests take `--build`, GPU tests inside `tools/gpu.sh`.
   - [x] `play.sh` pins builds to two cores and gives the cores back at the end.
   - [x] Tandem's `AGENTS.md` takes over the rule that left `RULES.md`: a tool that acts on the shared resource (a
     profiler, a dump, a probe) gets a few runs with it and without before the queue or the lock uses it by
     default. (tandem: a default-on probe caused hours of hangs that were taken for the code's.)
   - [x] A timing series run with builds waiting in another repo; its `.busy` files show none beside it.
3. **The other repos.** Exit: every active repo's command table uses the lock.
   - [x] tuidom, seer, xr, the ky repos and the two dc-utils mods; `postgres`, `dc-utils` and `glasses` registered and
     used by the commands that need them.
   - [x] `/install-workflow` writes the lock into a new repo's commands.
   - [ ] After a week (12-17), count the timing runs spoiled by a build and the repo each came from (decision 2).
4. **First come, first served.** Exit: waiters for the machine and for each resource go in the order they
   arrived, with the checks in `briefs/lock-fifo.md`, used for real before it lands.
   - [x] Tickets and the place shown while waiting; `--first`, `--build` sharing and quiet holding back later builds kept.

## Left open

## Log

- 2026-12-10 15:59 Plan written with the user, from PLAN.md's "machine-wide resource queue" and another session's
  findings on load. A PreToolUse hook can rewrite a Bash command (tried on 2.1.332), but it would hold the lock for
  the whole command line, so a build followed by a wait for a quiet run would deadlock.
- 2026-12-10 16:48 Stage 1 landed, not deployed (`briefs/done/locks-s1.md`). The lead repeated the `--load` check and
  the long wait: in a lead's session, as in a subagent, a Bash call waiting past the default timeout moves to the
  background at 120 s and goes on, so the default stays. `--first` doesn't move a run ahead in the machine's queue: a title run
  started by hand under `--build` still waits behind a quiet run. Stage 2 decides whether such a run takes the machine.
- 2026-12-10 16:58 Deployed on jupiter. The rules, this repo's commands and the Note20 switched over, with no other
  session running and the old phone lock free. `RULES.md`'s waiting rule now says that a lead's command moves to
  the background at its timeout, as the long wait showed. Stage 1 is done.
- 2026-12-10 17:40 Stage 2 landed on tandem's `main` (tandem's `briefs/done/LOCKS.md`), and the plan's exit is met: three
  `--quiet` title runs with full builds of this repo waiting, no compiler in any `.busy` file, and each build ran
  between or after the runs, having waited 76 to 78 s. A run by hand takes only the card, not the machine; behind a
  quiet run that has the card and waits for builds, it waits for both. One of the worker's checks stopped tandem's
  real queue runner (found by name with `pgrep -f`); its queue was empty. It is left for the user to start again.
- 2026-12-10 17:42 Stage 3's command tables changed in 12 repos, with no session running in them. Two names beyond the
  plan: `dc-utils`, since ky-bi's and dc-utils-extended's notes named a lock for that checkout that no command took any
  more, and `glasses`, which xr kept under its repo's own lock. seer's browser tests start a Postgres of their own and
  take only `--build`. Tried: ky-auth's and ky-notify's suites through the new commands (pass), and ky-auth's waiting
  for a `postgres` holder in another repo. The other repos' commands were not run. The ky repos' `scripts/up.sh` take
  the lock from their callers; the scripts themselves are `land`'s. The week's count is what is left.
- 2026-12-22 14:30 Stage 4 briefed (`briefs/lock-fifo.md`): the user asked for FIFO, since several leads will queue at once in the reset burn.
- 2026-12-22 15:00 Stage 4 built on `worktree-lock-fifo` (`briefs/lock-fifo.md`): a ticket queue per lock in front of
  the old flocks, which stay the exclusion. Used for real on a throwaway runtime directory: 12 `--need` runs and a
  build/quiet mix served in arrival order, builds at the head together. An old copy beside the new one can jump
  ahead of new waiters but never overlaps them. The old script itself kept arrival order in 30 idle rounds, so
  the reordering the stage was briefed for wasn't reproduced. `inotify-tools` joins the package.
- 2026-12-22 15:03 Stage 4 landed (d932629). The old script also served five idle waiters in order, so the reordering the brief described was not reproduced; the queue is checked by the other cases and a real run. After the rebuild look for `(Nth in line)`, a run stuck with nobody holding the lock (`$XDG_RUNTIME_DIR/workflow-locks/*.ticket`) and exit 2 "ticket ... is gone".
