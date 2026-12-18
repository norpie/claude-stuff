#!/usr/bin/env bash
# Checks workflow-watch's verdicts against stand-in transcripts, in a scratch repo with a home of its own.
# Usage: watch-test.sh <workflow-watch>
set -euo pipefail

watch=$(realpath "$1")
tmp=$(realpath "$(mktemp -d)")
export HOME=$tmp/home GIT_CONFIG_NOSYSTEM=1
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_CONFIG_GLOBAL XDG_CONFIG_HOME
trap 'rm -rf "${tmp:?}"' EXIT
mkdir "$HOME"
git config --global user.name test
git config --global user.email test@example.invalid
git config --global init.defaultBranch main

fail() {
    echo "FAIL: $*" >&2
    exit 1
}
ok() { echo "ok: $*"; }

repo=$tmp/repo
git init -q "$repo"
git -C "$repo" commit -q --allow-empty -m init
subagents=$HOME/.claude/projects/${repo//[^a-zA-Z0-9]/-}/a-session/subagents
mkdir -p "$subagents"

transcript=
new_coder() { # <id> [finished]
    transcript=$subagents/agent-$1.jsonl
    : >"$transcript"
    jq -n --argjson f "${2:-null}" '{agentType: "coder", finished: $f}' >"$subagents/agent-$1.meta.json"
}
entry() { jq -c --arg at "$(date -u +%FT%T.123Z)" '. + {timestamp: $at}' <<<"$1" >>"$transcript"; }
calls_bash() { entry '{"type":"assistant","message":{"stop_reason":"tool_use","content":[{"type":"tool_use","name":"Bash","input":{"command":"node e2e/audit/panel.mjs; kill 123"}}]}}'; }
tool_result() { entry "{\"type\":\"user\",\"message\":{\"content\":[]},\"toolUseResult\":${1:-{\}}}"; }
ends_turn() { entry '{"type":"assistant","message":{"stop_reason":"end_turn","content":[{"type":"text","text":"done"}]}}'; }
aged() { touch -d "$1 minutes ago" "$transcript"; }

verdict() { # <id> [watch options...]; prints the exit code, then the output
    local code=0 out
    out=$(cd "$repo" && "$watch" "$@" 2>&1) || code=$?
    printf '%s\n%s' "$code" "$out"
}
expect() { # <code> <pattern> <what the case shows> -- <watch args...>
    local code=$1 pattern=$2 what=$3 got
    shift 4
    got=$(verdict "$@")
    [[ ${got%%$'\n'*} == "$code" ]] || fail "$what: expected exit $code, got: $got"
    [[ -z $pattern ]] || grep -q -- "$pattern" <<<"$got" || fail "$what: expected output matching $pattern, got: $got"
    ok "$what"
}

new_coder dropped
tool_result
calls_bash
entry '{"type":"api-request"}'
aged 5
expect 1 'its last tool call has had no result for 5 min' "a tool call with no result for 4 minutes is stuck" -- --once dropped
expect 1 'its last tool call: Bash: node e2e/audit/panel.mjs; kill 123' "the stuck report shows the dropped call" -- --once dropped
aged 2
expect 3 '' "a tool call of 2 minutes is still working" -- --once dropped

new_coder thinking
calls_bash
tool_result
aged 7
expect 1 'no transcript write for 7 min' "no write for 6 minutes after a tool result is stuck" -- --once thinking
aged 3
expect 3 '' "no write for 3 minutes is still working" -- --once thinking

new_coder done true
calls_bash
tool_result
ends_turn
expect 0 'ended its turn' "a coder that finished the step has ended" -- --once --started '1 minute ago' done
expect 0 'ended its turn' "the watch exits by itself once the coder has ended" -- --started '1 minute ago' done
aged 10
expect 1 "hasn't picked up the step in 7 min" "a coder still finished from the step before, 7 minutes on, is stuck" \
    -- --once --started '7 minutes ago' done
expect 3 '' "one 2 minutes on is still working" -- --once --started '2 minutes ago' done

new_coder waits
tool_result '{"backgroundTaskId":"b1"}'
ends_turn
aged 30
expect 3 '' "a coder waiting on its own background work is still working" -- --once waits
entry '{"type":"user","origin":{"kind":"task-notification"},"message":{"content":"<task-id>b1</task-id> <status>completed</status>"}}'
ends_turn
aged 7
expect 1 'ended its turn 7 min ago with no background work running' \
    "a coder that ended its turn unfinished with nothing running is stuck" -- --once waits

new_coder cut
tool_result '{"backgroundTaskId":"b1"}'
tool_result '{"backgroundTaskId":"b2"}'
entry '{"type":"api-request-blob","message":{"role":"user","content":"<task-notification>\n<task-id>b1</task-id>\n<status>failed</status>\n</task-notification>"}}'
printf '%s' '{"type":"user","message":{"content":"<task-notification>\n<task-id>b2</task-id>\n<status>failed</status>' >>"$transcript"
tool_result
ends_turn
aged 7
expect 1 'with no background work running' "a notice cut short on a full disk, or only in the request sent, still counts" \
    -- --once cut

new_coder truncated
calls_bash
printf '%s\n' '{"type":"user","message":{"content":"cut sh' >>"$transcript"
tool_result
calls_bash
printf '%s\n' '{"type":"assistant","message":{"stop_re' >>"$transcript"
aged 5
expect 1 'its last tool call: Bash: node e2e/audit/panel.mjs' \
    "lines cut short when the disk filled are skipped" -- --once truncated

expect 0 '' "agent- before the id is accepted" -- --once --started '1 hour ago' agent-done
expect 2 'no transcript for agent-missing' "an unknown id is an error" -- --once missing
expect 2 'Usage' "no id is a usage error" -- --once
