# Plan: `patch`, a patched Claude Code (2026-12-08)

PLAN.md's `patch`: a Claude Code built by nix from the official binary with small patches of our own, first to
stop "waiting on its own background work" notices from starting a lead turn.

## Where it starts

- Claude Code 2.1.332 comes from nixpkgs (`claude-code`, source `claude.zst`), installed by
  `~/repos/nix/hosts/common/core/dev.nix`. The program is a 402 MB Bun single-file executable,
  `bin/.claude-wrapped`, behind a bash wrapper; its JS is embedded as readable text, and each fragment searched
  for appears in two regions of the file (around 168–178 MB and 331–346 MB), perhaps source and a bytecode
  cache.
- The notice: `zUn` (around byte 345856857) builds a subagent's task notification. When `pPe(task)` is true
  (the agent is backgrounded, completed, and has a `monitor:`, `workflow:` or, under the flag
  `tengu_concurrent_shore` (default on), `bash:` keepalive), the summary is "is waiting on its own background
  work". Only `(vit({...})||qo)&&{shouldQuery:!1,handbackPointer:!0}` keeps a notification from starting a
  model turn. No setting, env var or hook event drops it (12-07 search; hook events include `SubagentStop`,
  `TaskCompleted`, `TeammateIdle`, `Notification`).
- Cost (PLAN.md's Later entry, 12-06; reflection 12-03): 36 of 63 notifications on 12-03 gave a lead turn
  saying only that a worker waited; each wake re-reads the lead's whole context.

## Decisions

1. **The exit (default, 12-08).** The user's sessions run the patched Claude Code from nix, and a worker that
   ends its turn on its own background work doesn't start a lead turn; its final notice still does.
2. **Patches fail loudly (default).** Each patch names the fragment it replaces and the build fails unless it
   finds it the expected number of times, so an update breaks the build instead of shipping a stale patch.
3. **Local use only (default).** The patched build is for the user's machines, not published.

## Stages

1. **Spike** (done). Find how the binary loads its JS (which copy runs; whether a bytecode cache
   is checked against the source), build a nix package in this repo that applies same-length patches with
   the counts checked, and show a harmless patch take effect. Exit: the nix-built binary shows the change.
   Brief `briefs/done/patch-s1-spike.md`.
   - [x] which copy runs, and whether editing it is enough
   - [x] nix package with checked patches
   - [x] harmless patch seen to take effect
2. **The waiting notice** (done, same brief). A patch so a waiting notice is queued for the parent
   without starting its turn, checked live: a lead started from the patched build, a worker that ends its turn
   on a short background job, the lead not woken until the job ends and the worker reports. Exit: that run.
   - [x] patch
   - [x] live check
3. **Install and upkeep** (done). The patched package exported from this flake and used by `~/repos/nix` in place of
   nixpkgs' `claude-code` (a deploy action for the user), and notes on redoing the patches after an update.

## Left open

- Mars runs the patched build only after its own switch (`dev.nix` is common to both hosts).
- A worker that reports while its own background work runs now reports quietly; parked unless it happens.

## Log

- 2026-12-08 00:07 Planned; stages 1–2 to a worker (`briefs/done/patch-s1-spike.md`).
- 2026-12-08 00:26 Stages 1–2 landed (`nix/claude-code-patched.nix`, `nix/claude-code-patches/apply.py`,
  `.#claude-code-patched`). Bun runs a module's bytecode without checking it against its source, so the patcher
  zeroes the bytecode pointer of each patched module (startup +90 ms). Live check on Haiku: the waiting notice
  queued without a turn (3 model requests against 4 unpatched), the final report still woke the parent. Known
  cost: a worker that reports while its own background work still runs now reports quietly. Lint, 1092 tests
  and `nix flake check` passed on the branch. Details in `briefs/done/patch-s1-spike.md`.
- 2026-12-08 00:36 Stage 3: `~/repos/nix` `fe42def` installs `claude-stuff`'s `claude-code-patched` in place of
  `claude-code` (`hosts/common/core/dev.nix`). Its pending `flake.lock` update keeps nixpkgs at claude-code
  2.1.332, and the system evaluates with this repo overridden in (`claude-code-patched-2.1.332`, no stock copy).
  Waits on the user's flake update and switch.
- 2026-12-08 00:39 Switched by the user; the lead restarted on `2.1.332 (CC, patched)`. Same test in the lead
  before and after (a Haiku subagent backgrounds `sleep 45` and ends its turn): unpatched, two lead turns (the
  waiting notice, then "done"); patched, one turn that carried both notices. Exit met but for the upkeep notes.
- 2026-12-08 00:41 Upkeep notes in `nix/claude-code-patches/README.md`, code map entry; closed.
- 2026-12-10 16:00 A third patch, `agent-window`: an agent definition's `autoCompactWindow` sets the agent's window
  where Claude Code only let it lower the inherited one (which is why the 250k Opus window of 12-09 took the workers
  to 217k too). `agentWindow` in the hub and self-compact mods follows the same rule. Checked with a stub API, the
  session at 150000 and everything on Opus; `effectiveWindow` in the debug log, which is the window less 20k:

  | Agent | Before | After |
  | --- | --- | --- |
  | definition 300000 | 130k | 280k |
  | `general-purpose` under it | 130k | 280k |
  | definition 100000 | 80k | 80k |
  | `general-purpose`, no definition window | 130k | 130k |

  Lower the lead's window in `claude-config/settings.json` only after the switch: on the old build it would lower
  the agents' too, and the app would show them at 317k.
- 2026-12-10 16:08 Switched on jupiter (the installed build has the patch). The Opus window is 250k again, so leads
  compact at 217k and our agent types, at 350k in their definitions, at 317k. Built-in agents on Opus follow the lead.
  Mars needs its own switch before it gets this setting, or its Opus agents drop to 217k too.
- 2026-12-16 15:46 A fifth patch, `waiting-child-keepalive`: a worker waiting on a coder still woke the lead. When
  the coder backgrounded its tests, its waiting notice marked it notified, `Fe` then dropped the worker's
  `agent:` keepalive, and the worker's next turn end reported "finished" (media, 12-16: four such lead turns for
  one worker in 40 minutes). Live check, two scratch sessions with W starting C on `sleep 60`: old build, a
  "W finished" turn at 6 s and C's report sent to the parent, W never reporting; new build, one turn, W's DONE.
  Evidence in `/tmp/claude-wakes/evidence/`.
