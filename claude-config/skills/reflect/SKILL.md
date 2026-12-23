---
name: reflect
description: Reflection on how the multi-agent workflow went in a past session of this repo (the lead, its agents, shared resources). Run only when the user asks for it.
disable-model-invocation: true
argument-hint: "[time window or session, e.g. 'last night 23:00-10:00']"
---

Reflect on how the workflow in `AGENTS.md`, the shared rules (`~/.claude/workflow/RULES.md`) and the
lead's notes (`~/.claude/workflow/LEAD.md`, and the project's `LEAD.md` in the folder `workflow-notes dir <repo>` prints, if it has one) worked during a past session: what the lead delegated, how the
agents did, where time and the lead's context went, and which rules should change. The user names the window
in `$ARGUMENTS`; if they don't, take the most recent long session other than this one and say which one you
took.

The session being reviewed may still be running. Treat its files as read-only, and don't message its agents.

## Gathering

Session files are in `~/.claude/projects/<this repo's absolute path with / replaced by ->/`: `<id>.jsonl` for
the lead and `<id>/subagents/agent-*.jsonl` with `.meta.json` (type, model, description, worktree) for each
agent. Pick the session by its timestamps (UTC in the files). Don't read the jsonl whole: it runs to tens of MB.

1. Run `python3 -I ~/.claude/skills/reflect/timeline.py <session.jsonl> <scratchpad>/reflect --utc-offset <hours>`.
   It writes `timeline.txt` and prints each agent's span, turns, output tokens, tool counts and last report.
2. Read `timeline.txt` in pieces: the user's turns and the goal first, then the lead's text around each Agent
   call, hand-off, merge and notification.
3. If the repo has a shared-resource queue or log, take the window's lines and split use by owner.
4. `git log --first-parent main` over the window: what was merged, when, and the fixes to the lead's own commits.

## What to answer

- What each agent did, its span, and whether it reached its deliverable or stopped by the rules with a brief.
- Whether the lead applied the stuck signs, to the agents and to itself: how long it stayed on a problem before
  writing a brief, and how long the agent then took.
- What reached `main` without the full tests, and what it broke.
- Wasted runs (a stale build, the wrong checkout, a broken watcher) and what they cost.
- The lead's context: compactions, shell calls, reading it could have handed to a `reader` or `explorer`.
- Whether any agents were used outside their role, and roles that were never used.

Back each point with times, run names or commits.

## Output

Give the reflection in the conversation, in the user's writing style (`~/.claude/CLAUDE.md`): a short verdict,
a table of the agents, what worked, what didn't, and proposed changes.

### Proposed rules

Label each proposed rule (a new one, a change, or one to drop) **shared** or **project**:

- **Shared**: it would hold in any repo that uses the workflow, because the failure came from how sessions,
  agents, locks, worktrees or the lead work, not from this repo's code, devices or data. It goes to
  `/home/norpie/repos/claude/workflow/RULES.md`, or to `/home/norpie/repos/claude/workflow/LEAD.md` when only the
  lead acts on it, whichever repo the session was in. Word it so any repo would recognise the failure, and tag
  its incident with the project and date: `(tandem, 11-30: ...)`.
- **Project**: it names this repo's files, commands, devices, crates or data, or the failure can't happen
  elsewhere. It goes to the reviewed repo's `AGENTS.md`, or the project's `LEAD.md` when only the lead acts on it.

When unsure, say so and give the project label: a project rule can be moved up later, while a shared one
spreads a repo's quirk to every repo.

Each proposal names its label, the target file and the place in it, the text, and the incident with its times.
Before proposing a new rule, read the target file: if a rule there already covers the case, propose changing
that one instead (the rule exists and was broken or too vague, which is its own finding). `RULES.md` and the
shared `LEAD.md` have line budgets, written in `RULES.md`; give the file's line count after the change, and if
it passes the budget, name the rule to merge or drop to make room.

### Making the changes

The proposals stay proposals until the user says which to make. The shared rules, the lead's shared notes, the
agents and this skill are shared by every repo and live in `/home/norpie/repos/claude/` (`workflow/` and
`claude-config/`), linked from `~/.claude/`. Make changes in a worktree of the repo that holds the file
(`git -C <repo> worktree add -b worktree-<name> .claude/worktrees/<name> main`) so its lead's `main` is left
alone, commit there, and tell the user the branch to have that repo's lead merge. Shared and project changes
after another repo's session are two branches, one in each repo.

Name the worktree after the reviewed repo and the window's first and last local dates:
`reflect-<repo>-<MM-DD>-to-<MM-DD>`, or `reflect-<repo>-<MM-DD>` for a single day (`reflect-tandem-11-30`,
`reflect-claude-12-04-to-12-05`). The repo is the one whose sessions were reviewed, which differs from the repo
holding the file when the shared files are changed after another repo's session. The branch is then
`worktree-reflect-...`, so the period shows in the branch list and the merge.
