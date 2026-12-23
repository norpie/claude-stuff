# Brief: the notes repo's layout and how the workflow finds it (`notes` stage 2)

Role: worker. Branch: `worktree-notes-layout` from `main`. Files it may touch: `workflow/` (rules, templates,
`tools/`), `claude-config/` (agents, hooks, skills, `CLAUDE.md`, `settings.json`), the nix packaging of the
`workflow-*` tools if a tool is added, `briefs/notes-layout.md`, log lines in `plans/notes.md`. Not `crates/`: two
workers are in the hub there. Nothing outside this worktree: no `~/repos/notes`, no other repo, no
`~/.claude` edits (it links into the main checkout, which changes only when this lands).

## Where it stands

The layout (item 1) is written below, for the user's look (05:06). Steps and code follow.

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

## Findings
