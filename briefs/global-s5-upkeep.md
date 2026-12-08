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

<The worker's spec, before any code.>

## Findings
