# Brief: `workflow-lock` for the whole machine (`locks` stage 1)

Role: worker. Branch: `worktree-<name>` from `main`. Files it may touch: `workflow/tools/lock.sh`,
`workflow/resources.toml`, a test script beside `lock.sh`, `nix/claude-workflow.nix`,
`nix/home-manager-workflow.nix`, `nix/module-checks.nix`, `workflow/README.md`, `docs/code.md` (its lines on
`workflow-lock`) and this brief. `RULES.md`, `AGENTS.md`, `plans/` and `STATUS.md` are the lead's.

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

## Findings
