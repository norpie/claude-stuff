# Brief: `workflow-lock` for the whole machine (`locks` stage 1)

Role: worker. Branch: `worktree-<name>` from `main`. Files it may touch: `workflow/tools/lock.sh`,
`workflow/resources.toml`, a test script beside `lock.sh`, `nix/claude-workflow.nix`,
`nix/home-manager-workflow.nix`, `nix/module-checks.nix`, `workflow/README.md`, `docs/code.md` (its lines on
`workflow-lock`) and this brief. `RULES.md`, `AGENTS.md`, `plans/` and `STATUS.md` are the lead's.

## Where it stands

16:46: all three steps are done and checked on the branch; nothing is deployed. Left for the lead: the wait past 2
minutes in a lead's own Bash call, the deploy, and the notes and commands that follow it.

## The symptom

`workflow-lock` queues one repo's sessions only. What has to exist at the end is the command in `plans/locks.md`,
Design: `--build`, `--quiet`, `--load`, `--need`, `--first`, the holder file and the registered names. Read that
section and Decisions first; they are settled. Stage 1's items up to the deploy are yours.

## The evidence

- The present script: `workflow/tools/lock.sh`, packaged by `nix/claude-workflow.nix`. Its form without options must
  work as before, since other repos use it.
- The stress test that outlived its script: `briefs/done/timing-tests.md`, Findings.
- Tandem's lock, with the hand-started run going first: `/home/norpie/repos/Leonida/tandem/tools/gpu-lock.bash` (read
  only). Its comments record a waiter passed over for 16 minutes because it polled, which `--first` mustn't bring back.

## What was ruled out, and how

- Wrappers around `cargo` and a Bash hook: the user's decision, with the figures, in `plans/locks.md`.
- Letting children inherit the lock's descriptor, as the present script does: an adb server or a Gradle daemon would
  keep the lock.

## What a good answer looks like

- A test script that runs each check in Stage 1 against a temporary `XDG_RUNTIME_DIR` and its own resource list, never
  the real locks: a waiting quiet run goes before new builds, builds run side by side, nesting, the refusals (from
  inside a lock, an unregistered name), `--first`, exit codes, SIGINT and SIGTERM reaching the command, and a killed
  holder freeing the lock with no stale holder shown. It is run by the nix build where the sandbox allows it.
- `--load` tried for real once, with two busy loops under `timeout` for a few seconds and a short limit: nothing left
  in the scope afterwards. Two loops, no more: other sessions are working on this machine.
- What a Bash call does when it waits past the 2-minute default in a subagent (yours is one). The lead tries its own.
- `nix build .#claude-workflow` and the module checks pass. One real build in this repo run through the branch's
  script, which is the use the rules ask for before a script lands.
- The holder's session should be a name or id another agent can message. Say in Findings what the environment of a
  Bash call offers for that.

Don't install or deploy anything, and don't touch the phone or `/tmp/note20.lock`.

## Steps

1. **The script.** Files: `workflow/tools/lock.sh`, `workflow/resources.toml`. Ends when shellcheck passes and each
   form runs by hand against a temporary `XDG_RUNTIME_DIR`.
   - A first argument that isn't an option runs the present code unchanged: xr's `record.py` relies on its `exec`.
     From inside one of the new locks it is refused unless the repo's lock is already held.
   - The new forms stay as the command's parent, hold the locks on descriptors closed for the command, pass HUP,
     INT, TERM and QUIT on and exit with its status. The command gets SIGTERM if its `workflow-lock` is killed
     (`setpriv --pdeathsig`), so a SIGKILL doesn't leave it running without the lock.
   - The machine is two files. Everyone takes `machine.gate` alone, then `machine.lock` (shared for `--build`, alone
     for the others), then lets go of the gate. The kernel serves exclusive waiters in order, so a build that comes
     after a quiet run waits behind it.
   - A named resource is `need-<name>.gate`, `.lock` and `.first`. Ordinary waiters queue on the gate. A `--first`
     one takes `.first` and waits on the lock itself; whoever heads the gate's queue hands the lock back if `.first`
     is held, keeps its place, and waits on `.first`. All waits block; nothing polls. `--first` without `--need` is
     refused, and it doesn't affect the machine's queue.
   - What is held is in `WORKFLOW_LOCKS` as `pid:start ticks:what`, and an entry counts only while that process
     lives, so a daemon left by a command doesn't believe it still holds the lock.
   - From inside the machine's lock: `--build` runs at once; `--quiet`, `--load` and a name not held are refused.
     From inside a named resource only: the machine may still be taken (it comes last), another name may not.
   - A holder file for each holder, `<lock>.<pid>.holder`, shown only while its process lives. The session is the name in
     `~/.claude/sessions/$CLAUDE_PID.json`.
   - `--load`: `systemd-run --user --scope` with `RuntimeMaxSec=180` and a 5 s stop timeout, the scope stopped when
     the command ends. SIGTERM stops the scope at once, since a stopped Bash call is killed about a second after it
     (Findings). `WORKFLOW_LOCK_LOAD_SECONDS` can only shorten the limit.
2. **The test script and the package.** Files: `workflow/tools/lock-test.sh`, `nix/claude-workflow.nix`. Ends with
   `nix build .#claude-workflow` having run it, and 10 runs in a row passing. It waits on states (a blocked `flock`, a file),
   not on times. The scope check is a separate argument, since the sandbox has no systemd.
3. **Real runs and notes.** Files: `workflow/README.md`, `docs/code.md`, `nix/home-manager-workflow.nix` if its text is out
   of date, this brief. Ends with the `--load` run, the long wait in a Bash call, one real build through the
   script, and the module checks.

Built by the worker: one script and its test, and the rest is runs.

## Findings

- 16:13, what a Bash call offers for the holder's name: `CLAUDE_PID`, and `~/.claude/sessions/$CLAUDE_PID.json` has the
  session's `name`, which is the address `SendMessage` takes. `CLAUDE_CODE_SESSION_ID` is an id a session may not look
  up. A subagent's call carries its lead's values, and messages to a subagent go to its lead anyway; nothing in the
  environment names the subagent, so the holder file adds the worktree.
- 16:13, stopping a background Bash call (TaskStop) sends SIGTERM, then SIGKILL between 1 and 2 seconds later.
- 16:13, xr is the one other repo found using the form without options (`AGENTS.md`, `tools/record.py`).
- 16:38, the test script passed 10 times in a row (3 to 4 s each) and passes in the nix build's sandbox. Seven faults
  put into the script one at a time were each caught: no gate, a waiting `flock` outliving its parent, a command
  outliving its killed holder, `--first` ignored, the command inheriting the lock, SIGINT left ignored, a stale
  `WORKFLOW_LOCKS` believed.
- 16:39, `--load` for real, two busy loops under `timeout`: stopped at a 3 s limit (exit 143), after a command that
  left them running, and after SIGTERM followed by SIGKILL a second later. Each time no loop and no scope was left.
- 16:40 to 16:44, a Bash call in a subagent waiting behind a 270 s quiet run. With the default timeout it moved to
  the background at 120 s, went on waiting, ran its command and reported exit 3. With a 15 minute timeout it stayed
  in the foreground for its 150 s wait. Nothing was cut off, so subagents don't need a higher default.
- 16:45, `lock.sh --build nix develop -c cargo build -p claude-usage` with the real runtime directory: built, exit 0, no holder
  file left.

## Left open

- If only the `workflow-lock` process of a `--load` run gets SIGKILL, with no SIGTERM before it, the lock is freed at
  once but loops in the scope run on until the limit (3 minutes at most). Read from the code, not tried. A stopped
  Bash call sends SIGTERM first, which is covered.
- Two points the plan's Design doesn't spell out: the form without options is refused inside the new locks (a
  build waiting for a repo's lock, and that lock's holder waiting to build behind a quiet run, would deadlock), and
  `--quiet` or `--load` is allowed inside a command that holds only a named resource, since the machine comes last.
- `--first` doesn't move a run ahead in the machine's queue: a title run started by hand with `--first --need gpu --build`
  gets the card next, then waits its turn behind a waiting quiet run.
