# Plan: `global`, one workflow for every repo (2026-12-05)

PLAN.md's `global`: the lead-and-workers workflow kept in one place and imported by each repo that uses it,
with a way to install it and a process that keeps its rules current.

## Where it starts

Three repos use the workflow by copying `workflow/`: this one, `~/repos/keyboard` and `~/repos/Leonida/tandem`.
The copies have drifted. Tandem's agents differ from this repo's in five of six shared roles, and tandem has
`investigator-opus` and `strategist-opus` where this repo has `-fallback` agents. The template's agents lack
this repo's later lines (`autoCompactWindow`, writing results as you go). Most of this repo's `CLAUDE.md` is the
template with its placeholders filled. Rules learned through `/reflect` stay in the repo where they were
learned.

## Decisions

1. **Shared parts at user level (user, 12-05).** Roles, the spawn hook and `/reflect` move to `~/.claude`,
   linked from this repo's `claude-config/`. A project agent with the same name overrides one.
2. **Rules by import (user, 12-05).** Generic rules go in `workflow/RULES.md` and a generic `LEAD.md`, linked
   at `~/.claude/workflow/`. Each repo's `AGENTS.md` keeps only its own part and starts with
   `@~/.claude/workflow/RULES.md`. Not in `~/.claude/CLAUDE.md`, so repos without the workflow don't load it.
3. **Fable for strategy and escalation (user, 12-05).** `strategist` stays on Fable. `investigator` is on Opus at
   xhigh, and `investigator-fable` on Fable at high takes only what an `investigator` couldn't finish. `strategist-opus`
   (Opus at xhigh) takes the strategist's briefs once Fable's budget is spent. This replaces the `-fallback` names,
   which made Opus read as second best, so leads reached for Fable's agents by default.
4. **`/install-workflow` (user, 12-05).** One skill installs the workflow in a repo, fresh or converting a copy,
   including the project-specific part.
5. **Rule upkeep (user, 12-05).** `/reflect` labels each proposed rule shared or project and sends shared ones
   to `workflow/RULES.md` here. An `/audit-rules` skill checks each rule against the session logs. `RULES.md`
   has a line budget.
6. **Tandem's survey role (default).** `investigator-opus` is also tandem's role for surveys and measurements
   at Opus xhigh. It stays a tandem project agent under a name of its own (`surveyor`), and its stand-in
   part goes to `investigator` (user, 12-05; see decision 3).
7. **Other tools (default).** No flat `AGENTS.md` rendered for tools that don't follow `@` imports, until one
   is needed.

## Stages

1. **Shared roles at user level** (done). Exit: a session in a repo with no `.claude/agents` lists the roles, and a
   worker's Agent call for anything but `coder`, `chore` or `triage` is refused.
   - [x] `strategist-fallback` here and in the template; the strategist in the template (`77a335b`)
   - [x] one copy of the agents, this repo's (the newer); the template's removed
   - [x] the hook's path in the agents' frontmatter changed from `$CLAUDE_PROJECT_DIR` to `$HOME/.claude/hooks`
   - [x] `claude-config/agents`, `hooks` linked as `~/.claude/agents`, `~/.claude/hooks`; `skills/reflect` as
     `~/.claude/skills/reflect` (the old `agents`, `agents2` deleted, user 12-05)
   - [x] `checkin.sh`, `lock.sh` packaged as `workflow-checkin`, `workflow-lock`; `programs.claude-workflow`
     in the home-manager module
   - [x] `programs.claude-workflow.enable = true;` in `~/repos/nix` and a deploy (the user's; on PATH by 12-05 00:30)
   - [x] this repo's copies removed
2. **Shared rules by import** (done). Exit: a fresh session here shows the import in `/memory` and quotes a shared
   rule it no longer has in `AGENTS.md`.
   - [x] `workflow/RULES.md` and the generic `LEAD.md` split out, with their incidents
   - [x] `~/.claude/workflow` linked (the whole `workflow/`, so `/install-workflow` finds the templates there)
   - [x] this repo's `AGENTS.md` and `LEAD.md` cut to the project part
   - [x] the agents and `/reflect` point at the shared rules
3. **`/install-workflow`** (done). A user-level skill. In a fresh repo: the project's `AGENTS.md` with the import, the
   `CLAUDE.md` link, `STATUS.md`, `plans/`, `briefs/`, `.claude/worktrees/` in `.gitignore`; commands found from
   the build files (Cargo, flake, package.json, Makefile) and asked for when they can't be; shared resources
   asked for; the user settings' env checked. In a repo with a copy: the project part kept, each local rule
   and project agent that differs from the shared one listed for the user to mark shared, project or drop.
   Run again, it changes nothing and reports drift. Exit: a scratch repo set up with no hand edits beyond its
   questions, and a second run reporting nothing.
4. **Tandem and keyboard converted** with `/install-workflow`, their local rules gone through with the user.
5. **Upkeep** (done 12-08, `briefs/done/global-s5-upkeep.md`). `/reflect` labels rules shared or project; `/audit-rules` (has a rule's incident come back,
   does another rule contradict it, does a newer model still need it); the line budget for `RULES.md`.

## Left open

- Stage 4's keyboard half: dropped (the user, 12-09: likely not to continue as a project).

## Log

- 2026-12-05 00:03 Milestone drafted from the user's agreement to the proposal. `strategist-fallback` added
  (`77a335b`).
- 2026-12-05 00:15 Stage 1. Agents, hook and `/reflect` moved to `claude-config/` and linked into `~/.claude`.
  `~/.claude/skills` stays a real directory (Claude Code keeps a `.trash` there), so each skill is linked on its
  own. Checked in a fresh session from tmux (frontmatter hooks don't run under `claude -p`): the user-level
  `worker` and test agents at both levels were refused an `Explore` agent by the hook. A session already running
  when the agents moved still holds the old definitions, whose hook path is gone; a hook that can't run doesn't
  block, so in such a session workers can start any agent until it restarts. A session in an empty directory
  lists all eight roles. `workflow-checkin` and `workflow-lock` built (shellcheck clean), the module checks pass,
  and both work from a worktree.
- 2026-12-05 00:28 Stage 2. `workflow/RULES.md` holds the shared part of `AGENTS.md` (145 lines); this repo's
  `AGENTS.md` is down to 50 lines and its `LEAD.md` to the S24 install and a note on shared-workflow changes.
  `workflow/LEAD.md` is now the lead's shared notes, its incident placeholders written out. A repo's own
  `LEAD.md` adds to the shared one and wins where they differ; the Read tool doesn't follow `@` imports, so the
  lead is told to read both. A fresh session asks once to allow the import from outside the repo; once allowed,
  it quoted the lock rule, which is only in `RULES.md` now. STATUS.md not updated: the user expects it to be
  replaced by the queue plan.
- 2026-12-05 00:38 Stage 3. `claude-config/skills/install-workflow/`: `SKILL.md` (fresh install, converting a copy,
  re-run) and `check.py`, which prints what is missing or has drifted and nothing when all is in sync, so a
  re-run's "nothing to report" doesn't rest on the model's judgement. Against the other repos it reports
  keyboard's template placeholders never filled in, both repos' copied shared sections, `LEAD.md` sections,
  old tool scripts and five or seven differing project agents, and tandem's missing plan and brief templates.
  Scratch Cargo repo, Sonnet session from tmux: one `AskUserQuestion` call of four (project paragraph,
  commands, code map, shared resources), recommended answers taken, one commit, `check.py` empty; a second run
  in a fresh session changed nothing. It had left the template's example entries in `STATUS.md` and `PLAN.md`
  and claimed no known skips without running the tests; the skill now says otherwise for both. Sessions started
  from tmux need `--verbose --dangerously-skip-permissions` spelled out: the user's `claude` alias is in fish's
  interactive config, which `fish -c` doesn't load.
- 2026-12-05 01:15 Decision 3 changed after the user saw leads reach for the Fable agents by default. Agents in
  `claude-config/agents/`: `investigator` (Opus, xhigh), `investigator-fable` (Fable, high; the old investigator
  body), `strategist` (Fable, high, unchanged), `strategist-opus` (was `strategist-fallback`). `investigator-fallback`
  removed. Hook header and `workflow/` tables updated. Project agents named `investigator-fallback` in other repos
  (dc, Leonida) are not changed here.
- 2026-12-08 16:20 Stage 5 landed (`briefs/done/global-s5-upkeep.md`): line budgets (`RULES.md` 180, now 167; shared `LEAD.md` 200, now 191), `/reflect` labels proposals shared or project and routes them, `/audit-rules` with `rules.py` (list, search over a repo's session logs), linked at `~/.claude/skills/audit-rules` and checked by `/install-workflow`. The first audit's proposals wait on the user: `pkill -f` came back twice on 12-05; the bare `git stash` and worktree full-paths rules may be redundant with Claude Code's own instructions.
- 2026-12-08 16:27 The user had all four audit proposals applied: the bare `git stash` and worktree full-paths rules dropped, `pkill -f` names TaskStop for one's own wait loops, times from `date` at writing, and AGENTS.md's note on the patched Claude Code's version.
- 2026-12-09 01:50 Closed: the user calls it done. Tandem is converted; keyboard isn't and likely won't continue as a project.
