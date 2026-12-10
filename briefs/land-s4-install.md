# Brief: new repos get the landing scripts (`land` stage 4)

Role: chore. Branch: your worktree's, from `main`. Files it may touch: `claude-config/skills/install-workflow/SKILL.md` and
`check.py` beside it, `workflow/AGENTS.md` (the template), `workflow/README.md` and this brief.

## Where it stands

Done and committed; `workflow-land --check` result below.

## What has to exist

1. **`/install-workflow` writes `scripts/check`**, in section 2 after the commands are filled in, from those commands: the
   contract and shape of this repo's `scripts/check` (point to it and to ky-legal's,
   `/home/norpie/repos/dc/ky-group/ky-legal/scripts/check`, as the examples). Where a copy of the project runs that the lead
   keeps current, also `scripts/up`, with `/home/norpie/repos/dc/ky-group/ky-bi/scripts/up` as the example. The scripts are
   run once through `workflow-land --check` on a branch and landed with `workflow-land <branch>`. Section 3 (converting)
   does the same, and drops the repo's own landing steps.
2. **The template `AGENTS.md`** has the rows for `workflow-land --check`, `workflow-land <branch>` and, marked optional,
   `scripts/up`, worded as in this repo's and ky-legal's `AGENTS.md`.
3. **`check.py`** reports `missing scripts/check` (and one that isn't executable), `missing` when `AGENTS.md` doesn't name
   `workflow-land`, `convert` for a `scripts/up.sh`, and `user` when `workflow-land` isn't on PATH. Update its docstring if a
   kind's meaning changes.

## Checks

- `check.py` on this repo, ky-legal and tandem: no new line. On a repo without the scripts (a scratch one made in a
  temporary directory): the new lines. It must not write anything: don't pass `--approve-import`.
- With everything committed, `workflow-land --check` in your worktree passes.
- Don't land the branch.

## Findings

- `check.py` now reports `missing scripts/check`, `missing scripts/check isn't executable`, `missing` when AGENTS.md lacks
  `workflow-land`, `convert scripts/up.sh`, and `user workflow-land not on PATH`. Docstring updated.
- SKILL.md section 2 has a "landing scripts" paragraph (scripts/check from the commands, scripts/up where a copy runs, landed
  through `workflow-land`); section 3 gets a step that drops the repo's own landing steps. Template `workflow/AGENTS.md` has
  the three rows (`scripts/up` marked optional); `workflow/README.md` has a `scripts/up` row and an adoption step.
- `check.py` output (same before and after) on this repo, ky-legal and tandem: only `drift plans/TEMPLATE.md ...`, plus
  `approve` for this worktree path. No new line. Scratch repo with AGENTS.md (import only) and an empty `scripts/up.sh`:
  the missing-workflow-land, missing scripts/check and convert scripts/up.sh lines; with a non-executable `scripts/check`: `isn't executable`.
  The `user` line wasn't triggered (`workflow-land` is on PATH here). `--approve-import` not used.
