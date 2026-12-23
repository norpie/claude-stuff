# Lead and workers: a workflow template

Templates for running Claude Code in a repo as one lead session with a few subagents, taken from tandem
(`~/repos/Leonida/tandem`) and stripped of what is specific to it. The lead talks to the user, owns `main`
and the shared notes, and merges; workers take one deliverable each in a git worktree and report back.
Problems that stay stuck go to an investigator on Opus, and to one on Fable when Opus can't finish them.

## Files

| File | Goes to | What it is |
| --- | --- | --- |
| `RULES.md` | `~/.claude/workflow/RULES.md` (linked) | The shared rules: plans and status, commits, processes, shared resources, working in parallel, stuck work, settings, and where a project's notes are. The global `CLAUDE.md` imports it into every session; a repo whose notes haven't moved out yet imports it from its `AGENTS.md` too, and it loads once |
| `LEAD.md` | `~/.claude/workflow/LEAD.md` (linked) | The lead's shared notes: check-ins, merging, delegating, how many agents, the phone and compaction. `RULES.md` tells the lead to read it |
| `AGENTS.md` | repo root, with `ln -s AGENTS.md CLAUDE.md` | The template for the repo's own part: what the project is, the read-first files, commands, project rules, shared resources |
| a project's own `LEAD.md` | its notes folder (optional) | What the lead does differently in that repo; it adds to the shared `LEAD.md` and wins where they differ |
| `STATUS.md` | the notes folder, by `workflow-notes init` | What the user reads on coming back, one screen at most: finished, in progress, problems, next, waiting on them, milestones |
| `plans/PLAN.md` | the notes folder's `plans/`, by `workflow-notes init` | The milestones by id, each with its needs, optional needs, exit, state and what was done |
| `plans/TEMPLATE.md` | read from `~/.claude/workflow/` | The shape of a milestone's file, `plans/<id>.md`: its stages, the user's decisions, what it left open, and a timed log |
| `briefs/TEMPLATE.md` | read from `~/.claude/workflow/` | The shape of a brief handed to an agent; finished ones move to `briefs/done/` |
| `claude-config/agents/*.md` | `~/.claude/agents` (linked) | The roles, shared by every repo: `reader` (Haiku, lookups), `explorer` (Sonnet, findings), `coder` (Sonnet, written specs), `worker` (Opus, planned stages), `investigator` (Opus; restarted on Fable to escalate) and `strategist` (Fable, read-only; ranks what to do next; on Opus once Fable's budget is spent) |
| `claude-config/hooks/spawn-helpers-only.sh` | `~/.claude/hooks` (linked) | Set as a PreToolUse hook in the worker, investigator and strategist definitions: they may start only `coder`, `reader` and `explorer`. Frontmatter hooks run only once the folder is trusted, and not in `claude -p` |
| `claude-config/skills/reflect/` | `~/.claude/skills/reflect` (linked) | `/reflect`: reviews a past session from its logs and proposes rule changes |
| `claude-config/skills/install-workflow/` | `~/.claude/skills/install-workflow` (linked) | `/install-workflow`: installs the workflow in a repo, converts an old copy to the import, or reports drift (`check.py`) |
| `claude-config/skills/frontend-design/` | `~/.claude/skills/frontend-design` (linked) | design standards that agents load themselves for frontend work |
| `tools/seed-build.sh` | `tools/` (optional) | Copies the main checkout's build output into a new worktree by reflink |
| `tools/checkin.sh` | `workflow-checkin` on PATH | The lead's check-in: files two worktrees both changed, worktrees and `worktree-*` branches already in `main`, free disk; prints nothing when all is well |
| `tools/lock.sh` | `workflow-lock` on PATH | Runs a command holding the machine, shared (`--build`) or alone (`--quiet`, `--load`), or a named resource (`--need <name>`), across all repos; see `workflow-lock --help`. Without options it holds the repo's own lock |
| `tools/lock-test.sh` | stays here | Checks `workflow-lock` without touching the real locks; the nix build runs it, and `lock-test.sh <workflow-lock> load` checks `--load` by hand |
| `tools/notes.sh` | `workflow-notes` on PATH, and a `SessionStart` and `SubagentStart` hook by its path | Finds a project's notes folder (`dir`), commits notes one agent at a time (`commit`), starts a new project's folder (`init`), and tells a session or subagent where its notes are (`hook`); see `--help` |
| `tools/notes-test.sh` | stays here | Checks `workflow-notes` in scratch repos; the nix build runs it |
| `tools/checkin-test.sh` | stays here | Checks `workflow-checkin`'s report on agents against stand-in transcripts; the nix build runs it |
| `tools/watch.sh` | `workflow-watch` on PATH | A worker's watch on its coder, started in the background with each step: exits when the coder ends its turn, or when it looks stuck (a tool call with no result for 4 minutes, or no transcript write for 6); see `--help` |
| `tools/watch-test.sh` | stays here | Checks `workflow-watch`'s verdicts against stand-in transcripts; the nix build runs it |
| `tools/land.sh` | `workflow-land` on PATH | `workflow-land <branch>` lands a branch: rebases it onto `main` in its worktree, runs the repo's `scripts/check`, fast-forwards `main`, removes the worktree and the branch. A worker runs `workflow-land --check` before it reports, and the landing then checks only what has changed since. Exit codes are in `--help` |
| `tools/land-test.sh` | stays here | Checks `workflow-land` in scratch repos; the nix build runs it |
| a repo's own `scripts/check` | `scripts/` in the repo | Everything a landing needs. It gets a commit known to be good and runs the steps that the files changed between it and `HEAD` can affect, each under the `workflow-lock` it needs. It prints `== <step>` before each one, as `workflow-land` shows what follows the last such line when it fails. This repo's is an example |
| a repo's own `scripts/up` | `scripts/` in the repo (optional) | Where a copy of the project runs that the lead keeps current: rebuilds, restarts it and waits until it answers. It runs from the main checkout and takes the build lock itself. `ky-bi/scripts/up` is an example |
| `resources.toml` | `~/.claude/workflow/resources.toml` (linked) | The names `--need` accepts: things one session uses at a time, in any repo |

## Adopting it

Run `/install-workflow` in the repo; it does the steps below and asks for what it can't find. By hand:

1. Run `workflow-notes init` in it, which starts its notes folder, `~/repos/notes/<the repo's path under ~/repos>/`. Copy
   `AGENTS.md` in, link `CLAUDE.md` to it, and fill in every `<...>` placeholder. The command table matters most;
   agents run whatever it says. The rules and the roles load by themselves.
2. Start with `reader` and `worker`. Add `coder`, `explorer`, the investigator and the worktree cleanup rules once more than
   one agent runs at a time.
3. `workflow/`, the roles, hook and `/reflect` are linked into `~/.claude` once per machine (paths in the table), and
   `workflow-notes`, `workflow-checkin`, `workflow-lock` and `workflow-land` come from `programs.claude-workflow.enable` in this flake's
   home-manager module. A repo that needs a role on another model puts its own copy under the same name in
   its `.claude/agents/`, which overrides the shared one.
4. Keep `workflow-lock` and the run-queue section of `AGENTS.md` only if the repo has a resource two sessions
   can't use at once. `tools/seed-build.sh` only pays when a full build is slow or large and the file system
   supports reflinks (Btrfs, XFS).
5. Set `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH=2` in the `env` block of the user's `settings.json` (a project file
   may not be read for it), so
   the coders, readers and explorers that workers start can't start agents of their own.
6. `workflow-notes init` has git ignore `.claude/worktrees/`; put it in `.gitignore` too if others clone the repo.
7. Write `scripts/check` from the commands in the table, shaped like this repo's (and ky-legal's), and `scripts/up` where a
   copy runs. Run `workflow-land --check` on a branch, land it with `workflow-land <branch>`, then run
   `scripts/up` once from the main checkout.

## What makes it work

- State is in files, not in a session's context: a new session, a worker or a resumed agent picks up from
  `STATUS.md`, the plan's log and the brief.
- A rule is written with the incident that produced it (date, what went wrong, what it cost). That keeps the
  rule from being dropped later as arbitrary, and tells the reader when it applies.
- The stuck signs are concrete triggers, so handing a problem on doesn't wait on the lead judging that it is
  "hard".
- The lead doesn't read big files itself; a `reader` answers exact questions about them on a cheap model.
- `/reflect` after a long session turns what went wrong into proposed changes to these files. The rules in
  tandem's `AGENTS.md` mostly came from that.
