# Brief: workflow-checkin names a lock's holder and a hung run, and a reminder after compaction

Role: worker. Branch: `worktree-checkin-holder` from `main`. Files it may touch: `workflow/tools/checkin.sh`, `workflow/tools/checkin-test.sh`, `workflow/tools/lock.sh` only to expose what checkin needs (read its queue and holder state; no behaviour change), and a new `claude-config/hooks/after-compact.sh`. Not `claude-config/settings.json` (the user has uncommitted edits in it; the lead registers the hook), and not the rule files.

## Where it stands

Done (22:47): all steps built and tested, live run clean; see Findings. The lead registers the hook (block in
Findings) and shortens LEAD.md's "Check-ins".

## The symptom

From the 12-15 to 12-21 reflection:

- Leads stopped running `workflow-checkin` after a compaction and swept by hand: coexist ran it 4 times in about 47 check-ins (a 26 min GPU hold, 12:36 to 13:02, passed as "nothing is stuck" at the 12:47 check-in); image-editor 24 of 133 (a coder hung on `rm -rf "$(cat …)"` from 19:26 to 20:16, a 13.5 min GPU hold unflagged at 13:01). The check-in rules (LEAD.md, "Check-ins", 44 lines) are read once and not again after the lead's context is compacted.
- Lock waits and hangs: constellation 12-16, a coder's test sat at 0% CPU from about 18:57 holding the build lock; the 19:01 and 19:16 check-ins flagged nothing and the user found it at 19:28. Later (21:28 to 22:04) an investigator waited 2117 s behind another repo's session and the lead guessed the wrong holder at 21:42. Hearth 12-16 21:23 to 22:03: a test with no timeout held the build lock 40 minutes.

## What a good answer looks like

1. **A run waiting on a lock for more than 10 minutes** is a line in `workflow-checkin`'s output naming the holder: the lock, who holds it (repo, command line, PID, time held, limit), and who waits (repo, command, time waited). The data is in `lock.sh`'s state; read it the way `workflow-lock status` does, or say why not.
2. **A hung holder**: a lock holder whose command tree has used no CPU for 10 minutes (sample `/proc/<pid>/stat` utime and stime over the tree twice, or keep a per-run last-seen file under the checkin state dir), flagged with the PID to stop. Not for holds of devices where idle is normal (a `--need` resource waiting on a human), so only for `--build` and `--first` holds; make that distinction in a test.
3. **A compaction reminder**: `claude-config/hooks/after-compact.sh`, for a `SessionStart` hook with matcher `compact`, printing as additional context: that check-ins in this repo run `workflow-checkin` first, every time; commit age is not a heartbeat; list timers with `CronList` and recreate the check-in if agents run and none exists; and the five or six lines of LEAD.md's Check-ins that matter after a compaction (read the file to pick them; keep it under 12 lines). It prints nothing in a session that isn't the lead's, if the hook input lets it tell (say how). List the exact `hooks` block for the lead to add.
4. Tests in `checkin-test.sh` for 1 and 2 (a fake lock state with a long wait; a holder with idle and busy process trees), and `bash -n` plus a run of the hook script for 3.
5. Used once for real before it reaches `main`: run the new `workflow-checkin` from the worktree against the live machine and show its output in Findings (it should print nothing if all is well).
6. `workflow-land --check` passes before the report.

## Not in scope

The shared agent-ended function, `workflow-land` changes, the rule-file edits (the lead shortens "Check-ins" afterwards, using this brief's result).

## Steps

What the lock state holds now (read from `workflow/tools/lock.sh`): in `$XDG_RUNTIME_DIR/workflow-locks/`, a
holder record `<lock>.<pid>.holder` (lock is `machine.lock`, `machine.gate`, `need-<name>.lock|.gate|.first`) and a
waiter record `<want>.<pid>.waiter` (want is `machine.lock` or `need-<name>.lock`, written once when the run first
has to wait, so its mtime is when the wait began; removed when it gets the lock). Both hold 7 lines: pid, start
ticks, repo, session, the wrapper's start time, options and command (`--build --need=gpu cmd ...`), the record's
time. There is no `workflow-lock status` command; `show_holders` in lock.sh is the only reader, and checkin.sh
already reads the holders the same way. The options line records the mode and `--need`s but not `--first` or
`--limit`, so checkin can't tell a hold's limit or a `--first` hold without step 1.

1. **lock.sh records `--first` and `--limit`** (file: `workflow/tools/lock.sh`). In the `describe_self` call, add
   `${first:+--first}` and `${limit:+--limit=$limit}` after the mode, so a record reads e.g.
   `--build --limit=30 cmd` or `--first --need=gpu cmd`. Nothing else changes. Check: `bash -n`, shellcheck, and
   `workflow/tools/lock-test.sh` run against the worktree's lock.sh (as the package does) passes.
2. **checkin.sh: a long wait names the holder** (files: `workflow/tools/checkin.sh`, `workflow/tools/checkin-test.sh`).
   For each live waiter record (pid and ticks match, as for holders) whose mtime is 10 or more minutes ago, one line:
   `lock: waited <W> min for <what>: <repo>, session "<s>", pid <p>: <command>; held by <repo>, session "<s>",
   pid <p>, <H> min of its <L> min limit: <command>` with `; held by ...` repeated for each live holder of that
   lock file (`<want>.*.holder`), `<what>` "the machine" for `machine.lock` and the name for `need-<name>.lock`,
   and `<L> min limit` as `no limit` when the hold has none. The limit comes from the options: `--limit=N` gives
   N, else `--first` none, else `--build` 20, else 60 (as lock.sh sets it). A holder that is itself waiting for
   another lock gets `, itself waiting` after its pid. With no live holder record: `; holder not recorded`.
   Commands cut to 160 characters as now. Tests in checkin-test.sh, using the existing `hold` helper and the
   `sleep 600` holder (a second `sleep 600` as the waiter's pid): a waiter of 12 minutes on `machine.lock` with a
   `--build` holder prints the line with both pids, `12 min` and `20 min limit`; with `--limit=30` in the holder's
   options, `30 min limit`; a `--first` holder on `need-gpu.lock`, `no limit`; a waiter of 5 minutes prints no
   such line. Check: the test script passes against the worktree's checkin.sh.
3. **checkin.sh: a hung holder** (same files). For each live holder pid that holds the machine (a
   `machine.lock.*.holder`) or has `--first` in its options, and is not itself waiting (`hold_waits`), sum utime,
   stime, cutime and cstime (stat fields 14 to 17) over the pid's process tree (its children by ppid, as
   `tree_of` in lock.sh). State lives in `$XDG_RUNTIME_DIR/workflow-checkin/cpu.<pid>.<ticks>`, one line
   `<cpu ticks> <epoch seconds since that value was first seen>`: missing or different value, write the current
   value with now; same value and seen 10 or more minutes ago, print
   `lock: hung? pid <p> holds <what> and its processes have used no CPU for <M> min: <repo>, session "<s>":
   <command>; stop it with kill <p>`. Remove state files whose pid and ticks no longer match a live process.
   A plain `--need` hold (no machine, no `--first`) is never checked. Tests: an idle `--build` holder, its state
   file rewritten to the current value 11 minutes ago, is flagged with its pid; the same with the state's value
   changed (the tree used CPU) is not, and the state's time is reset; an idle `--need=gpu` holder with the same
   old state is not flagged; a `--first --need=gpu` holder is. Check: test script passes; shellcheck clean.
4. **The compaction hook** (file: new `claude-config/hooks/after-compact.sh`, executable). Reads the hook input
   JSON on stdin. Prints nothing when `.agent_id` is non-empty (Claude Code 2.1.337 puts `agent_id` and
   `agent_type` in a hook's input inside a subagent), when `.cwd` is under a `/.claude/worktrees/` directory, or
   when the repo at `.cwd` (`git -C "$cwd" rev-parse --show-toplevel`) has no `AGENTS.md` or `CLAUDE.md` that
   mentions `workflow/RULES.md`. Otherwise prints `{"hookSpecificOutput":{"hookEventName":"SessionStart",
   "additionalContext":"..."}}` with at most 12 lines: check-ins here run `workflow-checkin` first, every time,
   acting on each line; commit age and a quiet transcript are not a heartbeat; `CronList` now, and with agents
   running and no check-in, create it (`*/15 * * * *`, prompt `Check-in: check on the running agents per
   ~/.claude/workflow/LEAD.md.`); then the notices since the last turn (a coder's finish notice goes to its
   worker unless the worker's branch has its commits; an agent's notice saying it waits on its coder means it is
   stalled), `review list`, no words to the user with nothing to act on; one timer, deleted once no agents run;
   re-read LEAD.md's Check-ins section when unsure. Check: `bash -n`, shellcheck, and runs with a lead's input
   (prints the JSON, `jq` parses it, under 12 lines of context), a subagent's (`agent_id` set: nothing), and a
   worktree cwd (nothing).
5. **Live run and check** (no code). Run the worktree's checkin.sh from the main checkout against the live
   machine and put the output in Findings; commit the notes; `workflow-land --check`.

Steps 1 to 4 write code and go to one `coder`, resumed step by step; step 5 is runs and notes and stays with me.

## Findings

All five steps are built (22:47). Commits on `worktree-checkin-holder`: d6c63bb (lock.sh records `--first` and
`--limit=N`), 4129fee and e11c8b1 (the waiter line, the limit read only from the leading options), 0e76de6 (hung
holder), 283c030 (header), 30c6adf (the hook).

- **Long wait** (good answer 1): `lock: waited 12 min for the machine: <repo>, session "<s>", pid <p>: <cmd>; held
  by <repo>, session "<s>", pid <p>[, itself waiting], held <H> min, limit 20 min: <cmd>`, one `; held by` per live
  holder of the lock the waiter wants, `no limit` for a `--first` hold, `; holder not recorded` with none. Read the
  way lock.sh's `show_holders` does (there is no `workflow-lock status` command). The limit is read from the
  record's leading options, which is why lock.sh now writes `--first` and `--limit=N` into them; older records
  (runs started before this lands) show the mode's default limit.
- **Hung holder** (2): holds of the machine (`--build`, `--quiet`) and `--first` holds are checked, plain `--need`
  holds not. I counted `--quiet` in, since it is a machine hold too and idle is no more normal there than in a
  build. The tree's utime+stime+cutime+cstime is kept in `$XDG_RUNTIME_DIR/workflow-checkin/cpu.<pid>.<ticks>`
  with the time first seen at that value; the same value 10 minutes later prints `lock: hung? pid <p> holds <what>
  and its processes have used no CPU for <M> min: ...; stop it with kill <p>`. So a hang shows at the first
  check-in 10 minutes after one that saw the run, at most two check-ins in. State of ended runs is removed.
- **Hook** (3): `claude-config/hooks/after-compact.sh` prints 10 lines of context. Lead or not: Claude Code 2.1.337
  puts `agent_id` (and `agent_type`) in a hook's input inside a subagent (found in the binary as
  `agent_id:…,agent_type:…` in the hook input builder), so a non-empty `agent_id` means a subagent; a cwd under
  `/.claude/worktrees/` or a repo whose AGENTS.md/CLAUDE.md doesn't name `workflow/RULES.md` also prints nothing.
  Runs: the main checkout's input prints the JSON (`jq` parses it); with `agent_id` set, and with a worktree cwd,
  nothing. The block for the lead to add under `hooks` in `claude-config/settings.json`:

  ```json
  "SessionStart": [
    { "matcher": "compact", "hooks": [ { "type": "command", "command": "\"$HOME\"/.claude/hooks/after-compact.sh" } ] }
  ]
  ```
- **Tests** (4): `checkin-test.sh` has 7 new cases for the wait line and 8 for the hung holder, all passing
  against the worktree's checkin.sh; `lock-test.sh` passes with the lock.sh change; shellcheck is clean on all four
  scripts (`nix shell nixpkgs#shellcheck`; shellcheck isn't in `nix develop`).
- **Live runs** (5), from the main checkout, the worktree's checkin.sh: at 22:47 two coexist `--build` cargo test
  holds were live; the run printed only housekeeping lines (the existing check), no lock line, and wrote
  `cpu.2846192.8522330` (26800 ticks) and `cpu.2875416.8526284` (12829). The next run, after both builds ended,
  printed no lock lines and had removed both state files.
