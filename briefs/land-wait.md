# Brief: workflow-land waits for a finishing agent and ends with a verdict line

Role: worker. Branch: `worktree-land-wait` from `main`. Files it may touch: `workflow/tools/land.sh`, `workflow/tools/land-test.sh`, `plans/land.md` (one log line). Not `workflow/RULES.md` or `workflow/LEAD.md`: the lead edits those after.

## Where it stands

Not started (2026-12-21 22:45).

## The symptom

From the 12-15 to 12-21 reflection (all repos):

- About 85 landings were refused with exit 4 because the agent still counted as running when the lead landed on its report instead of its finish notice: image-editor about 30, media about 30, hearth 19, constellation 5. Each cost the lead a retry turn at about 150k context. In image-editor 53 of 60 workers sent "done" by `SendMessage` about 10 s before their turn ended, so the window is seconds.
- Agents and leads pipe the output (`workflow-land x | tail`), which hides the exit code. Coexist logged a failed landing as success on 12-20 at 16:55 (`rc=6`), and image-editor on 12-19 at 13:11 and carried "the script is wrong" through two compactions. The script does exit non-zero.

## What a good answer looks like

1. **Wait instead of refusing**, only for the case where the agent is still *working* (`land.sh` already tells working from waiting-on-its-own-background-work and from ended: `agent_state`, about line 219). Poll about every 5 s up to 5 minutes (`WORKFLOW_LAND_WAIT_SECONDS`, for tests; `--no-wait` for the old behaviour), print one line when it starts waiting and one when it stops. If the agent ends, go on to landing. If the time runs out, exit 4 as now, with the line saying it waited. An agent that waits on its own background work (the long case) and a plain process left in the worktree still exit 4 at once: those don't end in seconds.
2. **A verdict as the very last line printed**, to stderr like `say`: `workflow-land: LANDED <branch> at <sha>` on exit 0 (and for `--check` passing: `workflow-land: CHECK PASSED <sha>`), and `workflow-land: NOT LANDED <branch> (exit N): <short reason>` on every other exit, including signals. Nothing prints after it, so `| tail -1` shows it. Update the `--help` text and its exit-code table.
3. **Tests** in `land-test.sh`: an agent that ends within the wait (landing goes ahead), one that doesn't (exit 4 after the wait), `--no-wait`, a waiting-on-background agent (immediate 4), the verdict line as the last line for each of exits 0, 3, 4, 5, 6, and under `| tail -1`.
4. Used once for real before it reaches `main` (RULES.md, "a script the workflow runs"): land a trivial branch of this repo with it from a scratch worktree, and put the run in Findings.
5. `workflow-land --check` is for repos with `scripts/check`: this repo has one; run it before reporting.

## Not in scope

The shared agent-ended function across `land.sh`, `watch.sh` and `checkin.sh` (a later item). Changes to the rule files.

## Steps

<The worker writes these before any code.>

## Findings

<The worker fills this in.>
