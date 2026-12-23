# Brief: the orchestrator's data directory, table and rules (`orchestrator` stages 2 and 3)

Role: worker. Branch: `worktree-orchestrator-table` from `main`. Files it may touch: `workflow/ORCHESTRATOR.md`
(new), `claude-config/agents/orchestrator.md` (new), `workflow/tools/` (new scripts only, packaged as the
others are in `nix/claude-workflow.nix` and `nix/home-manager-workflow.nix`), `briefs/orchestrator-table.md`,
one log line in `plans/orchestrator.md`. The data directory itself, `~/.claude/orchestrator/`, outside git.
Not `workflow/RULES.md` or `workflow/LEAD.md`: the lead edits those after.

## Where it stands

Steps 1 to 4 are done; Findings has what was checked and what wasn't. The user has yet to agree the draft table.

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

## Steps

1. **`workflow-projects`** (`workflow/tools/projects.sh`, `projects-test.sh`, `nix/claude-workflow.nix`,
   `nix/home-manager-workflow.nix`), in the style of `slots.sh` (usage text, `die`/`bad_usage`, exit 2 on bad input):
   - The data directory is `${WORKFLOW_ORCHESTRATOR_DIR:-$HOME/.claude/orchestrator}`. This default is the only
     place the path is written; `workflow-projects --dir` prints it.
   - With no argument it lists every repo using the workflow: a directory under `${WORKFLOW_REPOS_DIR:-$HOME/repos}`
     with a `STATUS.md` and an `AGENTS.md` that contains `workflow/RULES.md`, or with a `STATUS.md` and a note in
     `projects/` (keyboard has no import line). It must also have a `.git` entry (directory or file), which leaves out
     the templates in `claude/workflow`. `find -maxdepth 4`, not following symlinks, pruning hidden
     directories, `node_modules` and `target`.
   - One line per repo, sorted by path: `<state>  <repo path>  status <local YYYY-MM-DD HH:MM>  read <same, or never>`.
     The state is `new` (no `projects/<basename>.md`), `changed` (`STATUS.md` modified at or after the note's
     minute) or `current`. The note's time is its line `Read: YYYY-MM-DD HH:MM` (local time); a note without a
     valid one counts as `changed`, read `never`.
   - A note whose repo wasn't found prints `gone  <note path>`. It writes nothing. A missing data directory
     makes every repo `new`.
   - Test: own temp directories, never the real ones: each of the four states, a missing or invalid `Read:` line,
     a repo without the import and without a note left out, a symlinked repo and a `.claude/worktrees/x` copy
     left out, a repo at depth 3 (`a/b/repo`), `--dir`, a missing data directory, a bad argument.
   - Packaged and tested in the package build as `workflow-slots` is.
   Check: shellcheck clean, and `workflow-lock --build nix build --no-link -L .#claude-workflow`.
2. **The data directory** (outside git): `projects/<repo>.md` and `table.md`, from each `STATUS.md`. The files
   total 40 KB, so the worker reads them itself this time. Check: `projects.sh` shows every repo `current`.
3. **`workflow/ORCHESTRATOR.md`** (under 80 lines) and **`claude-config/agents/orchestrator.md`**.
   Check: a `reader` given only `ORCHESTRATOR.md` and the data directory says what each project has ready and
   what the table says; its answers compared with the `STATUS.md` files.
4. The log line in `plans/orchestrator.md`, Findings, `workflow-land --check`.

Who builds: step 1 is a script with a test, so a `coder` builds it; steps 2 to 4 are notes and stay with the worker.

## Findings

- **The data directory** has 23 notes (12 personal repos, 11 work repos) and a draft `table.md`. Its content stays out of
  this file, since this repo is public. `keyboard` doesn't import the shared rules, so `workflow-projects` lists it only because
  it has a note.
- **What the draft rests on**: which repos have work approved without a look point, what is broken or stalled now, and how
  many stages each plan says can run at once. No repo was read deeper than `STATUS.md` and the running section of its
  plan. `STATUS.md` rarely says how many workers fit; the plans of coexist, constellation, hearth and media do, and
  their notes carry it under Limits.
- **`more_agents_fit` is null unless the daemon's answer is `spend`**, so decision 5's cap can't come from it on a
  normal day. The rules use the cap in `slots.toml` (8 while the file is missing) and treat `more_agents_fit` as a
  second limit during `spend`.
- **A lead has to run `workflow-slots take` itself**: the holder is the calling session, so the orchestrator can only
  tell it a number.
- **An orchestrator's message is no approval by the user**, so the rules ask for the user's go per repo before a lead is
  started, and the user opens the session until stage 4.
- **The check** (a `reader` given only `ORCHESTRATOR.md` and the data directory): it named each project's ready work and
  the table's order and shares, refused to act on the draft, and split three free slots by the table. It found four
  unclear points, fixed after it: whether an agreed table is also a go, work that has a start time, two rows that differed
  from their notes, and the wording on the work repos. It was not run again after those fixes.
- **Not tried**: `claude --agent orchestrator` as a live session, and a real slot handed to a real lead.
- **`land-test.sh` failed once** in four package builds, in code this branch doesn't touch: `the last line isn't a verdict
  matching 'NOT LANDED one \(exit 143\): stopped.*'`, with `workflow-land: line 1: 10055 Killed sleep "$poll"` printed
  after it. Another session's load run was on around then. The cause wasn't looked at.
