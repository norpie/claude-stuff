# Brief: tandem takes `workflow-lock` (`locks` stage 2)

Role: worker, in tandem (`/home/norpie/repos/Leonida/tandem`), on branch `worktree-locks` in
`/home/norpie/repos/Leonida/tandem/.claude/worktrees/locks`, made from tandem's `main`. Keep the steps, findings and
results in `briefs/LOCKS.md` on that branch; this file is the assignment and stays as it is.

Files it may touch, all in tandem: `run.sh`, `tools/gpu-lock.bash`, `tools/gpu.sh`, `tools/queue.sh`, `tools/play.sh`,
`tools/busy-sample.sh`, a new script beside them for pinning builds, `tools/queue-checkin.sh`, `tools/spin.sh` and `tools/menu.sh`
(only where they find a run by its process), `AGENTS.md`, `briefs/LOCKS.md`. Nothing in this repo: a fault in
`workflow-lock` itself is reported to the lead.

## What has to exist

The plan is `plans/locks.md` here (Decisions, Design, stage 2); `workflow-lock --help` gives the options. It is
installed, and `gpu` is registered.

1. **The card goes through `--need gpu`** in place of `work/tandem/gpu.lock` and `gpu.next`, for `tools/gpu.sh`,
   `run.sh` and the queue. The wait for a leftover wineserver stays in tandem, after the lock is held.
2. **Who holds the machine**:
   - A run started by hand (`run.sh`, `play.sh`): `--first --need gpu` and not the machine, so builds go on while the
     user plays and the user never waits for a timing run's turn at the machine. `run.sh`'s own small native build
     takes no lock there either.
   - A queued run: `--need gpu --build`. With the new `queue.sh add --quiet`: `--need gpu --quiet`.
   - `tools/gpu.sh`: `--need gpu --build`, since it builds and tests.
   - The queue's release build before a run: `--build`, finished and let go before the run's locks are taken.
3. **The queue** takes the locks for one run at a time and lets go between runs, also in a `--quiet` series. The time
   spent waiting counts towards no limit: neither the job's seconds nor the outer `timeout`.
4. **Older checkouts keep working.** The queue runs `--dir` checkouts whose `run.sh` still takes `gpu.lock`. One way: the
   queue holds the lock around the run and sets `TANDEM_GPU_LOCKED=1`, which the old `gpu_lock` respects.
5. **`play.sh` keeps builds to two cores while the title runs**, as the queue does (same process names, cores and
   priority), through one shared script, and gives the cores back when it ends, also after Ctrl-C or a crash. A
   process started while its parent was pinned inherits the mask, so giving back must cover those too.
6. **`AGENTS.md`**: the lint and release build take `workflow-lock --build`, the GPU section describes the new lock and
   `--quiet` (timing series only, since every build on the machine waits), and it takes over this rule from the
   shared ones: a tool that acts on the shared resource itself (a profiler, a dump, a probe) gets an A/B check, a
   few runs with it and without, before the queue or the lock uses it by default. (A default-on probe caused hours
   of hangs that were taken for the code's.)

## What to watch for

- `workflow-lock` stays as the command's parent, closes its locks for the command, and passes TERM, INT, HUP and QUIT
  on. `timeout` signals its whole group too, so `run.sh` may get TERM twice. `spin.sh` and `menu.sh` find a run by its
  command line and parents.
- The lock ends with the command, where the old one stayed while any child lived. Something that leaves the title
  running after `run.sh` exits would now free the card early.
- `--need` inside a command that already holds the machine is refused (`workflow-lock --build ... tools/gpu.sh ...`), so no
  command in `AGENTS.md` may nest them that way round.
- `WORKFLOW_LOCKS` and `TANDEM_GPU_LOCKED` are inherited. A marker left in a long-lived process mustn't count as the lock.

## Checks

- With `WORKFLOW_RESOURCES` and `XDG_RUNTIME_DIR` pointing at a temporary place, and stand-ins for the title: a hand run
  goes before waiting queued runs; a quiet job waits for a build and a later build waits for it; the machine is
  free between two quiet jobs; waiting doesn't use up the limits; an old checkout's `run.sh` doesn't wait for itself;
  pins are taken and given back, also after an interrupted play.
- Real: the difftest or one GPU test through `tools/gpu.sh`, then one ordinary queued run, then the exit: a `--quiet`
  series of 3 runs while this repo (`/home/norpie/repos/claude`, from a worktree or a scratch `CARGO_TARGET_DIR`) has
  builds waiting through `workflow-lock --build`. No compiler in any run's `.busy` file, and the builds ran between or
  after the runs.
- **The user is at the machine.** Before each GPU test or title run, check that they aren't playing
  (`pgrep -af 'wineserver|tandem\.exe|victory|xcl'`), and stop and report if they are. A title run opens on their
  desktop, so before the first one, finish and commit everything else, then message the lead that you are ready and
  end your turn; the lead answers when to go on.

## Limits

Tandem's own rules hold (its `AGENTS.md`): no reboots, no edits to `~/repos/nix`, game data never in git, no `cargo fmt`,
no edit to a script while it runs. Don't touch tandem's `main`, its other worktrees, the shared saves or the user's
play saves; tests of `play.sh` use `PLAY_SAVES` with a temporary folder.
