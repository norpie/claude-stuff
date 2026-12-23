# Brief: the orchestrator's data directory, table and rules (`orchestrator` stages 2 and 3)

Role: worker. Branch: `worktree-orchestrator-table` from `main`. Files it may touch: `workflow/ORCHESTRATOR.md`
(new), `claude-config/agents/orchestrator.md` (new), `workflow/tools/` (new scripts only, packaged as the
others are in `nix/claude-workflow.nix` and `nix/home-manager-workflow.nix`), `briefs/orchestrator-table.md`,
one log line in `plans/orchestrator.md`. The data directory itself, `~/.claude/orchestrator/`, outside git.
Not `workflow/RULES.md` or `workflow/LEAD.md`: the lead edits those after.

## Where it stands

Not started (03:40).

## What has to exist

Read `plans/orchestrator.md` first (decisions 1-7), then `briefs/done/slots.md` and `workflow/tools/slots.sh`.

The user wants to wake up and talk to a first orchestrator session, started in this repo, which knows every
project at a surface level and hands out worker slots. Two stages:

1. **The data directory** (`~/.claude/orchestrator/`; it moves into the coming notes repo later, so keep its
   path in one place):
   - `projects/<repo>.md`, one per repo using the workflow: path, what it is (a line), its milestones and state
     as its `STATUS.md` gives them, ready work, when last read. The repos: the 12 under `~/repos` with a
     `STATUS.md` (claude, coexist, constellation, hearth, image-editor, inference, keyboard, ky-components,
     media, seer, tuidom, xr), the work repos under `~/repos/dc/` and `~/repos/Leonida/tandem`
     (`briefs/notes-survey.md` section 1 lists them). Work repos are listed in their own section.
   - `table.md`: the priority table. Draft it from what the projects show and mark it a draft; say in your report
     what it rests on, and the lead posts it to the review queue for the user. The orchestrator never changes the table on its own (decision 1).
   - A refresh: one `reader` per repo over its `STATUS.md` (decision 6) is the model's way; a small script
     that lists the repos and the age of each `STATUS.md` is the mechanical part, if it helps.
2. **The rules and the agent**: `workflow/ORCHESTRATOR.md`, short (under about 80 lines): what the
   orchestrator owns (the table, the slots, starting and closing leads, the review queue posts), what it
   doesn't (a repo's own plan, its `main`), how it reads `workflow-slots status` and the daemon's advice, how it
   talks to leads (`ListAgents`, `SendMessage`), and lead lifetime (decision 2). Starting a lead unattended
   is stage 4 and unchecked: say how it is done by hand meanwhile. `claude-config/agents/orchestrator.md` is
   the agent definition (look at the others there for the shape).

## What a good answer looks like

A session started in this repo with "read workflow/ORCHESTRATOR.md" can say what each project has ready and
what the table says, from the data directory alone. Check that yourself with a `reader` given only
`ORCHESTRATOR.md` and the data directory.

## Findings
