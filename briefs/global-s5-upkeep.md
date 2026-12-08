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
