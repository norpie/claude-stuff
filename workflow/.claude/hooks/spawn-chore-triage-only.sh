#!/usr/bin/env bash
# PreToolUse hook on Agent, set in the frontmatter of the agents that may delegate (worker, investigator,
# strategist): they may start only chore and triage. A missing or unreadable type is denied too.
type=$(jq -r '.tool_input.subagent_type // empty' 2>/dev/null)
case "$type" in
  chore | triage) exit 0 ;;
esac
jq -n --arg t "${type:-none given}" '{hookSpecificOutput: {hookEventName: "PreToolUse",
  permissionDecision: "deny",
  permissionDecisionReason: ("A subagent may start only chore or triage, not " + $t + ". Report back to the lead if other work is needed.")}}'
