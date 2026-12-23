# Brief: the notes repo's layout and how the workflow finds it (`notes` stage 2)

Role: worker. Branch: `worktree-notes-layout` from `main`. Files it may touch: `workflow/` (rules, templates,
`tools/`), `claude-config/` (agents, hooks, skills, `CLAUDE.md`, `settings.json`), the nix packaging of the
`workflow-*` tools if a tool is added, `briefs/notes-layout.md`, log lines in `plans/notes.md`. Not `crates/`: two
workers are in the hub there. Nothing outside this worktree: no `~/repos/notes`, no other repo, no
`~/.claude` edits (it links into the main checkout, which changes only when this lands).

## Where it stands

Built and tested on `worktree-notes-layout`; every step is done. The landing waits for the user's answer on the layout
(posted to their queue with the three defaults below). After it lands, the migration needs the user's deploy first:
`workflow-notes` and the new `workflow-projects` and `workflow-checkin` come with the nix package. The rules and hooks are
live at once, through the links in `~/.claude`.

## What has to exist

Read `plans/notes.md` (decisions 1-6 are the user's), `briefs/notes-survey.md` whole, `briefs/done/notes-commit.md`,
then `workflow/RULES.md`, `workflow/LEAD.md`, `workflow/README.md`, the agent definitions in `claude-config/agents/`
and the tools in `workflow/tools/` that name `STATUS.md`, `plans/`, `briefs/`, `LEAD.md` or `AGENTS.md`.

1. **The layout, written up first** in this brief: the notes repo's path, one folder per project and the work repos'
   folder, what moves there from a code repo and what stays (`AGENTS.md`'s commands and project rules, `scripts/`),
   where images go (outside git, decision 2), how a project's folder is found from any checkout or worktree of it
   (the main checkout's basename is the survey's suggestion; a name clash between `~/repos/x` and `~/repos/dc/x`
   needs an answer), and what a repo with no `AGENTS.md` does. Then how the workflow loads everywhere without
   `/install-workflow` (survey section 5: a global import plus a hook for the per-project part is its suggestion;
   check the hook output limit rather than recalling it). Write the reasons beside each choice.
2. **Built so nothing changes until a repo moves.** Every rule, agent, hook and tool keeps working for a repo whose
   notes are still in it, and uses the notes folder once that folder exists. The 23 repos keep running as they are
   the day this lands; the migration (stage 3) is what moves them.
3. **Briefs written from worktrees**: stage 1 showed a worktree agent can commit in a second repo with `git -C`.
   Decide how workers, coders and the lead write and commit notes there (one commit per change, who commits, what
   happens when two agents commit at once) and put it in the rules.
4. **Tested** on a throwaway notes repo and a throwaway code repo under this worktree (environment variables or a
   test home, never the real `~/repos/notes` or `~/.claude`): a session start and a subagent start in a moved repo
   and in an unmoved one, the tools (`workflow-checkin`, `workflow-land`, `workflow-projects` and any that read
   notes) in both. The tools' own tests (`workflow/tools/*-test.sh`) pass.
5. **Line budgets**: `RULES.md` stays within 180 lines, the shared `LEAD.md` within 200.

**Look point:** the lead holds the landing until the user has looked at the layout (item 1), since it changes the
shared workflow for every repo. Report once item 1 is written, by `SendMessage` to `main`, then go on with 2-4.

Write your Steps before code; coders build them. `workflow-land --check` before reporting.

## Layout (item 1, for the user's look)

### Where a project's notes are

One git repo, `~/repos/notes`, on `main`, never pushed by agents. A project's folder has the same path in it as
the code repo has under `~/repos`:

```
~/repos/notes/
  .gitignore                      files/ and every image type
  claude/                         notes of ~/repos/claude
    STATUS.md
    LEAD.md                       optional: what the lead does differently in this repo
    PRIVATE.md                    optional: what every agent needs and the code repo must not hold
    plans/PLAN.md, plans/<id>.md
    briefs/<name>.md, briefs/done/
    files/<brief>/                images, recordings, dumps: beside the notes, outside git
  Leonida/tandem/
  dc/ky-group/ky-legal/           notes of ~/repos/dc/ky-group/ky-legal
  dc/mods/dc-utils/
```

- **The same path, not the basename.** The survey suggested the basename, which is unique today, but `~/repos/x`
  and `~/repos/dc/x` would then share a folder. With the path they can't, no lookup table is needed, and the work
  repos land in a folder of their own (`dc/`, decision 1) because they are in one already. The cost: moving a code
  repo to another folder means moving its notes folder too.
- **Found from anywhere in the repo**: `git rev-parse --git-common-dir` gives the main checkout from any worktree
  or subfolder, with symlinks resolved, and its path under `~/repos` gives the folder. `workflow-notes dir` prints
  it. A folder counts as a project's once it holds a `STATUS.md`, so `dc/` alone isn't one and a half-made
  migration doesn't switch a repo. A repo outside `~/repos` keeps its notes in itself.
- **Images** go in the project's `files/`, which git ignores, together with image types anywhere else. They stay
  next to the brief, so its links are short relative paths. A separate tree would need the same path rule again.
  They have no history and need a backup of their own; `git clean -x` in the notes repo would delete them.
- **Templates** aren't copied into each project: agents read them from `~/.claude/workflow/`, so they can't drift.

### What moves and what stays

| Moves to the notes folder | Stays in the code repo |
| --- | --- |
| `STATUS.md`, `plans/`, `briefs/`, and notes in kind (`reflections/`, `investigations/`) | `AGENTS.md` (with `CLAUDE.md` linked to it): what the project is, commands, project rules, shared resources |
| the repo's `LEAD.md` | `scripts/check` and `scripts/up` |
| device addresses, serials and work names out of `AGENTS.md`, into `PRIVATE.md` | `README.md`, `docs/` with the code map |
| probe scripts that belong to one brief | scripts that the code or its tests use |

Commands and project rules change with the code and are checked in the same landing, so they stay versioned with it.
`AGENTS.md` loses its import line and its "Read first" paragraph, which become shared text. Code that writes into
`briefs/` (seven of media's screenshot specs) needs a new output path in the migration.

**A repo with no `AGENTS.md`**: the session start says so. An agent then takes the commands from the build files
and its brief, and the lead writes `AGENTS.md` before it starts a first worker there. **A repo with no notes
folder** is a plain repo: the shared rules say which of them apply there, and nothing is planned or committed
unasked. It joins when the user asks for planned work: `workflow-notes init` makes the folder.

### How it loads without `/install-workflow`

1. **The rules: one import in the global `CLAUDE.md`** (`@~/.claude/workflow/RULES.md`). It reaches every session and
   subagent and survives compaction. Repos that still import the file load it once: Claude Code keeps one list of
   loaded paths over the global and project files (read in 2.1.337's code, tested in step 4). It also adds about
   14,000 characters to sessions in plain repos, which is the price of "everywhere" (decision 3).
2. **The project's part: a hook on `SessionStart` and `SubagentStart`** that prints the notes folder's path, which of
   `LEAD.md` and `PRIVATE.md` it has, how to commit there, and whether `AGENTS.md` is missing. It prints nothing for
   a repo without a notes folder. Both events accept added context.
   - A hook can't carry the rules themselves: output over 10,000 characters is saved to a file and replaced by a
     preview (`Cve=1e4` in 2.1.337), and `RULES.md` has 14,240. The hook's text is a few hundred.
   - A subagent's hook doesn't run again after its compaction, so `RULES.md` also says that `workflow-notes dir`
     prints the folder.
3. `/install-workflow` stays for `AGENTS.md`'s commands and `scripts/check`, which no global file can supply.

### Writing and committing there (item 3)

- **One checkout, on `main`, no branches or worktrees.** A brief is visible to everyone as soon as it is written:
  no rebase to hand a coder its spec, and a notes commit no longer makes a landing repeat its check.
- **Whoever writes a note commits it**, one commit per change: `workflow-notes commit -m "docs(claude): ..." <paths>`.
  Paths are relative to the project's folder. It takes a lock around `git add` and `git commit -- <paths>`, so two
  agents committing at once wait for each other instead of failing on `index.lock`, and neither takes the other's files.
- **One writer per file.** The brief is its worker's; a worker's coder reports by message; the lead messages a
  running worker instead of editing its brief. `STATUS.md` and `plans/` are the lead's. The check-in can't see two
  agents in one brief any more, so this has to be a rule; it will instead flag notes left uncommitted.

### Nothing changes until a repo moves

Every reader takes the notes folder if the project has one there and the code repo otherwise. An unmoved repo gets no
hook text, the same rules once, and commits notes on its branches as today. The migration needs the user's deploy
first, as `workflow-notes` and the new `workflow-projects` come with the nix package.

### For the user to decide (the defaults hold otherwise)

1. A repo without a notes folder stays plain until they ask for planned work there (default), or gets a folder at its
   first session.
2. Backup: `files/` is in no repo and the notes repo has no remote (default), or they name a place for both.
3. Sessions that aren't in bypass mode would ask before each write to the notes repo. Default: leave the permission
   settings alone; the alternative is `~/repos/notes` in `additionalDirectories`.

## Steps

Common to steps 1-3: the notes root is `${WORKFLOW_NOTES_DIR:-$HOME/repos/notes}`, the repos root
`${WORKFLOW_REPOS_DIR:-$HOME/repos}`. A repo's **main checkout** is the parent of `git rev-parse
--path-format=absolute --git-common-dir` when that ends in `/.git`, else `--show-toplevel`. It has **moved** when it
lies under the repos root (compare real paths) and `<notes root>/<its path under the repos root>/STATUS.md` is a file.
It is **unmoved** when not moved, and its main checkout has a `STATUS.md` and an `AGENTS.md` naming `workflow/RULES.md`.
Scripts follow the style of their neighbours (`projects.sh`, `projects-test.sh`): `set -euo pipefail`, `--help`, messages
as `workflow-notes: ...` on stderr, usage errors exit 2, sparse comments, shellcheck clean (the nix build runs it).

1. **`workflow-notes`**. Files: `workflow/tools/notes.sh`, `workflow/tools/notes-test.sh` (new), `nix/claude-workflow.nix`,
   `nix/home-manager-workflow.nix` (its description lists the commands).
   - `workflow-notes dir [<path>]` (default: the current directory) prints the notes folder of the repo holding
     `<path>`: moved, the folder in the notes repo; unmoved, the main checkout; otherwise nothing on stdout, a message
     and exit 1. For a path inside the notes root, it is the nearest folder upwards, below the root, with a `STATUS.md`.
   - `workflow-notes commit -m <message> <path>...` commits exactly those files in the notes repo. Relative paths are
     taken from the project's folder (`dir`); absolute ones may be anywhere in the notes root. Refused with exit 2 and
     nothing staged: no message, no paths, an unmoved repo (say its notes are committed with `git commit` on the branch),
     a path outside the notes root (`..` included), a directory, a path that neither exists nor is tracked, a path git
     ignores (say that `files/` and images stay outside git). A deleted tracked file is a valid path. Under an exclusive
     `flock` on `<notes root>/.git/workflow-notes.lock` (wait 30 seconds, then exit 1 with a message) it runs `git add -A
     -- <paths>` and `git commit -q -m <message> -- <paths>`, with paths taken literally (`GIT_LITERAL_PATHSPECS=1`).
     Nothing changed in the paths: a message and exit 1. Prints `<short sha> <message>` on success. Files staged by
     someone else stay staged and out of the commit.
   - `workflow-notes init [<path>]` starts the notes folder of a repo that has none. Refused with exit 2: outside the repos
     root, already moved, or the main checkout has a `STATUS.md` or `plans/` (say the migration moves those). Makes the
     notes repo if absent (`git init -b main`, a `.gitignore` with `files/` and `*.png *.jpg *.jpeg *.gif *.webp *.bmp
     *.mp4 *.webm`, one per line, committed). Writes `STATUS.md` (the headings of `workflow/STATUS.md` with the time from
     `date`, no comment and no entries), `plans/PLAN.md` (the introduction of `workflow/plans/PLAN.md`, no milestones) and
     `briefs/done/.gitkeep`, then commits them as `docs(<basename>): start the notes`, through the same lock. When git
     doesn't ignore `.claude/worktrees/x` in the main checkout, appends `/.claude/worktrees/` to `info/exclude` in its
     common git directory. Prints the folder.
   - `workflow-notes hook` reads a `SessionStart` or `SubagentStart` hook's JSON on stdin (`cwd`, `hook_event_name`) and, for a
     moved repo only, prints `{hookSpecificOutput: {hookEventName, additionalContext}}` with the text below. Anything else,
     bad input and every error included: no output, exit 0. Text, with `<dir>` the full folder and `<name>` its basename:
     `This project's notes are in <dir>, outside the code repo. STATUS.md, plans/, briefs/ and LEAD.md in the rules, the agent
     definitions, briefs and messages mean the ones there. Write them by full path, and commit each change with
     workflow-notes commit -m "docs(<name>): ..." <paths relative to that folder>. Images, recordings and dumps go in its
     files/<brief>/, which git ignores.` Then, each only when it holds: ` It has a LEAD.md, which the lead reads after the
     shared one.`; ` Read its PRIVATE.md before starting: details that must not go into the code repo.`; ` The code repo has no
     AGENTS.md: take its commands from the build files and your brief; the lead writes one before starting a worker.`
     (`AGENTS.md` or `CLAUDE.md` in the main checkout counts as having one.)
   - It has to run both as the nix package and as `bash ~/.claude/workflow/tools/notes.sh`.
   - Test, in temporary roots only and with a git identity of its own: each point above; `dir` from a subfolder, a worktree
     of the code repo and a symlink to it; two repos of the same basename at different paths; 20 `commit` runs started at
     once on different files, giving 20 commits of one file each. Added to `postBuild` beside the others.
   - Check: `workflow-lock --build nix build --no-link -L .#claude-workflow`.
2. **The readers**. Files: `workflow/tools/projects.sh`, `projects-test.sh`, `checkin.sh`, `checkin-test.sh`,
   `nix/claude-workflow.nix`.
   - `workflow-projects` also lists moved repos: each `STATUS.md` in the notes root whose path has a `.git` under the repos
     root, same depth limit, status time from the notes one. A repo found both ways is listed once, as moved. No other
     output changes, and nothing changes when the notes root doesn't exist. `--help` says so.
   - `workflow-checkin`: in a moved repo (`workflow-notes dir` gives something other than the main checkout; the package gets
     `workflow-notes` as it does `workflow-slots`; silent without it), one line for files in the project's folder that git
     sees as changed, new or deleted and that weren't written in the last 30 minutes (a deleted one counts at once):
     `notes: uncommitted in <folder>: <up to 5 files>[ and N more]; commit them with workflow-notes commit`. Update the header
     comment.
   - Check: the same nix build, with new cases in both tests for a moved repo; the existing cases unchanged.
3. **The hooks and the install check**. Files: `claude-config/settings.json`, `claude-config/hooks/after-compact.sh`,
   `claude-config/skills/install-workflow/check.py`.
   - `settings.json`: `bash "$HOME"/.claude/workflow/tools/notes.sh hook` on `SessionStart` (an entry with no matcher, beside
     the `compact` one) and on `SubagentStart`. By path, not by command name, since this file is live before the user's
     next deploy.
   - `after-compact.sh`: also speaks in a moved repo, found with `notes.sh dir` by the same path.
   - `check.py`: for a moved repo, look for `STATUS.md`, `plans/PLAN.md` and `briefs/done` in the notes folder, expect no import
     line, no `plans/TEMPLATE.md` or `briefs/TEMPLATE.md`, no import approval, and report `convert` for any of `STATUS.md`,
     `plans`, `briefs`, `LEAD.md` still in the code repo; an unmoved repo is checked as before. Drop the two `BASH_*` entries
     from `ENV` (the settings no longer set them). Report `user` when the global `CLAUDE.md` lacks the import. Update the
     docstring.
   - Check: `python3 -I check.py` on a moved and an unmoved scratch repo under `/tmp` with a `HOME` of its own; `after-compact.sh`
     fed JSON for both and for a plain repo; `jq . settings.json`.
4. **The text**. Files: `claude-config/CLAUDE.md`, `workflow/*.md`, `workflow/plans/`, `workflow/briefs/`,
   `claude-config/agents/`, `claude-config/skills/*/SKILL.md`. The import, where notes are, who commits them and how, what
   applies in a plain repo, the template without its import. Check: `RULES.md` within 180 lines, `LEAD.md` within 200; every
   mention of a notes path read again for both kinds of repo.
5. **Live**, no repo files but this brief: Claude Code with a `HOME` and `CLAUDE_CONFIG_DIR` of its own under `/tmp` and a
   local stub of the Messages API that records each request (the rig of `briefs/done/session-running.md`). A session start and
   a subagent start in a moved, an unmoved and a plain repo: `RULES.md` is in each request exactly once, the hook's text only
   in the moved repo's. `workflow-land`, `workflow-checkin` and `workflow-projects` in the moved and unmoved one.

Who builds: 1-3 a `coder`, as they are code to a spec. 4 stays with me, since the wording of rules is the design, and runs
beside 1-3 as it shares no files with them. 5 stays with me as it is runs.

## Findings

- **Commits**: `workflow-notes` cb1fb95 and 05a34d8; the readers 1c64331; the hooks b836c0a; `check.py` a4ca164; the text in
  "load the rules everywhere and keep notes in their own repo".
- **Live** (step 5; Claude Code 2.1.337 with its own `HOME` and a stub of the Messages API logging each request). Counts are
  copies per request, the same in the main session and in a `coder` started from it, which ran in a worktree:

  | Repo | `RULES.md` | `AGENTS.md` | hook text |
  | --- | --- | --- | --- |
  | moved | 1 | 1 | 1 |
  | unmoved (its `AGENTS.md` still imports the rules) | 1 | 1 | 0 |
  | plain | 1 | 1 | 0 |

  Also right for a `reader` in the moved repo. A session in no repo has the rules once (run before the hooks were in the
  settings). Not run live: a real compaction (`after-compact.sh` was fed JSON only), and any permission mode but bypass.
- **Tools** (the nix package, same scratch repos): in both, `workflow-land --check` and a landing passed and
  `workflow-projects` listed the repo. In the moved one, a notes commit after the check didn't make the landing check
  again, and `workflow-checkin` named a brief left uncommitted for 40 minutes. In the unmoved one, `workflow-notes commit`
  with a relative path is refused and names `git commit`.
- **Budgets**: `RULES.md` 180 lines, `LEAD.md` 197. To make room in `RULES.md`, wording was shortened throughout; one bullet
  went as a separate rule (read-only analysis goes to a `reader` or `explorer`) and is now a clause of "Delegating from a
  worker".
- **For the migration**: `.gitignore`'s `files/` matches a folder of that name anywhere in the notes repo, so a code repo
  whose path has a `files` folder in it couldn't have notes. None does today. `workflow-notes init` makes the notes repo with
  its `.gitignore` when there is none; it refuses a repo that still holds notes. A repo counts as moved as soon as its
  `STATUS.md` is in the notes repo, so that file goes last.
