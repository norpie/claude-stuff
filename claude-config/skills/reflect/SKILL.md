---
name: reflect
description: Reflection on how the multi-agent workflow went in a past session of this repo (the lead, its agents, shared resources). Run only when the user asks for it.
disable-model-invocation: true
argument-hint: "[time window or session, e.g. 'last night 23:00-10:00']"
---

Reflect on how the workflow in `AGENTS.md`, the shared rules it imports (`~/.claude/workflow/RULES.md`) and the
lead's notes (`~/.claude/workflow/LEAD.md`, and the repo's `LEAD.md` if it has one) worked during a past session: what the lead delegated, how the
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
- The lead's context: compactions, shell calls, reading it could have handed to `triage`.
- Whether any agents were used outside their role, and roles that were never used.

Back each point with times, run names or commits.

## Output

Give the reflection in the conversation, in the user's writing style (`~/.claude/CLAUDE.md`): a short verdict,
a table of the agents, what worked, what didn't, and proposed changes. Changes to `AGENTS.md`, the agents or
this skill are proposals until the user says to make them. The shared rules, the lead's shared notes, the agents
and this skill are shared by every repo and live in `/home/norpie/repos/claude/` (`workflow/` and
`claude-config/`), linked from `~/.claude/`. Make changes in a worktree of
the repo that holds the file (`git worktree add -b worktree-<name> .claude/worktrees/<name> main`) so the lead's
`main` is left alone, commit there, and tell the user the branch to have that repo's lead merge.

Name the worktree after the reviewed repo and the window's first and last local dates:
`reflect-<repo>-<MM-DD>-to-<MM-DD>`, or `reflect-<repo>-<MM-DD>` for a single day (`reflect-tandem-11-30`,
`reflect-claude-12-04-to-12-05`). The repo is the one whose sessions were reviewed, which differs from the repo
holding the file when the shared files are changed after another repo's session. The branch is then
`worktree-reflect-...`, so the period shows in the branch list and the merge.
