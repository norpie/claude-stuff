# Brief: move every repo's notes into the notes repo (`notes` stage 3)

Role: worker, one session through every repo (decision 5). Branch: `worktree-notes-migrate` from `main`, for this
brief only. Outside this repo it may: create `~/repos/notes` and write in it; in each code repo under `~/repos`,
remove the notes files and edit `AGENTS.md` and `.gitignore`, committed on that repo's `main` in its main checkout.
Nothing else in a code repo: no code, no other branches, no worktrees, no history rewrite (stage 4).

## Where it stands

18 repos moved by 12-23 15:34, 4 skipped, this repo (`claude`) waits for the lead's go. The per-repo table under Findings says what is moved. A repo is done when `workflow-notes dir <repo>`
prints its folder in `~/repos/notes` and its own `main` has the commit `docs: move the working notes to the notes repo`.

The way a repo is moved (git only in plain `git -C <repo>` commands, as the harness refuses it in loops): recheck sessions
(`claude-hub watch`), worktrees, branches and status; list the tracked notes with `git ls-files`; copy with a script (images to
`files/<brief>/`, links rewritten, `STATUS.md` last); `workflow-notes commit`; `git rm`; edit `AGENTS.md`; commit there.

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

- **Skipped, checked 15:31** (they keep working with their notes inside):
  - `Leonida/tandem`: 14 worktrees of agents, 2 more under `Leonida/work`, about 45 unlanded branches.
  - `dc/ky-group/ky-bi`: a locked worktree on `worktree-redesign`, and `worktree-agent-a505f2afa862b225f`.
  - `inference`: branches `moe-branch-test`, `speed3-hcprefetch-rig`, `step-launches-hc-tail`; `AGENTS.md` has uncommitted changes.
  - `media`: the worktree `reflect-all-12-12-to-12-15` and a sync-conflict branch. Not looked at further, so its screenshot
    specs are still to be written up when it moves.
- **Choices**: `plans/TEMPLATE.md` and `briefs/TEMPLATE.md` are dropped (agents read the shared ones; `keyboard` keeps its
  own). The "Read first" paragraph goes, but what it said about the code (the code map, the design file) stays in `AGENTS.md`.
- **Moved** (files for git, images outside it, the code repo's commit). Every tracked file was checked to have arrived or to be
  one of the dropped ones; nothing untracked was in the folders. Nothing is pushed.

  | Repo | Files | Images | Commit |
  | --- | --- | --- | --- |
  | `dc/ky-group/ky-asset-management` | 36 | - | ac3a487 |
  | `dc/ky-group/ky-auth` | 4 | - | 0412d45 |
  | `dc/ky-group/ky-notify` | 4 | - | a0f7492 |
  | `dc/ky-group/ky-dev` | 4 + `PRIVATE.md` | - | 2b07c3c |
  | `dc/ky-group/ky-legal` | 28 | - | 4943699 |
  | `dc/ky-group/ky-commodity-exchange-new` | 33 + `PRIVATE.md` | - | df71eee |
  | `dc/mods/dc-utils` | 4 | - | e8eddc2 |
  | `dc/mods/dc-utils-extended` | 5 | - | 1c397a3 |
  | `dc/tools/dc-forums` | 4 | - | 07fba26 |
  | `keyboard` | 9 | - | e3c461e |
  | `ky-components` | 37 | - | 8e580b1 |
  | `constellation` | 32 | - | 3de5f1f |
  | `xr` | 30 | - | d632da4 |
  | `tuidom` | 48 | - | 048d069 |
  | `seer` | 43 | - | 4a22090 |
  | `coexist` | 53 | - | 71ec688 |
  | `hearth` | 155 + `PRIVATE.md` | 596, 62M | 840d73b3 |
  | `image-editor` | 315 + `PRIVATE.md` | 710, 321M | bbeed70 |

- **Size**: `~/repos/notes` is 402M on disk: about 10M of text, 397M in `files/`, which has no copy anywhere but the code repos'
  history. Stage 4 removes that history, so `files/` needs its backup settled first (the layout's default is none).
- **Also changed**: absolute links between moved projects now point into `~/repos/notes` (d97cf2a, 13 files); the K/Y contract
  link in the `AGENTS.md` of ky-auth, ky-notify and ky-commodity-exchange-new too. Loose images went to the folder of the
  brief whose name starts theirs (hearth: `files/conditions/` and `files/phone/` have no such brief). Eight compiled Python files
  in image-editor weren't carried over.

### Exceptions

- **image-editor's browser and GPU probes** (`briefs/*/run.sh` and the `.mjs`/`.py` beside them) name each other as
  `briefs/<name>/...` from the code repo's root, so they don't run from the notes folder as they are. Not run or changed.
- **Code that cites notes** as `briefs/...` or `plans/...` still does, in comments and `docs/`: ky-legal, ky-asset-management, seer,
  xr, tuidom (`docs/code.md` 41-43 still lists the folders), coexist, hearth, image-editor. The names still resolve in the notes
  folder, except hearth `docs/code.md` 527, 646-655, whose `briefs/*.png` shots are now under `files/<brief>/`.
- **tuidom's `.plans/`** (old roadmaps, git-ignored) stays in the code repo: the layout doesn't name it.
- **keyboard** keeps its old copies of the rules and agents, and `<...>` placeholders in `AGENTS.md`. The global import now
  loads the shared rules beside them.
- **seer's `AGENTS.md`** names `ky-components` in build steps; left, since the build needs that path.
- **Pointers in repos that haven't moved** to notes that have: ky-bi (`plans/PLAN.md` 47, `plans/binotify.md` 4, three done
  briefs) and inference (`plans/api.md` 4, two done briefs); outside the workflow, `dc/dc-notes/docs/tse-api.md` 321. Here:
  `plans/PLAN.md` 222 and `plans/tui.md` 258, to fix with this repo's move.
- **Addresses left in code**, for stage 4: ky-dev `devnet/check.sh` 14; ky-commodity-exchange-new `systemd/kyce-trial.env` 7
  and `scripts/trial-update` 32; ky-auth `systemd/ky-auth-guests.service` 15-17. They are working settings, so removing them
  needs a replacement. Only `docs/`, `scripts/`, `devnet/`, `systemd/` and `README.md` were searched.

### For the repos still to move

- `briefs/notes-migrate/copy.py` copies one repo's notes and `agents.py` edits its `AGENTS.md` (it needs an entry per repo in
  `READ` and `EDITS`); each says how it is called. The git steps are in "Where it stands". The session check is that line of
  `workflow-lead start <full path> --slots 1 --dry-run`.
- `claude`: the harness should refuse a worktree agent's git commands on its own main checkout, so the removal has to be a
  commit on this branch that the lead lands. `copy.py` reads the main checkout, so this brief lands first. The repo counts as
  moved once `STATUS.md` is in the notes repo, so the lead writes no notes between the copy and that landing.
