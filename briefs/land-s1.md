# Brief: `workflow-land` and this repo's `scripts/check` (`land` stage 1)

Role: worker. Branch: your worktree's, from `main`. Files it may touch: `workflow/tools/land.sh`, a test script beside
it, `scripts/check`, `nix/claude-workflow.nix`, `nix/home-manager-workflow.nix` and `nix/module-checks.nix` (only if
they name the tools), `workflow/README.md`, `docs/code.md` (its lines on the workflow tools) and this brief.
`RULES.md`, `LEAD.md`, `AGENTS.md`, `plans/` and `STATUS.md` are the lead's.

## Where it stands

All three steps are done, with the lead's two corrections after the first report (the harness's lock outlives its agent;
a task stopped with TaskStop has ended), and the branch is ready to land with its own `workflow-land`. From the main checkout,
with the branch's package built first:

    land=$(workflow-lock --build nix build --no-link --print-out-paths '<worktree>#claude-workflow')
    "$land/bin/workflow-land" <branch>

Open: the three real landings, and the deploy.

## The symptom

Each lead lands work with a chain of git commands of its own. What has to exist at the end is `workflow-land`, packaged
beside `workflow-lock`, and this repo's `scripts/check`. `plans/land.md` has the user's decisions and the design, which
are settled; the points below fill it in. If one of them turns out wrong, say so in Findings and report it.

## What it does

**`scripts/check <commit>`**: everything was good at `<commit>`; check what has changed since, in the checkout it is
run in.
- It looks at the files that differ between `<commit>` and `HEAD` and runs only the steps those can affect. Without an
  argument it uses the merge base with `main`.
- Here: the lint and the tests for the paths `AGENTS.md` lists under Commands; `nix build .#claude-workflow` (no result
  link left behind) for `workflow/tools/` and `nix/claude-workflow.nix`. A change to `scripts/check` itself runs every
  step. Look at what else the flake's checks cover and which paths feed them.
- Each step takes its own lock with `workflow-lock --build`. It stops at the first failure and says which step failed.
- The exception in `LEAD.md` for "files no check reads" stays the lead's judgement, so the script has no case for it.

**`workflow-land <branch>`**, run by the lead from the main checkout:
1. Waits for any other landing in the same repo, with a lock file of its own. It must not hold a `workflow-lock`, since
   `scripts/check` takes those.
2. Stops before changing anything if: the branch doesn't exist or has no worktree; the worktree has uncommitted or
   untracked files; an agent is still in it (the harness locks an agent's worktree while it runs, and a process may
   have its directory there); the main checkout isn't on `main`; or the main checkout's index differs from `HEAD`. On
   12-10 a sync tool put an old index in place, and a merge on top of that could have undone recent work.
3. Rebases the branch onto `main` in its worktree. A conflict aborts the rebase, so the branch is as it was.
4. Runs `scripts/check` there and saves the log. The commit it passes is the branch's newest commit known to be good, if
   that is recorded, and otherwise the merge base with `main`. So when `main` brought in only notes since the worker's
   own run, nothing slow is repeated, and when it brought in code, the tests run again. With nothing changed since the
   recorded commit it doesn't run the check at all.
5. Fast-forwards `main` to the tested commit with `git merge --ff-only`. If `main` has moved, it goes back to step 3
   once, then stops.
6. Removes the worktree and deletes the branch with `git branch -d`.

**`workflow-land --check`**, run by a worker in its worktree before it reports: runs `scripts/check` the same way and
records the commit if it passes. It refuses uncommitted or untracked files, as the record is for a commit.

- The records and logs go under `${XDG_STATE_HOME:-~/.local/state}/workflow-land/`, separately for each repo. `.git` is
  synced between the user's machines, and a pass on one says nothing about the other's toolchain.
- Its last lines give the result and the log's path. The exit code says which it was: landed, conflict, check failed,
  not clean, agent still running, `main` moved twice, usage. List them in `--help`.
- The check's output goes to the log, with only the failing part printed, since the lead's context pays for it.
- TERM and INT stop the check and leave `main` untouched.
- A repo without `scripts/check` is refused with a line saying what is missing.

## What was ruled out, and how

- Running the check in a fresh worktree: the branch's own worktree keeps its build (`plans/land.md`, Design).
- Reusing a pass by tree hash alone: the lead commits notes to `main` all day, so nearly every rebase gives a new tree
  and would repeat the tests for nothing.

## What a good answer looks like

- A test script against scratch repos in a temporary directory, with its own `HOME` and `XDG_STATE_HOME` and a stand-in
  `scripts/check`. Never this repo. It covers each case the command stops on, with `main` and the branch unchanged
  afterwards; `main` moving once and twice during the check; two landings at once; a pass reused after a notes-only
  rebase and not reused after one that brings in code; TERM during the check. The nix build runs it, as it does
  `lock-test.sh`.
- `scripts/check` run for real on your branch, through the branch's `workflow-land --check`.
- shellcheck passes (`writeShellApplication` runs it), and `nix build .#claude-workflow` and the module checks pass.
- Don't land your branch. The lead lands it with the branch's own `workflow-land`, as the first of the three real ones.
  Say in the report how to run it from the branch before the deploy.

Don't install or deploy anything. Stop processes only by a PID you started, also inside the test script: on 12-10 a test
that looked for a process by name stopped the user's real one.

## Findings

- **What feeds the flake's checks**: the four Rust packages read `crates/`, `Cargo.*` and their files in `nix/`; the
  module checks read `nix/home-manager*.nix`, `nix/module-checks.nix` and the packages. A change to `crates/` gets the
  lint and the tests and no release builds of the packages: `LEAD.md` has those built before a deploy. A change to the
  nix files or to `flake.nix`/`flake.lock` gets `nix flake check`, which builds all of them.
  It takes 4 s when nothing is to be built.
- `flake.lock` isn't in `AGENTS.md`'s list for the lint and tests, but it picks the toolchain and the libraries;
  `.config/nextest.toml` sets how the tests run. The script counts both.
- `claude-code-patched` is not in the flake's checks, so its own files get a `nix build` of it. A `flake.lock` change
  doesn't: `AGENTS.md` has that checked before switching, and it shouldn't hold back other work.
- The harness's lock on a worktree names the session's process: `claude agent agent-<id> (pid <pid> start <start
  ticks>)`. It stays when the agent ends (seen by the lead on this one). So a lock whose process has gone counts as no
  agent, and with the process alive `land.sh` reads the agent's transcript: ended, working, or waiting on its own
  background work.
- **`finished` in an agent's `.meta.json`** is gone again once the agent is resumed (this worker's had been true and
  was absent after the lead's next message). How it behaves while an agent waits wasn't tested, and it isn't used.
- **Tasks that end without a notification with a final status** (687 transcripts on this machine): those stopped with
  TaskStop, and Monitors that reach their timeout, which get a "Monitor expired" event and no status. `land.sh` counts
  both as ended. `checkin.sh` now counts the first; it still reports an agent for an expired Monitor.
- agent-a7e7b7a06795d3bd4 never ran bfuy02m5f and bnymzk0b0. It printed another session's transcript, and `checkin.sh`
  matches the text. `land.sh` reads the fields Claude Code records (`backgroundTaskId`, `taskId`, `task_id`), which
  quoted text can't fill, so the two don't share the test. `checkin.sh` still lists that agent.
- Over all 687 transcripts `land.sh` says 653 ended, 18 waiting and 16 working. The 18 are mostly from 11-29 to
  12-02, with background commands whose end was never recorded. The 16 are this worker and agents that were interrupted
  or ran into a login or usage limit: those count as working, so such a branch is refused while the session lives,
  until the agent is resumed and ends its turn.

Decisions on what the brief leaves open:
- **After a stop the branch is as it was before the rebase whose check didn't pass.** When the check did pass and only
  the fast-forward didn't happen (`main` moved twice, or its checkout refused), the branch stays at the tested commit,
  so the next try uses that pass.
- **The failing part** of a check's output is what follows the last line starting with `== `, which `scripts/check`
  prints before each step; at most its last 60 lines.
- A signal that comes once the fast-forward has begun lets the landing finish.
- Logs and records older than 30 days are deleted.
- A branch that is already in `main` is only cleaned up, without a check. That finishes a landing whose cleanup was
  held back, which happens when a process is still in the worktree: the landing then counts, and the last lines say
  what is in the way.

Results (2026-12-10):
- `land-test.sh` passes on the machine and in the nix build (both test scripts together took 18 s there). Six copies of
  `land.sh` with one part broken each (undoing the rebase, the records, the landing lock, the index check, closing the
  lock for the check's children, killing a stubborn check) all fail it. The lock one passed at first, so the test now
  lands a second branch while the first check's process lives.
- With the corrections: `land-test.sh` has stand-in transcripts for an agent that works, has ended, was resumed, waits,
  stopped its own task, or has no transcript. On real ones, read-only: this worker was refused as working (exit 4),
  and ac25a78bb01575dad and a7e7b7a06795d3bd4 came out as ended. `checkin.sh`'s output lost only the line on
  ac25a78bb01575dad.
- The steps `scripts/check` picked for seven past commits, with a stand-in `workflow-lock`, were the expected ones.
- The branch's `workflow-land --check` passed at 17:58 on 13c5dee in 2 min 42 s, with every step run: lint, 1197 tests,
  flake checks, patched Claude Code.

## Steps

1. **`scripts/check`.** Files: `scripts/check`. Ends with: the steps it picks for a few past commits' file lists, and a
   run with nothing to check.
2. **`workflow-land` with its tests, packaged.** Files: `workflow/tools/land.sh`, `workflow/tools/land-test.sh`,
   `nix/claude-workflow.nix`, `nix/home-manager-workflow.nix` (its description names the tools). Exit codes: 0 landed or
   passed, 1 unexpected, 2 usage or something missing, 3 not clean, 4 agent still running, 5 conflict, 6 check failed,
   7 `main` moved twice, 130/143 stopped. Ends with: `nix build .#claude-workflow`, which runs shellcheck and the tests.
3. **The notes, then the real run.** Files: `workflow/README.md`, `docs/code.md`, this brief. Ends with: the branch's
   own `workflow-land --check` passing here.

Built by the worker: two steps write code, and the command and its tests are worked out together.
