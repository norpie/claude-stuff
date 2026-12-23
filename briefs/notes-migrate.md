# Brief: move every repo's notes into the notes repo (`notes` stage 3)

Role: worker, one session through every repo (decision 5). Branch: `worktree-notes-migrate` from `main`, for this
brief only. Outside this repo it may: create `~/repos/notes` and write in it; in each code repo under `~/repos`,
remove the notes files and edit `AGENTS.md` and `.gitignore`, committed on that repo's `main` in its main checkout.
Nothing else in a code repo: no code, no other branches, no worktrees, no history rewrite (stage 4).

## Where it stands

Not started.

## What to do

Read first, in one turn: `plans/notes.md` (decisions), `briefs/done/notes-layout.md` (the layout, "What moves and
what stays", "For the migration" under Findings), `briefs/notes-survey.md` (the repos and their sizes), and
`workflow/tools/notes.sh` (`workflow-notes`, installed).

1. **The list.** Every repo that runs the workflow (the survey's 23: 12 under `~/repos`, 10 under `~/repos/dc/`,
   `Leonida/tandem`); check it against `workflow-projects` and what the repos hold now. Order: the small ones first,
   this repo (`claude`) last.
2. **Before each repo**, skip it (and say why in Findings) when:
   - a session runs in it (`workflow-slots status`, `ListAgents`, and the hub's session list via `claude-hub watch`
     or `workflow-lead start <repo> --dry-run`'s session check);
   - it has worktrees or unlanded branches (`git worktree list`, `git branch`), since their notes changes would be
     lost;
   - it has uncommitted changes to the files that move.
   For `claude` itself, the lead is running: message the lead (`SendMessage` to `main`) before it, and wait for its go.
3. **Moving one repo:**
   - Copy into `~/repos/notes/<its path under ~/repos>/`: `plans/`, `briefs/` (with `done/`), the repo's `LEAD.md`,
     notes in kind (`reflections/`, `investigations/`), and `STATUS.md` **last**, since the repo counts as moved once
     that is there. Images, recordings and dumps (anything git in the notes repo ignores) go to `files/<brief>/`
     beside them with their links updated, outside git; check with `git status --ignored` that nothing was dropped.
   - Commit in the notes repo with `workflow-notes commit` (`init` makes the notes repo itself the first time).
   - In the code repo: `git rm` the moved files, take the import line and the "Read first" paragraph out of
     `AGENTS.md`, move device addresses, serials and work names from it into the notes folder's `PRIVATE.md`, and
     commit with explicit paths: `docs: move the working notes to the notes repo`.
   - Check: `workflow-notes dir` from the repo prints the notes folder, and its `STATUS.md` is there.
4. **Exceptions** to write up, not fix in code: media's screenshot specs that write into `briefs/` (name the
   files and lines for its lead); `keyboard`, an unconverted copy (move its notes; leave its own rule copies); any
   repo where a step doesn't fit the layout.

Keep Findings current per repo (moved, skipped and why, sizes), so a restart can carry on. Then report: repos moved,
skipped with reasons, the notes repo's size, and what's left for stage 4.

## Findings
