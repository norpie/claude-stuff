#!/usr/bin/env bash
# Checks workflow-refuse-prompts: the endings of the refusal, the calls and modes it leaves alone, the failure paths
# and the log line, with a home and a state directory of its own.
# Usage: refuse-prompts-test.sh <workflow-refuse-prompts> <workflow-hook-stats> [<refuse-prompts.sh>]
# shellcheck disable=SC2016
set -euo pipefail

hook=$(realpath "$1")
stats=$(realpath "$2")
src=${3:+$(realpath "$3")}
tmp=$(realpath "$(mktemp -d)")
export HOME=$tmp/home XDG_STATE_HOME=$tmp/state GIT_CONFIG_NOSYSTEM=1
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_CONFIG_GLOBAL XDG_CONFIG_HOME
mkdir "$HOME" "$XDG_STATE_HOME"
log=$XDG_STATE_HOME/workflow-hooks/warnings.jsonl

hook_run() { if [[ -x $hook ]]; then "$hook"; else bash "$hook"; fi; }
stats_run() { if [[ -x $stats ]]; then "$stats" "$@"; else bash "$stats" "$@"; fi; }

finish() { rm -rf -- "${tmp:?}"; }
trap finish EXIT

fail() {
    echo "FAILED: $*" >&2
    exit 1
}
ok() { echo "ok: $*"; }

# input <tool> <command> [jq filter]: the hook's JSON for a call in bypass mode.
input() {
    jq -nc --arg t "$1" --arg c "$2" --arg d "$tmp" \
        '{hook_event_name: "PermissionRequest", permission_mode: "bypassPermissions", tool_name: $t,
          tool_input: {command: $c}, session_id: "s1", cwd: $d} | '"${3:-.}"
}
# send <stdin text>: runs the hook; the output is in $tmp/out.
send() {
    rm -f -- "${log:?}"
    printf '%s' "$1" | hook_run >"$tmp/out" || fail "exit status $? on: $1"
}
message() { jq -r '.hookSpecificOutput.decision.message' "$tmp/out"; }

opening="workflow-refuse-prompts: Claude Code wanted a person's approval for this call. Nobody is there to give it, so the call was refused and nothing in it ran."
removal="If the files are yours to delete, send the removal again as a plain command of its own: rm with each path written out in full (rm -f /tmp/x/a.txt), with no sh -c or bash -c, no variable, command substitution or loop, and nothing else in the command. Run the rest separately. The new command goes through the same check. If it is refused too, or you can't name the exact paths, leave the files, go on with the task and say so in your report."
plain="Send it again as plain commands, one per call, with literal paths and no sh -c, bash -c or eval. If that is refused too, go on without it and say so in your report."
other="Go on without it, or reach the goal in a way that needs no approval, and say so in your report."

ends() { # <label> <ending> <tool> <command...>
    local label=$1 want=$2 tool=$3 c
    shift 3
    for c in "$@"; do
        send "$(input "$tool" "$c")"
        [[ $(message) == "$opening $want" ]] || fail "$label ending for $tool: $c: $(cat "$tmp/out")"
    done
    ok "$label ending on ${#} calls"
}
ends removal "$removal" Bash 'rm x' 'rm -rf "$d"' "bash -c 'rm -f a'" '/bin/rm a' '\rm a' 'rmdir d' 'unlink f' \
    'shred -u f' 'find . -name x -delete' 'cd d && rm'$'\n''ls' 'ls;rm a'
ends plain "$plain" Bash "sh -c 'echo hi'" 'npm run format' 'echo confirm' 'docker run --rm x' \
    'git push --delete o b' 'cat rm_list' ''
ends other "$other" Write 'rm x'
ends other "$other" mcp__x__delete ''

send "$(input Bash 'rm x')"
[[ $(jq -c . "$tmp/out") == "$(cat "$tmp/out")" && $(wc -l <"$tmp/out") == 1 ]] || fail "output is not one line of JSON"
[[ $(jq -c '[paths(scalars) | join(".")]' "$tmp/out") == '["hookSpecificOutput.hookEventName","hookSpecificOutput.decision.behavior","hookSpecificOutput.decision.message"]' ]] ||
    fail "output keys: $(cat "$tmp/out")"
[[ $(jq -r '.hookSpecificOutput | [.hookEventName, .decision.behavior] | join("|")' "$tmp/out") == 'PermissionRequest|deny' ]] ||
    fail "output values: $(cat "$tmp/out")"
ok "output keys"

silent() { # <label> <stdin text>: nothing printed and nothing logged
    send "$2"
    [[ ! -s $tmp/out ]] || fail "$1: printed $(cat "$tmp/out")"
    [[ ! -e $log ]] || fail "$1: logged $(cat "$log")"
    ok "$1 leaves the prompt"
}
for t in AskUserQuestion ExitPlanMode EnterPlanMode ShowOnboardingRolePicker OfferChromeSetup PublishPlugin; do
    silent "$t" "$(input "$t" '')"
done
for m in default plan acceptEdits dontAsk auto ''; do
    silent "mode '$m'" "$(input Bash 'rm x' ".permission_mode = \"$m\"")"
done
silent 'missing mode' "$(input Bash 'rm x' 'del(.permission_mode)')"
silent 'another event' "$(input Bash 'rm x' '.hook_event_name = "PreToolUse"')"
silent 'bad JSON' 'not json'
silent 'cut JSON' '{"hook_event_name":"PermissionRequest"'
silent 'trailing garbage' "$(input Bash 'rm x') x"
silent 'two documents' "$(input Bash 'rm x')$(input Bash 'rm x')"
silent 'not an object' '[1]'
silent 'empty input' ''
silent 'no tool_name' "$(input Bash 'rm x' 'del(.tool_name)')"
silent 'empty tool_name' "$(input '' 'rm x')"
silent 'tool_name not a string' "$(input Bash 'rm x' '.tool_name = 5')"

if [[ -n $src ]]; then
    mkdir "$tmp/nojq"
    for t in mkdir cat git basename dirname; do ln -s "$(command -v "$t")" "$tmp/nojq/$t"; done
    # A here-string: the hook exits without reading its input, which would break a pipe's writer.
    out=$(PATH=$tmp/nojq "$BASH" "$src" <<<"$(input Bash 'rm x')") || fail "no jq: exit status $?"
    [[ -z $out ]] || fail "no jq: printed $out"
    ok "no jq leaves the prompt"
fi

# The log line.
git init -q "$tmp/scratch"
git -C "$tmp/scratch" -c user.name=t -c user.email=t@example.invalid commit -q --allow-empty -m init
git -C "$tmp/scratch" worktree add -q "$tmp/wt"
send "$(input Bash 'rm x' ".session_id = \"S\" | .agent_id = \"A\" | .agent_type = \"worker\" | .cwd = \"$tmp/wt\"")"
[[ $(jq -r '[.rule, .mode, .session, .agent_id, .agent_type, .cwd, .repo, .command] | join("|")' "$log") == "permission-prompt|deny|S|A|worker|$tmp/wt|scratch|rm x" ]] ||
    fail "log line: $(cat "$log")"
jq -e '.time | test("^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$")' "$log" >/dev/null || fail "log time: $(cat "$log")"
[[ $(jq -c keys_unsorted "$log") == '["time","rule","mode","session","agent_id","agent_type","cwd","repo","command"]' ]] ||
    fail "log keys: $(cat "$log")"
ok "log line fields, repo from a worktree"

send "$(input Write '')"
[[ $(jq -c '[.agent_id, .agent_type, .repo, .command]' "$log") == '[null,null,"'"$(basename "$tmp")"'","Write"]' ]] ||
    fail "log line for another tool: $(cat "$log")"
ok "log line without agent fields, the tool's name as the command"

send "$(input Bash "$(printf 'x%.0s' $(seq 400))")"
[[ $(jq -r '.command | length' "$log") == 300 ]] || fail "command not cut to 300"
ok "command cut to 300 characters"

unwritable() { # <label>
    local got
    got=$(input Bash 'rm x' | hook_run 2>"$tmp/err") || fail "$1: exit status $?"
    [[ $(jq -r '.hookSpecificOutput.decision.behavior' <<<"$got") == deny && ! -s $tmp/err ]] ||
        fail "$1: $got $(cat "$tmp/err")"
    ok "$1 still denies"
}
rm -f -- "${log:?}"
mkdir "$log"
unwritable 'a log that is a directory'
XDG_STATE_HOME=$tmp/file
: >"$XDG_STATE_HOME"
unwritable 'a state directory that is a file'
XDG_STATE_HOME=$tmp/state
rmdir "$log"

input Bash 'rm x' | hook_run >/dev/null
input Bash 'rm x' | hook_run >/dev/null
got=$(stats_run --by rule) || fail "stats: exit status $?"
[[ $got == 'permission-prompt: 2, 1 repeated, mode deny'* && $got == *'  permission-prompt: permission-prompt=2' ]] ||
    fail "stats: $got"
ok "workflow-hook-stats counts the denials"
