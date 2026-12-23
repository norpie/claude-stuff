#!/usr/bin/env bash
# SessionStart hook, matcher `compact`: after a compaction, reminds the lead of the check-in routine, which the
# compacted context no longer holds. It prints nothing in a subagent (the hook input has an `agent_id`), in a
# worktree under `.claude/worktrees/`, and in a repo that neither has its notes in the notes repo nor mentions
# `workflow/RULES.md` in its AGENTS.md or CLAUDE.md, so only a lead of a repo that uses the workflow gets it.
input=$(cat)
[[ -z $(jq -r '.agent_id // empty' <<<"$input" 2>/dev/null) ]] || exit 0
cwd=$(jq -r '.cwd // empty' <<<"$input" 2>/dev/null)
[[ -n $cwd && $cwd != */.claude/worktrees/* ]] || exit 0
top=$(git -C "$cwd" rev-parse --show-toplevel 2>/dev/null) || exit 0
if ! grep -qs 'workflow/RULES.md' "$top/AGENTS.md" "$top/CLAUDE.md"; then
    folder=$(bash "$HOME"/.claude/workflow/tools/notes.sh dir "$top" 2>/dev/null) || exit 0
    # A repo that holds its own notes is its own folder.
    [[ ! -e $folder/.git ]] || exit 0
fi

read -r -d '' text <<'EOF' || true
After a compaction, check-ins in this repo still run `workflow-checkin` first, every time, acting on each line it prints.
Commit age and a quiet transcript are not a heartbeat.
Run `CronList` now. With agents running and no check-in timer, create one: `*/15 * * * *`, prompt `Check-in: check on the running agents per ~/.claude/workflow/LEAD.md.`
Each check-in, in order:
1. `workflow-checkin`, acting on each line.
2. The notices since your last turn. A coder's finish notice belongs to its worker: unless the worker's branch has the coder's commits, send it on. An agent's notice saying it waits on its coder means it is stalled: message it.
3. `review list`, for answers that haven't come in as prompts.
4. With nothing to act on, end the turn without a word to the user.
Keep one timer, and delete it once no agents run and nothing of yours is queued.
When unsure, re-read the "Check-ins" section of ~/.claude/workflow/LEAD.md.
EOF
jq -n --arg t "$text" '{hookSpecificOutput: {hookEventName: "SessionStart", additionalContext: $t}}'
