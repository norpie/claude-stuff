---
name: audit-rules
description: Audits the workflow's rules against this repo's session logs. For each rule, checks whether its incident has come back, whether another rule contradicts it, and whether it is still needed, and proposes changes for the user to decide. Run only when the user asks for it.
disable-model-invocation: true
argument-hint: "[which rules: shared, project or both; a start date for the logs]"
---

Audit the workflow's rules against the session logs of the current repo. The rules are the shared ones
(`/home/norpie/repos/claude/workflow/RULES.md` and `/home/norpie/repos/claude/workflow/LEAD.md`, linked under
`~/.claude/workflow/`) and the repo's own (`AGENTS.md`, and the `LEAD.md` in the folder `workflow-notes dir <repo>` prints, if any). `$ARGUMENTS` may
narrow that to one set, or give the date the logs are read from; with neither, audit all of them over the last
two weeks of logs.

This proposes and changes nothing. The user decides what happens to each rule.

## Gathering

1. List each file's rules: `python3 -I ~/.claude/skills/audit-rules/rules.py list <file>`. Each line is a rule's
   line span, its name and the incident tags it cites (`{claude 12-04}`, or `{no incident}`). Read the files
   too: the script splits on bullets and paragraphs, which is close enough to name rules, not to judge them.
2. For each rule, write down what its failure would look like in a log: the command, tool call or phrase the
   failure leaves behind (`pgrep -f` in a wait loop, `git stash` without `-m`, a lead's foreground command
   that ran for minutes, a worker's report that left a server up). A rule about how the lead judges or
   decides leaves no single string; for those, name what you would look for in the timeline and say the
   search was by reading, if you read.
3. Search for them: `python3 -I ~/.claude/skills/audit-rules/rules.py search <repo> --since <date> -e <regex>
   [-e ...] --exclude <this session's id>`. `--role tool` keeps only the agents' tool calls, which is where
   most failures show; `--role user` finds the user correcting something. The logs also hold sessions talking
   about the rules (writing them, reflecting on them): a hit that quotes a rule or discusses it is not a
   recurrence, so read each hit before counting it. For a rule's incident, search from the incident's date.
4. For the lead's sessions, `python3 -I ~/.claude/skills/reflect/timeline.py` gives a timeline to read around a
   hit.

## What to answer

For each rule, one of these, with the evidence (session, time, the hit) behind it:

- **Came back**: its failure happened again after the rule was written (check `git log -L` or `git log -S`
  on the file for when the rule went in). The rule isn't working: propose a rewording, a check that enforces
  it, or a move to where the agent reads it at the moment it matters.
- **Contradicted**: another rule, in the same file or the other set, tells the agent to do otherwise in the
  same case. Quote both and propose which wins.
- **Maybe not needed**: no sign of the failure, or of agents coming near it, in the window, and the rule
  costs lines. Say how long the window was; an incident from last week with no sign since says little. Note
  where a newer model may have stopped making the mistake, and say that this is a guess unless the logs show
  agents doing the right thing without being told.
- **Fine**: followed where it applied, or nothing in the window touched it. A word is enough.

Leave a rule's incident text alone unless it is wrong. A rule with no incident isn't a finding on its own.

## Output

In the conversation, in the user's writing style (`~/.claude/CLAUDE.md`): the window and the sessions read, a
table with a row per rule that isn't Fine (file and lines, rule, verdict, evidence), then the proposals. Each
proposal is labelled **shared** or **project** as `/reflect` does, names the file and lines, and gives the new
text or says to drop it. Give each file's line count against its budget (written in `RULES.md`) after the
proposals.

Changes are made only once the user says which to make, as `/reflect` describes: in a worktree of the repo
that holds the file, named `audit-<repo>-<MM-DD>` after the audit's date, committed there, and left for that
repo's lead to land.
