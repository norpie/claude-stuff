# Brief: workflow-checkin names a lock's holder and a hung run, and a reminder after compaction

Role: worker. Branch: `worktree-checkin-holder` from `main`. Files it may touch: `workflow/tools/checkin.sh`, `workflow/tools/checkin-test.sh`, `workflow/tools/lock.sh` only to expose what checkin needs (read its queue and holder state; no behaviour change), and a new `claude-config/hooks/after-compact.sh`. Not `claude-config/settings.json` (the user has uncommitted edits in it; the lead registers the hook), and not the rule files.

## Where it stands

Not started (2026-12-21 22:45).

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

<The worker writes these before any code.>

## Findings

<The worker fills this in.>
