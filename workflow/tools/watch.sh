#!/usr/bin/env bash
# A worker's watch on its coder. A 4-minute limit on a call with no result is safe because a subagent's Bash call
# returns or moves to the background within 3 minutes. (hearth, 12-17: the harness dropped a coder's call without
# running it, and its worker sat idle until the lead's check-in 21 minutes later.)
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: workflow-watch [--once] <coder id>

Run from the worker's worktree with run_in_background, each time a step goes to the coder. It runs until the coder
ends its turn or looks stuck, then says which and exits. Stuck means one of:
  - its last entry is a tool call with no result for 4 minutes;
  - no transcript write for 6 minutes while it is neither finished nor waiting on its own background work;
  - it hasn't picked up the step: still finished, with no write in the 6 minutes since the watch started.

  --once            check once instead of watching
  --started <date>  when the watch counts as started (for tests)

Exit codes: 0 the coder ended its turn; 1 it looks stuck; 2 usage, or no transcript for that id; 3 (only with
--once) it is still working.
EOF
}

call_min=4
silent_min=6
poll=15
once=0
started=$(date +%s)
id=
while (($# > 0)); do
    case $1 in
    --once) once=1 ;;
    --started)
        started=$(date -d "$2" +%s)
        shift
        ;;
    -h | --help)
        usage
        exit 0
        ;;
    -*)
        echo "workflow-watch: unknown option $1 (see --help)" >&2
        exit 2
        ;;
    *) id=${1#agent-} ;;
    esac
    shift
done
[[ -n $id ]] || {
    usage >&2
    exit 2
}

main=$(dirname -- "$(git rev-parse --path-format=absolute --git-common-dir)")
projects="$HOME/.claude/projects/${main//[^a-zA-Z0-9]/-}"
log=$(find "$projects" -path "*/subagents/agent-$id.jsonl" 2>/dev/null | head -n 1)
[[ -n $log ]] || {
    echo "workflow-watch: no transcript for agent-$id under $projects" >&2
    exit 2
}
meta=${log%.jsonl}.meta.json

# The same test for background work still running as workflow-checkin's: tasks the agent started, less those it
# stopped and those with a final status in a task notification.
# A notice written while the disk was full can lose its origin to a line cut short; the copy of it the agent was sent
# (an api-request-blob) or the raw text of the damaged line still shows the task ended. A damaged line can run on
# into the next entry, so only its text before any tool call or result counts.
pending() {
    jq -nRr '
        [inputs] | map(fromjson?) as $entries | map(select([fromjson?] == [])) as $damaged
        | [$entries[] | select(.type == "user") | (.timestamp // "") as $at | .toolUseResult | objects
            | .backgroundTaskId, (select(.isAsync == true) | .agentId),
                (select(.persistent == true or (.timeoutMs | type) != "number"
                    or ($at | sub("\\.[0-9]+Z$"; "Z") | fromdateiso8601) + .timeoutMs / 1000 > now) | .taskId)
            | strings] as $started
        | [$entries[] | select(.type == "user") | .toolUseResult | objects | .task_id | strings] as $stopped
        | [($entries[] | ., (.attachment | objects) | select(.origin.kind? == "task-notification")
                | (.message.content?, .prompt?) | if type == "array" then .[] | .text? else . end | strings
                | scan("<task-id>([a-z0-9]+)</task-id>(?:(?!<task-id>)[\\s\\S]){0,600}?<status>(?:completed|failed|killed|stopped)")),
            (($entries[] | select(.type == "api-request-blob" and .message.role? == "user")
                    | .message.content | if type == "array" then .[] | .text? else . end | strings),
                ($damaged[] | split("\"type\":\"tool_(?:use|result)\""; null)[0])
                | scan("<task-notification>(?:\\s|\\\\n)*<task-id>([a-z0-9]+)</task-id>(?:(?!<task-id>)[\\s\\S]){0,600}?<status>(?:completed|failed|killed|stopped)"))
            | .[0]] as $ended
        | $started - $stopped - $ended | unique | join(" ")' "$log" 2>/dev/null || true
}

last_call() {
    jq -nRr 'inputs | fromjson? | select(.type == "assistant") | .message.content[]? | select(.type == "tool_use")
        | "\(.name): \(.input.command // .input | tostring | .[:600])"' "$log" 2>/dev/null | tail -n 1 || true
}

stuck() {
    echo "coder agent-$id looks stuck: $1"
    echo "its last tool call: $(last_call)"
    echo "ask the lead to stop it (your own TaskStop on it is refused), clean up what that call started, and take the step over"
    exit 1
}

check() {
    local now mtime idle last
    now=$(date +%s)
    mtime=$(stat -c %Y "$log")
    idle=$(((now - mtime) / 60))
    # A line cut short when the disk filled must not stop the watch, so lines that don't parse are skipped.
    last=$(jq -nRc 'inputs | fromjson? | select(.type == "user" or .type == "assistant")
        | {type, stop: .message.stop_reason?}' "$log" 2>/dev/null | tail -n 1 || true)
    case $last in
    *'"assistant"'*'"end_turn"'*)
        if jq -e '.finished == true' "$meta" >/dev/null 2>&1; then
            if ((mtime >= started)); then
                echo "coder agent-$id ended its turn; its report comes in its finish notice"
                exit 0
            fi
            (((now - started) / 60 < silent_min)) || stuck "it hasn't picked up the step in $(((now - started) / 60)) min"
        elif [[ -z $(pending) ]]; then
            ((idle < silent_min)) || stuck "it ended its turn ${idle} min ago with no background work running"
        fi
        ;;
    *'"assistant"'*'"tool_use"'*)
        ((idle < call_min)) || stuck "its last tool call has had no result for ${idle} min"
        ;;
    *)
        ((idle < silent_min)) || stuck "no transcript write for ${idle} min"
        ;;
    esac
}

while :; do
    check
    ((once == 0)) || exit 3
    sleep "$poll"
done
