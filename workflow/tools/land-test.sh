#!/usr/bin/env bash
# Checks workflow-land in scratch repos with a stand-in scripts/check, a home and a state directory of its own.
# Usage: land-test.sh <workflow-land>
# shellcheck disable=SC2016,SC2329
set -euo pipefail

land=$(realpath "$1")
tmp=$(realpath "$(mktemp -d)")
export HOME=$tmp/home XDG_STATE_HOME=$tmp/state T=$tmp GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=$tmp/home/.gitconfig
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE XDG_CONFIG_HOME CLAUDE_PID CLAUDE_CODE_SESSION_ID
export XDG_RUNTIME_DIR=$tmp/run WORKFLOW_LAND_WAIT_SECONDS=0 WORKFLOW_LAND_POLL_SECONDS=0.1
mkdir "$HOME" "$XDG_RUNTIME_DIR"
printf '[user]\n\tname = test\n\temail = test@example.org\n[init]\n\tdefaultBranch = main\n' >"$GIT_CONFIG_GLOBAL"

finish() {
    local pids
    pids=$(jobs -p)
    # shellcheck disable=SC2086
    [[ -z $pids ]] || kill -TERM $pids 2>/dev/null || true
    touch "$tmp/stop"
    # shellcheck disable=SC2046
    [[ ! -s $tmp/daemons ]] || kill $(<"$tmp/daemons") 2>/dev/null || true
    sleep 0.3
    rm -rf -- "${tmp:?}"
}
trap finish EXIT

fail() {
    echo "FAILED: $*" >&2
    tail -n 30 "$tmp"/*.err >&2 2>/dev/null || true
    exit 1
}
ok() { echo "ok: $*"; }
eventually() { # <what> <command...>
    local what=$1
    shift
    for _ in $(seq 400); do
        if "$@" 2>/dev/null; then return 0; fi
        sleep 0.05
    done
    fail "timed out: $what"
}

# Logs what it was asked, fails when the tree has a file `broken`, and waits while $T/hold exists.
cat >"$tmp/check" <<'EOF'
#!/bin/sh
echo "$1 $(git rev-parse HEAD)" >>"$T/checks"
echo "${WORKFLOW_LAND_PLACE-}" >>"$T/places"
echo "${WORKFLOW_LAND_RUN-}" >"$T/run_seen"
echo "== first"
echo "fine"
echo "== second"
echo $$ >"$T/check.pid"
while [ -e "$T/hold" ] && [ ! -e "$T/stop" ]; do sleep 0.05; done
if [ -e broken ]; then echo "it is broken"; exit 1; fi
EOF
chmod +x "$tmp/check"

n=0
repo='' wt=''
new_repo() {
    wait
    n=$((n + 1))
    repo=$tmp/repo$n wt=$repo/.claude/worktrees/one
    rm -f -- "$tmp"/*.err "$tmp"/*.out "$tmp/hold" "$tmp/check.pid"
    : >"$tmp/checks"
    : >"$tmp/places"
    git init -q "$repo"
    mkdir "$repo/scripts"
    cp "$tmp/check" "$repo/scripts/check"
    echo /.claude/worktrees/ >"$repo/.gitignore"
    echo base >"$repo/shared"
    git -C "$repo" add -A
    git -C "$repo" commit -qm base
    cd "$repo"
    add_branch one
}
add_branch() { # <name>
    git -C "$repo" worktree add -q -b "$1" "$repo/.claude/worktrees/$1"
    change "$repo/.claude/worktrees/$1" "file-$1"
}
change() { # <checkout> <file> [content]
    echo "${3-$2}" >"$1/$2"
    git -C "$1" add -- "$2"
    git -C "$1" commit -qm "change $2"
}
at() { git -C "$repo" rev-parse "$1"; }
checks() { wc -l <"$tmp/checks"; }
exits() { # <status> <args...>
    local want=$1 got=0
    shift
    "$land" "$@" >"$tmp/land.out" 2>"$tmp/land.err" </dev/null || got=$?
    [[ $got == "$want" ]] || fail "exit $got, not $want: workflow-land $*"
}
says() { grep -qE -- "$1" "$tmp/${2-land}.err" || fail "it doesn't say '$1'"; }
refused() { # <status> <what it says> <args...>: nothing may have changed
    local status=$1 text=$2 main one
    shift 2
    main=$(at main) one=$(at one)
    exits "$status" "$@"
    says "$text"
    [[ $(at main) == "$main" ]] || fail "main moved"
    [[ $(at one) == "$one" && $(git -C "$wt" rev-parse HEAD) == "$one" ]] || fail "the branch moved"
    [[ $(git -C "$wt" symbolic-ref HEAD) == refs/heads/one ]] || fail "the worktree isn't on its branch"
}
verdict() { # <regex>: the last line of the output is the verdict
    local last
    last=$(tail -n 1 "$tmp/${2-land}.err")
    [[ $last =~ ^workflow-land:\ $1$ ]] || fail "the last line isn't a verdict matching '$1': $last"
}
landed() { # <branch>
    [[ ! -e $repo/.claude/worktrees/$1 ]] || fail "the worktree of $1 is still there"
    ! at "refs/heads/$1" >"$tmp/at.out" 2>&1 || fail "the branch $1 is still there"
    [[ -e $repo/file-$1 ]] || fail "the main checkout doesn't have the change of $1"
    [[ -z $(git -C "$repo" status --porcelain) ]] || fail "the main checkout isn't clean"
}

# Stand-ins for the harness's lock, which names the session's process, and for the transcript of agent x1.
ticks=$(awk '{ sub(/.*\) /, ""); print $20 }' "/proc/$$/stat")
lock_for_agent() { git -C "$repo" worktree lock --reason "claude agent agent-x1 (pid $$ start $ticks)" "$wt"; }
transcript=$HOME/.claude/projects/-a-repo/a-session/subagents/agent-x1.jsonl
mkdir -p "$(dirname "$transcript")"
entry() { # <entry as JSON, without its timestamp> [date]
    jq -c --arg at "$(date -u -d "${2-now}" +%FT%T.123Z)" '. + {timestamp: $at}' <<<"$1" >>"$transcript"
}
says_text() { entry '{"type":"assistant","message":{"stop_reason":"end_turn","content":[{"type":"text","text":"done"}]}}'; }
prompt_snapshot() { entry '{"type":"attachment","attachment":{"type":"prompt_snapshot"}}'; }
calls_tool() { entry '{"type":"assistant","message":{"stop_reason":"tool_use","content":[]}}'; }
tool_result() { entry "{\"type\":\"user\",\"message\":{\"content\":[]},\"toolUseResult\":$1}" "${2-now}"; }
notice() { # <task> <what it says>
    local text="<task-notification>\\n<task-id>$1</task-id>\\n$2\\n</task-notification>"
    entry "{\"type\":\"user\",\"origin\":{\"kind\":\"task-notification\"},\"message\":{\"content\":\"$text\"}}"
}
agent_ended() { # <what the case shows>: the branch lands although the lock is still there
    exits 0 one
    landed one
    ok "$1"
}
new_agent() {
    new_repo
    lock_for_agent
    : >"$transcript"
}

declare -A pid
start() { # <name> <args...>
    local name=$1
    shift
    env --default-signal=INT "$land" "$@" >"$tmp/$name.out" 2>"$tmp/$name.err" </dev/null &
    pid[$name]=$!
}
ends() { # <name> <status>
    local got=0
    wait "${pid[$1]}" || got=$?
    [[ $got == "$2" ]] || fail "$1 exited $got, not $2"
}
runs_dir=$tmp/run/workflow-locks
no_record() { [[ -z $(find "$runs_dir" -name 'land.*.run' 2>/dev/null) ]]; }
# A record is the pid, start ticks, repo, session, start time, command, start time again, the branch and the step.
record_says() { # <name> <branch> <step>
    local fields time='^[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}:[0-9]{2}$' ticks
    mapfile -t fields <"$runs_dir/land.${pid[$1]}.run"
    ticks=$(awk '{ sub(/.*\) /, ""); print $20 }' "/proc/${pid[$1]}/stat")
    [[ ${#fields[@]} -eq 9 && ${fields[0]} == "${pid[$1]}" && ${fields[1]} == "$ticks" ]] || return 1
    [[ ${fields[5]} == workflow-land* && ${fields[4]} == "${fields[6]}" && ${fields[4]} =~ $time ]] || return 1
    [[ ${fields[7]} == "$2" && ${fields[8]} == "$3" ]]
}
nth_check() { [[ $(checks) -ge $1 && -s $tmp/check.pid ]]; }
gone() { ! kill -0 "$1" 2>/dev/null; }

new_repo
change "$repo" notes
exits 0 one
says 'landed one'
says '^log: /'
verdict 'LANDED one at [0-9a-f]{9}'
landed one
[[ -z $(git rev-list --merges main) && $(git rev-list --count main) == 3 ]] || fail "the history isn't linear"
[[ -s $(sed -n 's/^log: //p' "$tmp/land.err") ]] || fail "no log"
[[ $(checks) == 1 ]] || fail "the check ran $(checks) times"
ok "a branch lands on a main that moved, and its worktree and branch go"

new_repo
base=$(at main)
exits 2
exits 2 one two
exits 2 --nope
exits 2 ''
exits 2 main
exits 0 --help
refused 2 'no branch two' two
verdict 'NOT LANDED two \(exit 2\): no branch two'
exits 2 --nope
verdict 'NOT LANDED \(exit 2\): unknown option .*'
git branch two
refused 2 'no worktree' two
ok "refusals: usage, a missing branch, a branch without a worktree"

echo x >"$wt/new"
refused 3 'uncommitted or untracked' one
verdict 'NOT LANDED one \(exit 3\): uncommitted.*'
rm "$wt/new"
echo x >>"$wt/shared"
refused 3 'uncommitted or untracked' one
git -C "$wt" add shared
refused 3 'uncommitted or untracked' one
git -C "$wt" reset -q --hard
ok "refusals: untracked, changed and staged files in the worktree"

git worktree lock "$wt"
refused 4 'locked: no reason given' one
git worktree unlock "$wt"
git worktree lock --reason "claude session (pid $$ start $ticks)" "$wt"
refused 4 'locked: claude session' one
git worktree unlock "$wt"
mkdir "$wt/target"
echo /target/ >>"$repo/.git/info/exclude"
(cd "$wt/target" && exec sleep 60) &
sleeper=$!
in_target() { [[ $(readlink "/proc/$sleeper/cwd") == "$wt/target" ]]; }
eventually "the process is in the worktree" in_target
refused 4 "process $sleeper " one
verdict "NOT LANDED one \\(exit 4\\): process $sleeper .*"
kill "$sleeper"
wait "$sleeper" 2>/dev/null || true
ok "refusals: a lock that names no agent, and a process in the worktree"

git checkout -q -b elsewhere
refused 3 "isn't on main" one
git checkout -q --detach main
refused 3 "isn't on main" one
git checkout -q main
change "$repo" recent
git read-tree "$base"
refused 3 'index differs' one
git read-tree HEAD
ok "refusals: the main checkout on another branch, detached, or with an old index"

[[ $(checks) == 0 ]] || fail "a refusal ran the check"
calls_tool
git worktree lock --reason "claude agent agent-x1 (pid $$ start 1)" "$wt"
exits 0 one
landed one
ok "a lock left over from an ended session doesn't count, and neither do ignored files"

new_agent
rm "$transcript"
refused 4 'agent x1 counts as running: it has no transcript' one
: >"$transcript"
refused 4 'agent x1 is still working' one
echo '{"type":"assistant","message":{"stop_reason":"end_tu' >"$transcript"
refused 4 'agent x1 is still working' one
: >"$transcript"
tool_result '{"stdout":""}'
refused 4 'agent x1 is still working' one
calls_tool
refused 4 'agent x1 is still working' one
says_text
agent_ended "an agent that works or has no transcript is refused, and one that ended lands under the harness's lock"

new_agent
says_text
entry '{"type":"user","message":{"content":"one more thing"}}'
refused 4 'agent x1 is still working' one
says_text
agent_ended "an agent resumed after it ended counts as working until it ends again"

new_agent
calls_tool
entry '{"type":"user","message":{"content":[{"type":"tool_result","content":"The user doesn'"'"'t want to proceed"}]}}'
refused 4 'agent x1 is still working' one
entry '{"type":"user","message":{"content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}}'
agent_ended "an agent stopped by the lead has ended"

new_agent
says_text
prompt_snapshot
agent_ended "an agent has ended when a prompt snapshot follows its last message"

new_agent
says_text
prompt_snapshot
entry '{"type":"user","message":{"content":"one more thing"}}'
refused 4 'agent x1 is still working' one
prompt_snapshot
refused 4 'agent x1 is still working' one
says_text
entry '{"type":"attachment","attachment":{"type":"queued_command","prompt":"one more thing"}}'
prompt_snapshot
refused 4 'agent x1 is still working' one
says_text
echo '{"type":"assistant","message":{"stop_reason":"end_tu' >>"$transcript"
prompt_snapshot
refused 4 'agent x1 is still working' one
says_text
agent_ended "a prompt snapshot hides neither a new prompt nor a damaged line"

new_agent
tool_result '{"backgroundTaskId":"b1"}'
tool_result '{"isAsync":true,"agentId":"a1"}'
says_text
refused 4 'agent x1 is waiting on its own background work \(a1, b1\)' one
notice b1 '<status>completed</status>'
says_text
refused 4 'agent x1 is waiting on its own background work \(a1\)' one
entry '{"type":"attachment","attachment":{"origin":{"kind":"task-notification"},"prompt":"<task-id>a1</task-id> <status>failed</status>"}}'
says_text
agent_ended "an agent waits until its background tasks and its own agents have ended"

# <agent id> <command...>: the command writes to that agent's transcript.
as_agent() {
    local transcript=${transcript%/*}/agent-$1.jsonl
    "${@:2}"
}
resumes() { tool_result "{\"success\":true,\"revivedAgentId\":\"$1\"}"; }
new_child() { # <status of the notice the parent got>
    new_agent
    rm -f -- "${transcript%/*}"/agent-a[0-9].jsonl
    tool_result '{"isAsync":true,"agentId":"a1"}'
    notice a1 "<status>$1</status>"
    says_text
    as_agent a1 calls_tool
}
waits_on_child='agent x1 is waiting on its own background work \(a1\)'

new_child completed
refused 4 "$waits_on_child" one
as_agent a1 tool_result '{"backgroundTaskId":"b1"}'
as_agent a1 says_text
refused 4 "$waits_on_child" one
as_agent a1 notice b1 '<status>completed</status>'
as_agent a1 says_text
agent_ended "an agent waits while one of its own works or waits, though it was told that one completed"

new_child killed
resumes a1
says_text
refused 4 "$waits_on_child" one
as_agent a1 says_text
agent_ended "an agent waits for one of its own that it resumed"

new_child completed
as_agent a1 says_text
as_agent a1 tool_result '{"isAsync":true,"agentId":"a2"}'
as_agent a1 tool_result '{"isAsync":true,"agentId":"x1"}'
as_agent a1 notice a2 '<status>completed</status>'
as_agent a1 notice x1 '<status>completed</status>'
as_agent a1 says_text
as_agent a2 calls_tool
refused 4 "$waits_on_child" one
as_agent a2 says_text
agent_ended "a child's own children count, and agents that name each other end the search"

new_child completed
tool_result '{"message":"stopped","task_id":"a1","task_type":"local_agent"}'
says_text
agent_ended "a child stopped with TaskStop in mid-call has ended"

new_child failed
agent_ended "a child that failed in mid-call has ended"

new_agent
rm -f -- "${transcript%/*}"/agent-a[0-9].jsonl
resumes a1
says_text
as_agent a1 calls_tool
agent_ended "a resumed agent that isn't the agent's own child doesn't count"

new_child completed
echo 5 >"${transcript%/*}/agent-a1.jsonl"
agent_ended "a child whose transcript can't be read doesn't hold the agent up"

new_agent
tool_result '{"backgroundTaskId":"b1"}'
tool_result '{"message":"stopped","task_id":"b1","task_type":"local_bash"}'
says_text
agent_ended "a task the agent stopped itself has ended"

new_agent
tool_result '{"backgroundTaskId":"b1"}'
tool_result '{"backgroundTaskId":"b2"}'
tool_result '{"backgroundTaskId":"b3"}'
entry '{"type":"api-request-blob","message":{"role":"user","content":"<system-reminder>\n<task-notification>\n<task-id>b1</task-id>\n<status>failed</status>\n</task-notification>\n</system-reminder>"}}'
printf '%s' '{"type":"user","message":{"content":"<task-notification>\n<task-id>b2</task-id>\n<status>failed</status>\n</task-notification>"},"isMeta":true,"rowSo' >>"$transcript"
entry '{"type":"user","message":{"content":[{"type":"tool_result","content":"<task-notification>\n<task-id>b3</task-id>\n<status>completed</status>"}]}}'
says_text
refused 4 'agent x1 is waiting on its own background work \(b3\)' one
notice b3 '<status>completed</status>'
says_text
agent_ended "a notice cut short on a full disk, or left only in the request sent, still ends its task"

new_agent
tool_result '{"taskId":"m1","timeoutMs":600000,"persistent":false}' '20 minutes ago'
tool_result '{"taskId":"m2","timeoutMs":600000,"persistent":false}' '5 minutes ago'
tool_result '{"taskId":"m3","timeoutMs":600000,"persistent":true}' '20 minutes ago'
notice m2 '<event>a line</event>'
says_text
refused 4 'background work \(m2, m3\)' one
notice m2 '<status>completed</status>'
tool_result '{"task_id":"m3"}'
says_text
agent_ended "a monitor has ended once its timeout has passed, unless it is persistent"

new_agent
tool_result '{"stdout":"{\"toolUseResult\":{\"backgroundTaskId\":\"b9\"}} Command running in background with ID: ''b9"}'
says_text
agent_ended "a task quoted from another transcript isn't the agent's own"

new_agent
WORKFLOW_LAND_WAIT_SECONDS=30 start land one
eventually "the landing waits" grep -q 'waiting up to 30s' "$tmp/land.err"
says 'agent x1 is still working; waiting'
no_record && fail "a waiting landing has no record"
says_text
ends land 0
says 'agent x1 ended after [0-9]+s'
verdict 'LANDED one at [0-9a-f]{9}'
landed one
no_record || fail "a landing left its record"
ok "a landing waits for an agent that is still working, and goes on once it has ended"

new_agent
began=${EPOCHREALTIME/./}
WORKFLOW_LAND_WAIT_SECONDS=1 exits 4 one
[[ $((${EPOCHREALTIME/./} - began)) -ge 1000000 ]] || fail "it didn't wait a second"
says 'waiting up to 1s'
verdict 'NOT LANDED one \(exit 4\): agent x1 is still working after waiting 1s'
[[ -d $wt ]] || fail "the worktree went"
ok "an agent that keeps working is refused after the wait"

began=${EPOCHREALTIME/./}
WORKFLOW_LAND_WAIT_SECONDS=30 exits 4 --no-wait one
[[ $((${EPOCHREALTIME/./} - began)) -lt 10000000 ]] || fail "--no-wait waited"
! grep -q 'waiting up to' "$tmp/land.err" || fail "--no-wait waited"
verdict 'NOT LANDED one \(exit 4\): agent x1 is still working'
exits 2 --no-wait --check
verdict 'NOT LANDED \(exit 2\): --no-wait goes before a branch.*'
exits 2 --no-wait
WORKFLOW_LAND_WAIT_SECONDS=soon exits 2 one
verdict 'NOT LANDED one \(exit 2\): WORKFLOW_LAND_WAIT_SECONDS must be.*'
ok "--no-wait refuses at once, and is a usage error with --check"

new_agent
tool_result '{"backgroundTaskId":"b1"}'
says_text
WORKFLOW_LAND_WAIT_SECONDS=30 exits 4 one
! grep -q 'waiting up to' "$tmp/land.err" || fail "it waited for background work"
verdict 'NOT LANDED one \(exit 4\): agent x1 is waiting on its own background work.*'
new_repo
mkdir "$wt/target"
echo /target/ >>"$repo/.git/info/exclude"
(cd "$wt/target" && exec sleep 60) &
sleeper=$!
eventually "the process is in the worktree" in_target
WORKFLOW_LAND_WAIT_SECONDS=30 exits 4 one
! grep -q 'waiting up to' "$tmp/land.err" || fail "it waited for a process"
kill "$sleeper"
wait "$sleeper" 2>/dev/null || true
ok "background work and a process in the worktree are refused at once"

new_agent
WORKFLOW_LAND_WAIT_SECONDS=30 start land one
eventually "the landing waits" grep -q 'waiting up to 30s' "$tmp/land.err"
kill -TERM "${pid[land]}"
ends land 143
verdict 'NOT LANDED one \(exit 143\): stopped.*'
no_record || fail "a landing stopped while it waited left its record"
[[ -d $wt ]] || fail "the worktree went"
ok "a landing can be stopped while it waits for an agent"

new_repo
git rm -q scripts/check
git commit -qm 'no check'
git -C "$wt" rm -q scripts/check
git -C "$wt" commit -qm 'no check'
refused 2 'no scripts/check' one
(cd "$wt" && exits 2 --check)
ok "a repo without scripts/check is refused"

new_repo
change "$repo" shared ours
change "$wt" shared theirs
refused 5 'conflicts with main in: shared' one
verdict 'NOT LANDED one \(exit 5\): one conflicts.*'
[[ -z $(git -C "$wt" status --porcelain) ]] || fail "the conflict left something behind"
[[ $(checks) == 0 ]] || fail "the check ran on a conflict"
ok "a conflict is undone"

new_repo
change "$wt" broken
change "$repo" notes
refused 6 'it is broken' one
verdict 'NOT LANDED one \(exit 6\): scripts/check failed.*'
says '== second'
! grep -q 'fine' "$tmp/land.err" || fail "it prints more than the failing part"
says '^log: /'
grep -q 'fine' "$(sed -n 's/^log: //p' "$tmp/land.err")" || fail "the log isn't whole"
exits 6 one
[[ $(checks) == 2 ]] || fail "a failure was taken for a pass"
ok "a failed check stops the landing, prints its failing part and undoes the rebase"

counter() { cat "$runs_dir/machine.seq" 2>/dev/null || echo 0; }
new_repo
touch "$tmp/hold"
number=$(($(counter) + 1))
start land one
eventually "the check runs" nth_check 1
record_says land one checking || fail "the record of a landing that is checking is wrong"
place=$(<"$tmp/places")
land_ticks=$(awk '{ sub(/.*\) /, ""); print $20 }' "/proc/${pid[land]}/stat")
[[ $place == "${pid[land]}:$land_ticks:$number:$runs_dir" ]] || fail "the check sees the place '$place'"
change "$repo" notes
rm "$tmp/hold"
ends land 0
landed one
no_record || fail "a landing left its record"
[[ $(checks) == 2 ]] || fail "the check ran $(checks) times"
# The second check starts from the commit the first one passed.
[[ $(sed -n '2s/ .*//p' "$tmp/checks") == "$(sed -n '1s/.* //p' "$tmp/checks")" ]] ||
    fail "the second check doesn't build on the first"
[[ -e notes ]] || fail "main's own change is lost"
ok "main moving once: rebased, checked again from the first pass, and landed"
[[ $(<"$tmp/places") == "$place"$'\n'"$place" && $(counter) == "$number" ]] ||
    fail "the places of the two attempts are '$(<"$tmp/places")', and the counter is $(counter)"
ok "a landing draws one place, which its check sees in both attempts"

new_repo
number=$(counter)
(cd "$wt" && WORKFLOW_LAND_PLACE=1:2:3:x exits 0 --check)
[[ $(wc -l <"$tmp/places") == 1 && -z $(<"$tmp/places") ]] || fail "--check passes on the place '$(<"$tmp/places")'"
[[ $(counter) == "$number" ]] || fail "--check drew a number"
new_repo
XDG_RUNTIME_DIR=$tmp/none WORKFLOW_LAND_PLACE=1:2:3:x exits 0 one
[[ $(wc -l <"$tmp/places") == 1 && -z $(<"$tmp/places") ]] ||
    fail "without a runtime directory the check sees the place '$(<"$tmp/places")'"
[[ $(counter) == "$number" ]] || fail "a landing without a runtime directory drew a number"
ok "--check and a landing without a runtime directory have no place, and don't pass on an inherited one"

new_repo
touch "$tmp/hold"
WORKFLOW_LAND_RUN=1:2 start land one
eventually "the check runs" nth_check 1
run_ticks=$(awk '{ sub(/.*\) /, ""); print $20 }' "/proc/${pid[land]}/stat")
[[ $(<"$tmp/run_seen") == "${pid[land]}:$run_ticks" ]] || fail "a landing's check sees the run '$(<"$tmp/run_seen")'"
rm "$tmp/hold"
ends land 0
new_repo
touch "$tmp/hold"
cd "$wt"
WORKFLOW_LAND_RUN=1:2 start check --check
cd "$repo"
eventually "the check runs" nth_check 1
run_ticks=$(awk '{ sub(/.*\) /, ""); print $20 }' "/proc/${pid[check]}/stat")
[[ $(<"$tmp/run_seen") == "${pid[check]}:$run_ticks" ]] || fail "--check's check sees the run '$(<"$tmp/run_seen")'"
rm "$tmp/hold"
ends check 0
ok "the check of a landing and of --check knows its run, and not an inherited one"

# Moves main during every check.
moving='main=$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")
if [ -e "$T/move" ]; then date +%N >>"$main/moving"; git -C "$main" add moving; git -C "$main" commit -qm move; fi'
new_repo
printf '%s\n' "$moving" >>scripts/check
git commit -qam 'move main'
touch "$tmp/move"
exits 7 one
says 'main moved twice'
rm "$tmp/move"
[[ $(checks) == 2 ]] || fail "the check ran $(checks) times"
[[ $(git rev-list --count main) == 4 && ! -e file-one && -d $wt ]] || fail "main has more than its own commits"
[[ -z $(git -C "$wt" status --porcelain) && -e $wt/file-one ]] || fail "the branch isn't whole"
tested=$(at one)
exits 0 one
landed one
[[ $(sed -n '3s/ .*//p' "$tmp/checks") == "$tested" ]] || fail "the next try doesn't build on the pass"
ok "main moving twice stops it, and the next try builds on the pass"

new_repo
echo mine >file-one
main=$(at main)
exits 3 one
says 'refused the fast-forward'
[[ $(at main) == "$main" && $(<file-one) == mine && -d $wt ]] || fail "it touched the main checkout"
rm file-one
exits 0 one
landed one
[[ $(checks) == 1 ]] || fail "the pass wasn't used"
ok "a fast-forward that would overwrite a file in the main checkout stops, and the next try needs no check"

new_repo
add_branch two
touch "$tmp/hold"
start first one
eventually "the first check runs" nth_check 1
start second two
eventually "the second waits" grep -q 'waiting for another landing in this repo (one, pid' "$tmp/second.err"
record_says second two waiting || fail "the record of a waiting landing is wrong"
start third one
eventually "the third waits" grep -q 'waiting for another landing' "$tmp/third.err"
kill -TERM "${pid[third]}"
ends third 143
[[ ! -e $runs_dir/land.${pid[third]}.run ]] || fail "a landing stopped while it waited left its record"
[[ $(checks) == 1 ]] || fail "two landings ran at once"
rm "$tmp/hold"
ends first 0
ends second 0
no_record || fail "a landing left its record"
landed one
landed two
[[ $(checks) == 2 ]] || fail "the check ran $(checks) times"
ok "a second landing waits for the first, and can be stopped while it waits"

new_repo
(cd "$wt" && exits 0 --check)
says 'passed'
verdict 'CHECK PASSED [0-9a-f]{9}'
pass=$(at one)
[[ $(<"$tmp/checks") == "$(at main) $pass" ]] || fail "--check doesn't start from the merge base"
(cd "$wt/scripts" && exits 0 --check)
[[ $(checks) == 1 ]] || fail "a recorded commit was checked again"
exits 0 one
says 'not checking again'
says '^log: /'
landed one
[[ $(checks) == 1 ]] || fail "the pass wasn't used"
ok "a pass recorded by --check lands without another check when main hasn't moved"

# The stand-in for a check that skips notes: its argument decides what it looks at.
new_repo
(cd "$wt" && exits 0 --check)
pass=$(at one)
change "$repo" notes
exits 0 one
landed one
[[ $(sed -n '2s/ .*//p' "$tmp/checks") == "$pass" ]] || fail "the landing doesn't start from the pass"
[[ $(git diff --name-only "$pass" main) == notes ]] || fail "the check would see more than main's notes"
ok "after a rebase onto notes, only the notes are left to check"

new_repo
(cd "$wt" && exits 0 --check)
pass=$(at one)
change "$repo" broken
refused 6 'it is broken' one
[[ $(sed -n '2s/ .*//p' "$tmp/checks") == "$pass" ]] || fail "the landing doesn't start from the pass"
ok "after a rebase that brings in code, the pass isn't taken for the new commit"

new_repo
(cd "$wt" && exits 0 --check)
pass=$(at one)
change "$wt" more
(cd "$wt" && exits 0 --check)
[[ $(sed -n 2p "$tmp/checks") == "$pass $(at one)" ]] || fail "the second --check doesn't start from the first"
ok "--check builds on the branch's own earlier pass"

new_repo
echo x >"$wt/new"
(cd "$wt" && refused 3 'commit them first' --check)
verdict 'CHECK FAILED \(exit 3\): uncommitted.*'
rm "$wt/new"
change "$wt" broken
(cd "$wt" && refused 6 'it is broken' --check)
(cd "$wt" && exits 6 --check)
[[ $(checks) == 2 ]] || fail "a failure was recorded as a pass"
exits 0 --check
says 'nothing to check'
ok "--check refuses uncommitted files and doesn't record a failure"

new_repo
touch "$tmp/hold"
cd "$wt"
start check --check
cd "$repo"
eventually "the check runs" nth_check 1
no_record || fail "--check wrote a landing record"
touch "$wt/new"
rm "$tmp/hold"
ends check 3
rm "$wt/new"
(cd "$wt" && exits 0 --check)
[[ $(checks) == 2 ]] || fail "a check of a worktree that changed was recorded"
ok "--check doesn't record a pass when the worktree changed meanwhile"

for signal in TERM:143 INT:130; do
    new_repo
    change "$repo" notes
    main=$(at main) one=$(at one)
    touch "$tmp/hold"
    start land one
    eventually "the check runs" nth_check 1
    check_pid=$(<"$tmp/check.pid")
    kill -s "${signal%:*}" "${pid[land]}"
    ends land "${signal#*:}"
    says 'main is untouched'
    verdict "NOT LANDED one \\(exit ${signal#*:}\\): stopped.*" land
    gone "$check_pid" || fail "the check still runs"
    no_record || fail "a stopped landing left its record"
    [[ $(at main) == "$main" && $(at one) == "$one" ]] || fail "a branch moved"
    [[ -z $(git -C "$wt" status --porcelain) ]] || fail "the worktree isn't clean"
    rm "$tmp/hold"
    exits 0 one
    landed one
done
ok "SIGTERM and SIGINT stop the check, undo the rebase and leave main, and the next try lands"

new_repo
touch "$tmp/hold"
start land one
eventually "the check runs" nth_check 1
check_pid=$(<"$tmp/check.pid")
kill -KILL "${pid[land]}"
wait "${pid[land]}" 2>/dev/null || true
# Nothing could remove it. A reader drops it because the pid's start ticks no longer match.
[[ -e $runs_dir/land.${pid[land]}.run ]] || fail "a killed landing's record is gone"
gone "${pid[land]}" || fail "the killed landing still runs"
rm "$tmp/hold" "$runs_dir/land.${pid[land]}.run"
eventually "the stranded check ends" gone "$check_pid"
exits 0 one
landed one
no_record || fail "a landing left its record"
ok "a landing has a record per step until it ends; a killed one leaves it, and the next landing lands"

new_repo
XDG_RUNTIME_DIR=$tmp/none exits 0 one
landed one
[[ ! -e $tmp/none ]] || fail "it made the runtime directory"
no_record || fail "a landing left its record"
ok "without a runtime directory a landing writes nothing"

new_repo
cat >scripts/check <<'EOF'
#!/bin/sh
trap '' TERM
echo $$ >"$T/check.pid"
echo >>"$T/checks"
while [ ! -e "$T/stop" ]; do sleep 0.05; done
EOF
git commit -qam 'a check that ignores SIGTERM'
start land one
eventually "the check runs" nth_check 1
kill -TERM "${pid[land]}"
ends land 143
gone "$(<"$tmp/check.pid")" || fail "the check still runs"
ok "a check that ignores SIGTERM is killed"

new_repo
cat >scripts/check <<'EOF'
#!/bin/sh
sleep 60 >/dev/null 2>&1 &
echo $! >>"$T/daemons"
EOF
git commit -qam 'a check that leaves a process'
add_branch two
exits 0 one
says 'not cleaned up: process'
[[ $(at main) == "$(at one)" && -d $wt ]] || fail "the worktree went from under a process"
start two two
eventually "the next landing gets the lock" gone "${pid[two]}"
ends two 0
mapfile -t daemons <"$tmp/daemons"
[[ ${#daemons[@]} == 2 ]] || fail "the check ran ${#daemons[@]} times"
kill "${daemons[@]}"
for daemon in "${daemons[@]}"; do eventually "the processes end" gone "$daemon"; done
rm "$tmp/daemons"
exits 0 one
says 'in main already'
landed one
exits 0 two
landed two
[[ ! -e $tmp/daemons ]] || fail "a branch already in main was checked again"
ok "a process the check leaves keeps the worktree but not the lock, and a rerun cleans up"

new_repo
out=$("$land" one 2>&1 | tail -n 1)
[[ $out =~ ^workflow-land:\ LANDED\ one\ at\  ]] || fail "tail -n 1 doesn't show the verdict of a landing: $out"
new_repo
echo x >"$wt/new"
out=$("$land" one 2>&1 | tail -n 1) || true
[[ $out =~ ^workflow-land:\ NOT\ LANDED\ one\ \(exit\ 3\) ]] || fail "tail -n 1 doesn't show the verdict of a refusal: $out"
ok "the verdict is the last line, also through tail"

new_repo
change "$repo" notes
GIT_AUTHOR_EMAIL=t@example.invalid change "$wt" bad
GIT_AUTHOR_EMAIL=u@example.invalid change "$wt" worse
refused 8 "the first [0-9a-f]{9} \\(change bad\\), whose author is t@example.invalid" one
verdict "NOT LANDED one \\(exit 8\\): commits with a test's email: 2, .*"
[[ $(checks) == 0 ]] || fail "a branch with a test's author was checked"
new_repo
GIT_COMMITTER_EMAIL=T@EXAMPLE.INVALID change "$wt" bad
bad=$(at one)
refused 8 "1, the first ${bad:0:9} \\(change bad\\), whose committer is T@EXAMPLE.INVALID" one
[[ $(checks) == 0 ]] || fail "a branch with a test's committer was checked"
(cd "$wt" && refused 8 'whose committer is' --check)
(cd "$wt" && exits 8 --check)
verdict "CHECK FAILED \\(exit 8\\): commits with a test's email: .*"
[[ $(checks) == 0 ]] || fail "--check ran the check on a test's commit"
change "$repo" notes
exits 0 one
landed one
ok "commits with a test's email are refused, unless the rebase writes a new committer"

new_repo
GIT_AUTHOR_EMAIL=t@example.invalid change "$repo" notes
add_branch two
(cd "$repo/.claude/worktrees/two" && exits 0 --check)
exits 0 two
landed two
exits 0 one
landed one
ok "a test's email on a commit already in main doesn't matter"

# Records of the running checks, which --check and a landing both write.
state_dir() { echo "$tmp"/state/workflow-land/repo"$n"-*; }
begin() { # <name> <checkout> <args...>: starts it there and waits until its check runs
    local name=$1 dir=$2 want=1
    shift 2
    [[ ! -e $tmp/checks ]] || want=$(($(checks) + 1))
    rm -f -- "$tmp/check.pid"
    cd "$dir"
    start "$name" "$@"
    cd "$repo"
    eventually "the check of $name runs" nth_check "$want"
}
stop_run() { # <name>
    kill -TERM "${pid[$1]}"
    ends "$1" 143
}
silent() { # <name>: nothing on stderr but what every check prints
    ! grep -vE '^(workflow-land: (checking |CHECK PASSED |[0-9a-f]{9} passed$)|log: )' "$tmp/$1.err" >&2 || fail "$1 says more than usual"
}
copy_branch() { # <name> <commit>...: a worktree on main with the commits cherry-picked
    local name=$1
    shift
    git -C "$repo" worktree add -q -b "$name" "$repo/.claude/worktrees/$name" main
    git -C "$repo/.claude/worktrees/$name" cherry-pick "$@" >"$tmp/pick.out"
}
who() { # <kind> <branch> <name of the run>
    echo "a $1 of $2 at $(at "$2" | cut -c 1-9) \\(pid ${pid[$3]}, since [0-9-]{10} [0-9:]{8}, in $repo/.claude/worktrees/$2\\)"
}
no_running() { [[ -z $(find "$(state_dir)/running" -type f) ]]; }

new_repo
touch "$tmp/hold"
begin first "$wt" --check
silent first
begin second "$wt" --check
says "these commits are already being checked by $(who --check one first)" second
rm "$tmp/hold"
ends first 0
ends second 0
verdict 'CHECK PASSED [0-9a-f]{9}' second
no_running || fail "a passed check left its record"
ok "a second check of the same commit says who is checking it, and passes too"

new_repo
change "$repo" notes
copy_branch two one
[[ $(at one) != "$(at two)" ]] || fail "the copy isn't rebased"
touch "$tmp/hold"
begin first "$wt" --check
begin second "$repo/.claude/worktrees/two" --check
says "these commits are already being checked by $(who --check one first)" second
stop_run first
stop_run second
no_running || fail "a stopped check left its record"
ok "the same work rebased onto a main that moved counts as the same"

new_repo
change "$repo" notes
copy_branch two one
change "$repo/.claude/worktrees/two" more
touch "$tmp/hold"
begin small "$wt" --check
begin big "$repo/.claude/worktrees/two" --check
says "this check also covers the commits being checked by $(who --check one small)" big
stop_run small
begin small "$wt" --check
says "these commits and more are already being checked by $(who --check two big)" small
stop_run small
stop_run big
ok "a check of more commits, or of a part of them, says which way round it is"

new_repo
copy_branch two one
touch "$tmp/hold"
begin check "$wt" --check
begin land "$repo" two
says "these commits are already being checked by $(who --check one check)" land
stop_run check
begin check "$wt" --check
says "these commits are already being checked by $(who landing two land)" check
rm "$tmp/hold"
ends land 0
ends check 0
no_running || fail "a landing left its record"
ok "a landing and a --check see each other"

new_repo
add_branch two
touch "$tmp/hold"
begin first "$wt" --check
begin second "$repo/.claude/worktrees/two" --check
silent second
rm "$tmp/hold"
ends first 0
ends second 0
ok "a check of other work says nothing"

# Records made to order, under this shell's pid, from the one a real run wrote.
new_repo
change "$wt" more
touch "$tmp/hold"
begin first "$wt" --check
mapfile -t real <"$(state_dir)/running/${pid[first]}"
stop_run first
rm "$tmp/hold"
real[0]=$$ real[1]=$ticks
[[ ${#real[@]} == 9 ]] || fail "the record of two commits has ${#real[@]} lines"
made=$(state_dir)/running/$$
check_again() {
    rm -f -- "$(state_dir)/passed/$(at one)"
    (cd "$wt" && exits 0 --check)
}
probe() { # <line of a record>...
    printf '%s\n' "$@" >"$made"
    check_again
}
speaks() {
    probe "${real[@]}"
    says "these commits are already being checked by a --check of one at .* \\(pid $$, "
}
mute() { # <line of a record>...
    speaks
    probe "$@"
    silent land
}
zeros=0000000000000000000000000000000000000000
mute "${real[0]}" 1 "${real[@]:2}"
mute nobody "${real[@]:1}"
mute "${real[@]:0:2}" other "${real[@]:3}"
mute "${real[@]:0:5}" nothing "${real[@]:6}"
mute "${real[@]:0:7}"
mute garbage
mute ''
mute "${real[@]:0:7}" "$zeros"
mute "${real[@]:0:7}" "$zeros" "${real[7]}"
speaks
chmod 000 "$made"
check_again
silent land
rm -f -- "$made"
ok "stale, broken, unreadable and unrelated records say nothing and the check passes"

new_repo
touch "$tmp/hold"
begin first "$wt" --check
first_check=$(<"$tmp/check.pid")
begin second "$wt" --check
says 'already being checked' second
stop_run second
kill -KILL "${pid[first]}"
wait "${pid[first]}" 2>/dev/null || true
[[ -e $(state_dir)/running/${pid[first]} ]] || fail "a killed check's record is gone"
begin second "$wt" --check
silent second
rm "$tmp/hold"
ends second 0
eventually "the stranded check ends" gone "$first_check"
ok "the record a killed check leaves says nothing"

new_repo
(cd "$wt" && exits 0 --check)
rm -r -- "$(state_dir)/running"
touch "$(state_dir)/running"
rm -- "$(state_dir)/passed/$(at one)"
(cd "$wt" && exits 0 --check)
silent land
[[ $(checks) == 2 ]] || fail "the check ran $(checks) times"
ok "a check runs as usual when no record can be written"

new_repo
change "$wt" broken
(cd "$wt" && exits 6 --check)
no_running || fail "a failed check left its record"
ok "a failed check leaves no record"

[[ -z $(find "$tmp/state" -name '.*' -type f) ]] || fail "temporary records left"
cd "$tmp"
echo "all passed"
