# <project>: working notes for agents

@~/.claude/workflow/RULES.md

<One paragraph: what the project is and does.>

Read first, in this order: `STATUS.md` (where things stand), the active milestones' files in `plans/` (their
stages and log), and `<docs/code.md>` (where things are in the code; the code map). `README.md` is the design.
Briefs and the findings written into them are in `briefs/`: open ones there, finished ones in `briefs/done/`.

## Commands

| What | Command |
| --- | --- |
| Lint (before every commit) | `workflow-lock --build <command>` |
| Tests | `workflow-lock --build <command>` |
| Build | `workflow-lock --build <command>` |
| Check a branch before reporting it (runs the steps of `scripts/check` that its changes need) | `workflow-land --check` |
| Land a branch (the lead, from the main checkout) | `workflow-land <branch>` |
| Put a landed change live (optional: only where a copy runs that the lead keeps current; lead only, from the main checkout) | `scripts/up` |
| Run (build first, as this one holds no lock) | `<command>` |

The lint and tests are for changes to <list them: source directories, manifests, lock files, toolchain and
build config>.

The tests pass with no failures; any failure is real. <Name known skips and why.>

<Where builds go, and how a worktree's first build is made: `tools/seed-build.sh` if builds are large and the
file system supports reflinks.>

## Project rules

<Rules for this repo only. Write each with the incident behind it: "On <date>, <what happened>, <what it
cost>." A rule that would hold in any repo goes to the shared `RULES.md` instead.>

## Shared resources (optional)

<Keep this section if there is something two sessions can't use at once: name it, the lock it goes through
(`workflow-lock --need <name>`, with the name registered in `~/.claude/workflow/resources.toml`) and the command
that shows whether the user is using it. Delete it otherwise.>
