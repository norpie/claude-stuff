# Brief: the notes repo's layout and how the workflow finds it (`notes` stage 2)

Role: worker. Branch: `worktree-notes-layout` from `main`. Files it may touch: `workflow/` (rules, templates,
`tools/`), `claude-config/` (agents, hooks, skills, `CLAUDE.md`, `settings.json`), the nix packaging of the
`workflow-*` tools if a tool is added, `briefs/notes-layout.md`, log lines in `plans/notes.md`. Not `crates/`: two
workers are in the hub there. Nothing outside this worktree: no `~/repos/notes`, no other repo, no
`~/.claude` edits (it links into the main checkout, which changes only when this lands).

## Where it stands

Not started (05:00).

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

## Steps

## Findings
