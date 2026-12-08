# Brief: global stage 5: rule upkeep (`/reflect` labels, `/audit-rules`, a line budget)

Role: worker. Branch: `worktree-global-s5-upkeep` from `main`. Files it may touch:
`claude-config/skills/reflect/`, a new `claude-config/skills/audit-rules/`, `workflow/RULES.md` and
`workflow/LEAD.md` (only the budget line and what the skills need), this brief. These files are read by every
repo that uses the workflow (`AGENTS.md`), so change only what the stage asks.

## The symptom

`plans/global.md` stage 5 and decision 5:

1. `/reflect` labels each proposed rule **shared** or **project**, and sends shared ones to
   `workflow/RULES.md` here (by path `/home/norpie/repos/claude/workflow/RULES.md`, whichever repo it runs in),
   project ones to that repo's `AGENTS.md` or `LEAD.md`.
2. An `/audit-rules` skill that checks each rule against the session logs: has its incident come back since
   (the rule isn't working), does another rule contradict it, is it still needed (no sign of the failure in a
   long time, or a newer model that doesn't make the mistake). It proposes; the user decides.
3. A line budget for `RULES.md`, written in the file, that `/reflect` and `/audit-rules` respect. It is 164
   lines now (`LEAD.md` 190). Propose the number with your reason in the findings; default to the current
   length rounded up to 180.

## The evidence

- `claude-config/skills/reflect/` (the current skill), `claude-config/skills/install-workflow/` for the style
  of a user-level skill.
- Session logs: `~/.claude/projects/<project>/*.jsonl`; earlier reflections in `reflections/`.
- Each rule in `RULES.md` carries its incident (project and date), which is what `/audit-rules` searches for.

## What was ruled out, and how

Nothing tried yet.

## What a good answer looks like

`/reflect` run once for real on a session of this repo, showing a labelled proposal; `/audit-rules` run once
on this repo's logs with its report in the findings (proposals only, nothing applied). The skills' text
follows the user's writing rules. No Rust, so no lint or tests.

## Steps

1. **The budget.** `workflow/RULES.md` gets one line under its opening section giving its budget (180 lines)
   and what to do at the limit (merge or drop a rule before adding one); `workflow/LEAD.md` gets the same line
   with its own number (200). Check: `wc -l` under each budget, the line reads plainly.
2. **`/reflect` labels and routes.** `claude-config/skills/reflect/SKILL.md`: each proposed rule is labelled
   shared or project, with the test for each; shared ones go to `/home/norpie/repos/claude/workflow/RULES.md`
   (or the shared `LEAD.md`), project ones to the reviewed repo's `AGENTS.md` or `LEAD.md`; a proposal says
   the file's line count against its budget and what it would merge or drop to stay under. Check: the skill
   read through against the user's writing rules.
3. **`/audit-rules`.** New `claude-config/skills/audit-rules/SKILL.md` and `rules.py`: the script lists the
   rules of a file with their incident tags and line spans, and searches session logs (user, assistant text
   and tool results) since a date for given patterns, printing session, time, role and a snippet. The skill
   reads the rules, picks search terms per rule, runs the searches, and reports per rule: recurred,
   contradicted, possibly no longer needed, or fine; proposals only. Check: `rules.py` runs on `RULES.md` and
   on this repo's logs.
4. **Runs.** `/reflect` once on a session of this repo, from the worktree's copy, and `/audit-rules` once on
   this repo's logs; both outputs summarised in Findings, nothing applied. Check: the reflection shows
   labelled proposals; the audit report covers every rule in `RULES.md`.

Built by me: only step 3 has code (one small script), the rest is prose and runs, so a coder isn't worth it.

## Findings

All four steps done on `worktree-global-s5-upkeep`: budget `b109648`, `/reflect` `188e6a7`, `/audit-rules`
`11ae4b3`, runs below.

### The budget (step 1)

RULES.md 180 (was 164, 167 with the budget line), LEAD.md 200 (was 190, 191 now). Each is read whole at the
start of every session (RULES.md) or every lead (LEAD.md), so growth costs context in every repo. About ten
lines over today's length leaves room for one or two rules before something has to be merged or dropped,
which is what a budget is for. The audit below finds about three lines that could go, so 180 isn't tight. The
line is in RULES.md under Rules ("Line budgets"); LEAD.md's intro points to it.

### `/reflect` (step 2) and its run

The Output section now asks for each proposed rule to be labelled shared or project, with the test for each,
the target file by full path, a check that no existing rule already covers it, and the file's line count
against its budget. Shared and project changes after another repo's session are two branches.

Run on session `a0021873` (12-07 23:47 to 12-08 00:55: the `patch` spike and check-in timing), timeline from
the worktree's `timeline.py` into `/tmp/claude-1000/reflect-s5/`. Verdict: a good session. One worker
(`Patched Claude Code spike`, 00:08-00:23) reached its deliverable, three Haiku probes did one command each,
and the lead made 78 Bash calls itself. Proposals as the skill now writes them:

1. **shared**, `workflow/RULES.md` 81-82 (Writing): change "times from `date +%H:%M`" to "times in notes and
   logs from `date +%H:%M` run when writing them, never from memory". Incident: at 00:40 the lead found it had
   logged stage 3 at 00:41 without checking the clock; the commit says 00:36. The rule exists and was broken,
   so this is a rewording. RULES.md stays at 167/180.
2. **shared**, no new text: 23:48-00:03 the lead read a 350 MB binary itself (about 20 `grep`/`dd` calls)
   where RULES.md 144-145 sends read-only analysis to `triage`. The user was in the loop and each finding
   shaped the next question, so I'd leave the rule as is.
3. **project**, this repo's `AGENTS.md` (Project rules): "The installed Claude Code is
   `nix/claude-code-patched.nix`; its patches match one version, so check the version a `flake.lock` update
   brings before switching (`nix/claude-code-patches/README.md`)." Incident: 00:27, the lead checked this by
   hand before the nix change. Project, since it names this repo's files.

### `/audit-rules` (step 3) and its run

`claude-config/skills/audit-rules/SKILL.md` and `rules.py`. `list` names each rule with its line span and
incident tag; `search` greps every session of a repo and its worktrees, subagents included, leaving out
`<system-reminder>` blocks, with `--role` and `--exclude`. A search over all 37 lead sessions of this repo
and their agents takes under 2 s.

Run on this repo's logs from 11-24 to 12-08, shared rules (RULES.md, LEAD.md), excluding this agent. Rules
not listed were Fine or left no searchable trace (the lead's judgement rules weren't read for).

| File:lines | Rule | Verdict | Evidence |
| --- | --- | --- | --- |
| RULES 72-74 | Matching processes (stop by PID, no `pkill -f`) | Came back | in since 11-29 (`69e130a`); `pkill -f "tail -1"` 12-05 13:27 (`4f1b54bf/a79831d4`), `pkill -f "until \[ -s"` 12-05 16:06 (`4f1b54bf/a97526c8`) |
| RULES 126-136 | Waiting on your own long run (no loop on the task's end) | Came back, then no sign | in since 12-03 00:29 (`91cc48f`); 26 `until ... tasks/<id>.output; do sleep` loops 12-04 20:24 to 12-06 20:25 (`66392b62/aff0a4e4`, `4f1b54bf/a79831d4`, `a2a726f5`, `a97526c8`, `a2072ccd`, `a5875a0e`); none after the 12-07 rewrite, a window of one day |
| RULES 69-70 | Commits with explicit paths | Came back, harmless form | 24 commits from 12-05 as `git add <path> && git commit -m ...` (`d5b23cd5/a0189abf` 02:04-02:12); `git add -A crates` once |
| RULES 69-70 | Never a bare `git stash` | Maybe not needed | no use in the window; Claude Code's environment prompt now gives agents the same rule in more detail |
| RULES 64-65 | Full paths from a worktree | Maybe not needed | the harness's worktree note to agents says the same; no failure found (by reading, not grep) |
| RULES 122-125 | Message the lead at `main`, no `team-lead` | Fine | the one `team-lead` message (12-04 01:40, `66392b62/ad058a26`) is the incident; rule in at 11:01 that day (`4f29395`), none since |

No contradictions found between RULES.md and LEAD.md on a read-through.

Proposals, none applied:

1. **shared**, RULES 72-74: read and still broken. Add the case agents hit: "to stop your own waiting loop,
   stop its task (TaskStop) or its PID". Same line count.
2. **shared**, RULES 126-136: keep, and audit again after a week; the 12-07 rewrite may have fixed it.
3. **shared**, RULES 69-70: reword to "commit only the paths you changed (`git add <paths>` or `git commit --
   <paths>`)", which is what agents do and what the rule is for.
4. **shared**, RULES 69-70 and 64-65: drop "Never a bare `git stash`" and the worktree-paths bullet, since the
   harness now says both; saves about 3 lines (167 to 164 of 180). The harness text could change without
   notice, so the user decides.

### For the lead

- After landing, link `~/.claude/skills/audit-rules` to
  `/home/norpie/repos/claude/claude-config/skills/audit-rules` (as `reflect` is), and add `skills/audit-rules`
  to the list at `claude-config/skills/install-workflow/check.py:50`; that file is outside this brief.
- Both skills were tested from the worktree's copies; nothing was linked.
