#!/usr/bin/env bash
# Checks workflow-checkin's report on agents against stand-in transcripts, in a scratch repo with a home of its own.
# Usage: checkin-test.sh <workflow-checkin> [workflow-slots [workflow-notes]]; without the later ones, they come
# from PATH.
# shellcheck disable=SC2016
set -euo pipefail

checkin=$(realpath "$1")
slots=''
[[ $# -lt 2 ]] || slots=$(realpath "$2")
notes_tool=workflow-notes
[[ $# -lt 3 ]] || notes_tool=$(realpath "$3")
tmp=$(realpath "$(mktemp -d)")
export HOME=$tmp/home GIT_CONFIG_NOSYSTEM=1
export WORKFLOW_REPOS_DIR=$tmp/repos WORKFLOW_NOTES_DIR=$tmp/notes XDG_RUNTIME_DIR=$tmp/run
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
projects=$HOME/.claude/projects/${repo//[^a-zA-Z0-9]/-}/a-session/subagents
mkdir -p "$projects"

transcript=
entry() { # <entry as JSON, without its timestamp> [date]
    jq -c --arg at "$(date -u -d "${2-now}" +%FT%T.123Z)" '. + {timestamp: $at}' <<<"$1" >>"$transcript"
}
says_text() { entry '{"type":"assistant","message":{"stop_reason":"end_turn","content":[{"type":"text","text":"done"}]}}'; }
prompt_snapshot() { entry '{"type":"attachment","attachment":{"type":"prompt_snapshot"}}'; }
calls_tool() { entry '{"type":"assistant","message":{"stop_reason":"tool_use","content":[]}}'; }
tool_result() { entry "{\"type\":\"user\",\"message\":{\"content\":[]},\"toolUseResult\":$1}" "${2-now}"; }
new_agent() { # <id> <minutes since its last write>
    transcript=$projects/agent-$1.jsonl
    : >"$transcript"
}
aged() { touch -d "$2 minutes ago" "$projects/agent-$1.jsonl"; }
report() { (cd "$repo" && "$checkin" 2>&1 | grep '^agent:' || true); }
reports() { # <id> <pattern> <what the case shows>
    report | grep -q "agent-$1).*$2" || fail "$3: expected a line on agent-$1 matching $2, got: $(report)"
    ok "$3"
}
silent() { # <id> <what the case shows>
    ! report | grep -q "agent-$1)" || fail "$2: unexpected line on agent-$1: $(report)"
    ok "$2"
}

new_agent waits
tool_result '{"backgroundTaskId":"b1"}'
tool_result '{"isAsync":true,"agentId":"a1"}'
says_text
aged waits 60
reports waits 'waited on its own background work (a1 b1) for 60 min' "an agent waiting on real work past 45 minutes is reported"
aged waits 30
silent waits "an agent waiting for less than 45 minutes isn't"

new_agent ended
tool_result '{"backgroundTaskId":"b1"}'
entry '{"type":"user","origin":{"kind":"task-notification"},"message":{"content":"<task-id>b1</task-id> <status>completed</status>"}}'
says_text
aged ended 120
silent ended "an agent whose work has ended isn't reported"

new_agent cut
tool_result '{"backgroundTaskId":"b1"}'
tool_result '{"backgroundTaskId":"b2"}'
entry '{"type":"api-request-blob","message":{"role":"user","content":"<task-notification>\n<task-id>b1</task-id>\n<status>failed</status>\n</task-notification>"}}'
printf '%s' '{"type":"user","message":{"content":"<task-notification>\n<task-id>b2</task-id>\n<status>failed</status>' >>"$transcript"
tool_result '{}'
says_text
aged cut 120
silent cut "a notice cut short on a full disk, or only in the request sent, still ends its task"

new_agent stopped
tool_result '{"backgroundTaskId":"b1"}'
tool_result '{"message":"stopped","task_id":"b1","task_type":"local_bash"}'
says_text
aged stopped 120
silent stopped "an agent that stopped its own task isn't reported"

new_agent expired
tool_result '{"taskId":"m1","timeoutMs":600000,"persistent":false}' '3 hours ago'
says_text
aged expired 120
silent expired "an agent whose Monitor passed its timeout isn't reported"

new_agent quoted
tool_result '{"stdout":"{\"toolUseResult\":{\"backgroundTaskId\":\"b9\"}} Command running in background with ID: ''b9"}'
says_text
aged quoted 120
silent quoted "an agent that only quoted another transcript isn't reported"

new_agent parent
tool_result '{"isAsync":true,"agentId":"a9"}'
entry '{"type":"user","origin":{"kind":"task-notification"},"message":{"content":"<task-id>a9</task-id> <status>completed</status>"}}'
says_text
aged parent 15
wt=$repo/.claude/worktrees/agent-parent
git -C "$repo" worktree add -q -b worktree-agent-parent "$wt"
git -C "$wt" commit -q --allow-empty -m "step 1"
jq -n --arg wt "$wt" '{agentType: "worker", spawnDepth: 1, worktreePath: $wt}' >"$projects/agent-parent.meta.json"
new_agent a9
calls_tool
silent parent "a worker whose coder is at work isn't taken for stopped"
says_text
reports parent 'stopped 15 min ago with worktree-agent-parent not in main' "it is once the coder has ended"
tool_result '{"backgroundTaskId":"b1"}'
says_text
aged parent 50
reports parent 'waited on its own background work (a9) for 50 min' "a worker whose coder waits on a run waits on the coder"
git -C "$repo" worktree remove "$wt"
git -C "$repo" branch -qD worktree-agent-parent
rm "$projects"/agent-parent.* "$projects/agent-a9.jsonl"

new_agent stuck
calls_tool
aged stuck 30
reports stuck 'working, no transcript write for 30 min' "an agent working with no write for 20 minutes is reported"
aged stuck 5
silent stuck "an agent working with a recent write isn't"

new_agent snapshot
says_text
prompt_snapshot
aged snapshot 30
silent snapshot "an agent has ended when a prompt snapshot follows its last message"
entry '{"type":"user","message":{"content":"one more thing"}}'
prompt_snapshot
aged snapshot 30
reports snapshot 'working, no transcript write for 30 min' "a prompt snapshot doesn't hide a new prompt"
says_text
entry '{"type":"attachment","attachment":{"type":"queued_command","prompt":"one more thing"}}'
prompt_snapshot
aged snapshot 30
reports snapshot 'working, no transcript write for 30 min' "a prompt snapshot doesn't hide a queued prompt"
rm "$projects/agent-snapshot.jsonl"

new_agent killed
calls_tool
aged killed 30
transcript=$projects/agent-parent.jsonl
tool_result '{"message":"stopped","task_id":"killed","task_type":"local_agent"}' '29 minutes ago'
silent killed "an agent stopped with TaskStop mid-call isn't reported"
aged killed 20
reports killed 'working, no transcript write for 20 min' "an agent resumed after a TaskStop is reported again"
rm "$projects/agent-killed.jsonl" "$projects/agent-parent.jsonl"

wt=$repo/.claude/worktrees/agent-idle
git -C "$repo" worktree add -q -b worktree-agent-idle "$wt"
git -C "$wt" commit -q --allow-empty -m "step 1"
new_agent idle
jq -n --arg wt "$wt" '{agentType: "worker", spawnDepth: 1, worktreePath: $wt}' >"$projects/agent-idle.meta.json"
says_text
aged idle 15
reports idle 'stopped 15 min ago with worktree-agent-idle not in main' \
    "a worker stopped past 10 minutes with its branch not in main is reported"
aged idle 5
silent idle "a worker stopped for less than 10 minutes isn't"
jq '.spawnDepth = 2' "$projects/agent-idle.meta.json" >"$tmp/meta" && mv "$tmp/meta" "$projects/agent-idle.meta.json"
aged idle 15
silent idle "a coder, whose branch goes to its worker, isn't"
jq '.spawnDepth = 1' "$projects/agent-idle.meta.json" >"$tmp/meta" && mv "$tmp/meta" "$projects/agent-idle.meta.json"
mkdir -p "$repo/.claude"
echo worktree-agent-idle >"$repo/.claude/parked-branches.txt"
aged idle 15
silent idle "a worker whose branch is parked isn't"
rm "$repo/.claude/parked-branches.txt"
git -C "$repo" merge -q --ff-only worktree-agent-idle
aged idle 15
silent idle "a worker whose branch is in main isn't"

shared_report() { (cd "$repo" && "$checkin" 2>&1 | grep '^shared file:' || true); }
for id in w1 c1 w2; do
    git -C "$repo" worktree add -q -b "worktree-agent-$id" "$repo/.claude/worktrees/agent-$id"
done
echo '{"agentType":"coder","parentAgentId":"w1"}' >"$projects/agent-c1.meta.json"
echo worker >"$repo/.claude/worktrees/agent-w1/f"
echo coder >"$repo/.claude/worktrees/agent-c1/f"
[[ -z $(shared_report) ]] || fail "a file a worker and its coder both changed isn't reported, got: $(shared_report)"
ok "a file a worker and its coder both changed isn't reported"
echo other >"$repo/.claude/worktrees/agent-w2/f"
shared_report | grep -q '^shared file: f: agent-c1 agent-w1 agent-w2$' ||
    fail "a file another worker also changed is reported with all three, got: $(shared_report)"
ok "a file another worker also changed is reported with all three"

locks=$XDG_RUNTIME_DIR/workflow-locks
mkdir -p "$locks"
sleep 600 &
holder=$!
trap 'kill "$holder" 2>/dev/null || true; rm -rf "${tmp:?}"' EXIT
stat=$(<"/proc/$holder/stat")
stat=${stat##*) }
# shellcheck disable=SC2086
set -- $stat
ticks=${20}
hold() { # <file> <pid> <ticks> <minutes held> <options and command> [minutes since the wrapper started]
    printf '%s\n' "$2" "$3" "repo (worktree w)" "a session" "$(date -d "${6:-$4} minutes ago" '+%F %T')" "$5" >"$locks/$1"
    touch -d "$4 minutes ago" "$locks/$1"
}
lock_report() { (cd "$repo" && "$checkin" 2>&1 | grep '^lock:' || true); }
hold "need-gpu.lock.$holder.holder" "$holder" "$ticks" 25 "--quiet --need=gpu python bench.py "
hold "machine.lock.$holder.holder" "$holder" "$ticks" 25 "--quiet --need=gpu python bench.py "
[[ $(lock_report | grep -c "held 25 min by repo (worktree w), session \"a session\", pid $holder: --quiet") == 1 ]] ||
    fail "a quiet hold past 10 minutes is reported once per process, got: $(lock_report)"
ok "a quiet hold past 10 minutes is reported once per process"
rm -f "$locks"/*.holder
hold "need-gpu.lock.$holder.holder" "$holder" "$ticks" 5 "--quiet --need=gpu python bench.py "
[[ -z $(lock_report) ]] || fail "a quiet hold of 5 minutes isn't reported, got: $(lock_report)"
ok "a quiet hold of 5 minutes isn't reported"
rm -f "$locks"/*.holder
hold "machine.lock.$holder.holder" "$holder" "$ticks" 10 "--build cargo build "
[[ -z $(lock_report) ]] || fail "a build hold of 10 minutes isn't reported, got: $(lock_report)"
ok "a build hold of 10 minutes isn't reported"
hold "machine.lock.$holder.holder" "$holder" "$ticks" 16 "--build cargo build "
lock_report | grep -q "held 16 min.*--build" || fail "a build hold past 15 minutes is reported, got: $(lock_report)"
ok "a build hold past 15 minutes is reported"
rm -f "$locks"/*.holder
hold "machine.lock.$holder.holder" "$holder" "$((ticks + 1))" 60 "--quiet python bench.py "
hold "machine.gate.$holder.holder" "$holder" "$ticks" 60 "--quiet python bench.py "
[[ -z $(lock_report) ]] || fail "a dead holder's record and a waiter aren't reported, got: $(lock_report)"
ok "a dead holder's record and a waiter aren't reported"
rm -f "$locks"/*.holder
hold "need-gpu.lock.$holder.holder" "$holder" "$ticks" 3 "--need=gpu python test.py " 13
[[ -z $(lock_report) ]] || fail "time spent waiting for the lock isn't counted as held, got: $(lock_report)"
ok "time spent waiting for the lock isn't counted as held"
rm -f "$locks"/*.holder
hold "need-gpu.lock.$holder.holder" "$holder" "$ticks" 25 "--quiet --need=gpu python bench.py "
printf '%s\n' "$holder" "$ticks" "repo (worktree w)" "a session" "$(date '+%F %T')" "--quiet --need=gpu python bench.py " >"$locks/machine.lock.$holder.waiter"
[[ -z $(lock_report) ]] || fail "a run holding one lock while waiting for another isn't reported, got: $(lock_report)"
ok "a run holding one lock while waiting for another isn't reported"
rm -f "$locks"/*.waiter
hold "machine.lock.$holder.holder" "$holder" "$ticks" 3 "--quiet --need=gpu python bench.py "
[[ -z $(lock_report) ]] || fail "a hold counts from the newest record once the wait is over, got: $(lock_report)"
ok "a hold counts from the newest record once the wait is over"

sleep 600 &
waiter=$!
trap 'kill "$holder" "$waiter" 2>/dev/null || true; rm -rf "${tmp:?}"' EXIT
stat=$(<"/proc/$waiter/stat")
stat=${stat##*) }
# shellcheck disable=SC2086
set -- $stat
waiter_ticks=${20}
wait_for() { # <file> <minutes waited> <options and command>
    printf '%s\n' "$waiter" "$waiter_ticks" "repo (worktree v)" "other session" "$(date '+%F %T')" "$3" >"$locks/$1"
    touch -d "$2 minutes ago" "$locks/$1"
}
rm -f "$locks"/*.holder "$locks"/*.waiter
hold "machine.lock.$holder.holder" "$holder" "$ticks" 5 "--build cargo build "
wait_for "machine.lock.$waiter.waiter" 12 "--build cargo test "
lock_report | grep -q "^lock: waited 12 min for the machine: repo (worktree v), session \"other session\", pid $waiter: --build cargo test ; held by repo (worktree w), session \"a session\", pid $holder, held 5 min, limit 20 min: --build cargo build " ||
    fail "a 12 minute wait is reported with its holder, got: $(lock_report)"
ok "a 12 minute wait is reported with its holder"
hold "machine.lock.$holder.holder" "$holder" "$ticks" 5 "--build --limit=30 cargo build "
lock_report | grep -q "pid $holder, held 5 min, limit 30 min" || fail "a holder's --limit is shown, got: $(lock_report)"
ok "a holder's --limit is shown"
hold "machine.lock.$holder.holder" "$holder" "$ticks" 5 "--build cargo test -- --limit=5 "
lock_report | grep -q "pid $holder, held 5 min, limit 20 min" || fail "a command's own --limit isn't the hold's, got: $(lock_report)"
ok "a command's own --limit isn't the hold's"
rm -f "$locks"/*.holder "$locks"/*.waiter
hold "need-gpu.lock.$holder.holder" "$holder" "$ticks" 5 "--first --need=gpu python bench.py "
wait_for "need-gpu.lock.$waiter.waiter" 12 "--need=gpu python test.py "
lock_report | grep -q "waited 12 min for gpu: .*; held by .*pid $holder, held 5 min, no limit: --first" ||
    fail "a --first holder has no limit, got: $(lock_report)"
ok "a --first holder has no limit"
printf '%s\n' "$holder" "$ticks" "repo (worktree w)" "a session" "$(date '+%F %T')" "--first --need=gpu python bench.py " >"$locks/machine.lock.$holder.waiter"
lock_report | grep -q "pid $holder, itself waiting, held 5 min" || fail "a holder that waits itself is marked, got: $(lock_report)"
ok "a holder that waits itself is marked"
rm -f "$locks"/*.holder "$locks"/*.waiter
wait_for "machine.lock.$waiter.waiter" 12 "--build cargo test "
lock_report | grep -q "waited 12 min for the machine: .*; holder not recorded$" || fail "a wait with no holder says so, got: $(lock_report)"
ok "a wait with no holder says so"
hold "machine.lock.$holder.holder" "$holder" "$ticks" 5 "--build cargo build "
wait_for "machine.lock.$waiter.waiter" 5 "--build cargo test "
[[ -z $(lock_report) ]] || fail "a wait of 5 minutes isn't reported, got: $(lock_report)"
ok "a wait of 5 minutes isn't reported"
for mode in quiet load; do
    wait_for "machine.lock.$waiter.waiter" 29 "--$mode python bench.py "
    [[ -z $(lock_report) ]] || fail "a --$mode run's 29 minute wait for the machine isn't reported, got: $(lock_report)"
    wait_for "machine.lock.$waiter.waiter" 31 "--$mode python bench.py "
    lock_report | grep -q "^lock: waited 31 min for the machine: .*--$mode" ||
        fail "a --$mode run's 31 minute wait for the machine is reported, got: $(lock_report)"
done
ok "a --quiet or --load run's wait for the machine is reported from 30 minutes"
rm -f "$locks"/*.waiter
wait_for "need-gpu.lock.$waiter.waiter" 12 "--quiet --need=gpu python bench.py "
lock_report | grep -q "^lock: waited 12 min for gpu: " ||
    fail "a --quiet run's 12 minute wait for a resource is reported, got: $(lock_report)"
ok "a --quiet run's wait for a resource is reported from 10 minutes"

state=$XDG_RUNTIME_DIR/workflow-checkin
sfile=$state/cpu.$holder.$ticks
hung_report() { lock_report | grep '^lock: hung?' || true; }
idle_since() { # <minutes ago>: the state as the check-in would have written it on first seeing the current CPU time
    local cpu
    read -r cpu _ <"$sfile"
    echo "$cpu $(($(date +%s) - $1 * 60))" >"$sfile"
}
rm -rf "$state" "$locks"/*.holder "$locks"/*.waiter
hold "machine.lock.$holder.holder" "$holder" "$ticks" 5 "--build cargo build "
[[ -z $(lock_report) && -f $sfile ]] || fail "a first sighting only writes the state, got: $(lock_report)"
ok "a first sighting only writes the state"
idle_since 11
hung_report | grep -q "^lock: hung? pid $holder holds the machine and its processes have used no CPU for 11 min: repo (worktree w), session \"a session\": --build cargo build ; stop it with kill $holder\$" ||
    fail "an idle build hold is flagged, got: $(lock_report)"
ok "an idle build hold is flagged"
hold "need-gpu.lock.$holder.holder" "$holder" "$ticks" 5 "--build cargo build "
[[ $(hung_report | wc -l) == 1 ]] || fail "a pid with two records gets one line, got: $(lock_report)"
ok "a pid with two records gets one line"
rm -f "$locks/need-gpu.lock.$holder.holder"
idle_since 9
[[ -z $(hung_report) ]] || fail "9 idle minutes aren't flagged, got: $(hung_report)"
ok "9 idle minutes aren't flagged"
idle_since 11
read -r cpu _ <"$sfile"
echo "$((cpu + 1)) $(($(date +%s) - 660))" >"$sfile"
[[ -z $(hung_report) ]] || fail "a tree that used CPU isn't flagged, got: $(hung_report)"
read -r cpu2 at2 <"$sfile"
((cpu2 == cpu && $(date +%s) - at2 < 60)) || fail "the state is reset to the current value and time, got: $cpu2 $at2"
ok "a tree that used CPU isn't flagged and its state is reset"
rm -f "$locks"/*.holder
hold "need-gpu.lock.$holder.holder" "$holder" "$ticks" 5 "--need=gpu python bench.py "
echo "$cpu $(($(date +%s) - 660))" >"$sfile"
[[ -z $(hung_report) ]] || fail "an idle --need hold isn't flagged, got: $(hung_report)"
ok "an idle --need hold isn't flagged"
rm -f "$locks"/*.holder
hold "need-gpu.lock.$holder.holder" "$holder" "$ticks" 5 "--first --need=gpu python bench.py "
echo "$cpu $(($(date +%s) - 660))" >"$sfile"
hung_report | grep -q "pid $holder holds gpu and .* for 11 min: .*; stop it with kill $holder\$" || fail "an idle --first hold is flagged, got: $(lock_report)"
ok "an idle --first hold is flagged"
rm -f "$locks"/*.holder
mkdir "$tmp/nixes"
printf '#!%s\nsleep 600 &\necho $! >"$1"\nwait\n' "$BASH" >"$tmp/nixes/nix"
printf '#!%s\n(until [[ -e $1 ]]; do :; done)\n:\n' "$BASH" >"$tmp/nixes/nix-daemon"
chmod +x "$tmp"/nixes/*
"$tmp/nixes/nix-daemon" "$tmp/nixes/stop" &
"$tmp/nixes/nix" "$tmp/nixes/sleep" &
client=$!
until [[ -s $tmp/nixes/sleep ]]; do sleep 0.1; done
client_ticks=$(sed 's/.*) //' "/proc/$client/stat" | cut -d ' ' -f 20)
hold "machine.lock.$client.holder" "$client" "$client_ticks" 5 "--build nix build "
lock_report >/dev/null
read -r cpu _ <"$state/cpu.$client.$client_ticks"
echo "$cpu $(($(date +%s) - 660))" >"$state/cpu.$client.$client_ticks"
sleep 0.5
[[ -z $(hung_report) ]] || fail "a nix build the daemon works on isn't flagged, got: $(hung_report)"
touch "$tmp/nixes/stop"
kill -KILL "$client" "$(<"$tmp/nixes/sleep")"
rm -f "$locks"/*.holder
hold "need-gpu.lock.$holder.holder" "$holder" "$ticks" 5 "--first --need=gpu python bench.py "
lock_report >/dev/null
ok "a nix build isn't flagged while the daemon's processes use CPU"
touch "$state/cpu.999999.1"
lock_report >/dev/null
[[ ! -e $state/cpu.999999.1 && -e $sfile ]] || fail "state of a process that ended is removed"
ok "state of a process that ended is removed"

# The check-in makes its state directory between reading the holder records and reading the holder's start time again.
sleep 600 &
ending=$!
trap 'kill "$holder" "$waiter" "$ending" 2>/dev/null || true; rm -rf "${tmp:?}"' EXIT
stat=$(<"/proc/$ending/stat")
stat=${stat##*) }
# shellcheck disable=SC2086
set -- $stat
rm -f "$locks"/*.holder
hold "machine.lock.$ending.holder" "$ending" "${20}" 25 "--build cargo build "
cat >"$tmp/end-hold" <<EOF
mkdir() {
    if [[ "\$*" == "-p $state" ]]; then
        kill $ending
        for _ in {1..100}; do
            [[ -e /proc/$ending ]] || break
            sleep 0.1
        done
    fi
    command mkdir "\$@"
}
EOF
got=$(BASH_ENV=$tmp/end-hold lock_report)
[[ ! -e /proc/$ending ]] || fail "the holder didn't end during the check-in"
grep -q "held 25 min .*pid $ending: --build" <<<"$got" || fail "a hold that ends during the check-in doesn't cut the report off, got: $got"
ok "a hold that ends during the check-in doesn't cut the report off"
rm -f "$locks"/*.holder

# The slots lines. The agents above are removed so that the case controls whether one runs.
if [[ -n $slots ]]; then
    mkdir "$tmp/bin"
    ln -s "$slots" "$tmp/bin/workflow-slots"
    export PATH=$tmp/bin:$PATH
fi
export WORKFLOW_SLOTS_SETTINGS=$tmp/slots.toml
rm -f "$projects"/agent-*
rm -rf "$locks"
slots_report() { (cd "$repo" && "$checkin" 2>&1 | grep '^slots:' || true); }
take_slots() { (cd "$repo" && CLAUDE_PID=$holder CLAUDE_CODE_SESSION_ID=lead workflow-slots take "$@" >/dev/null); }
echo 'cap = 5' >"$WORKFLOW_SLOTS_SETTINGS"
[[ -z $(slots_report) ]] || fail "no slots held, under the cap: expected silence, got: $(slots_report)"
ok "no slots lines with nothing held"
take_slots 2
slots_report | grep -qx "slots: repo holds 2 slots and none of its agents run; release them with workflow-slots release" ||
    fail "slots held with no agent running are reported, got: $(slots_report)"
ok "slots held with no agent running are reported"
new_agent busy
calls_tool
aged busy 5
[[ -z $(slots_report) ]] || fail "slots held with an agent working: expected silence, got: $(slots_report)"
ok "slots held while an agent works aren't reported"
rm "$projects/agent-busy.jsonl"
new_agent bgwait
tool_result '{"backgroundTaskId":"b1"}'
says_text
aged bgwait 5
[[ -z $(slots_report) ]] || fail "slots held with an agent waiting on background work: expected silence, got: $(slots_report)"
ok "slots held while an agent waits on its background work aren't reported"
rm "$projects/agent-bgwait.jsonl"
take_slots 3
slots_report | grep -qx "slots: the machine is at its cap (5 of 5 taken)" || fail "the machine at its cap is reported, got: $(slots_report)"
ok "the machine at its cap is reported"
echo 'cap = 0' >"$WORKFLOW_SLOTS_SETTINGS"
slots_report | grep -q 'at its cap' && fail "a cap of 0 isn't reported as full"
ok "a cap of 0 isn't reported as full"

# A repo whose notes have moved, beside the unmoved one used above.
moved=$tmp/repos/moved
git init -q "$moved"
git -C "$moved" commit -q --allow-empty -m init
(cd "$moved" && "$notes_tool" init >/dev/null)
git -C "$moved" worktree add -q -b w "$tmp/moved-worktree"
folder=$WORKFLOW_NOTES_DIR/moved
notes_report() { (cd "${1-$moved}" && "$checkin" 2>&1 | grep '^notes:' || true); }
old() { touch -d '31 minutes ago' "$@"; }
[[ -z $(notes_report) ]] || fail "committed notes aren't reported, got: $(notes_report)"
ok "committed notes aren't reported"
echo changed >>"$folder/STATUS.md"
echo new >"$folder/briefs/new.md"
mkdir -p "$folder/files/b"
echo dump >"$folder/files/b/dump.txt"
old "$folder/files/b/dump.txt"
touch -d '29 minutes ago' "$folder/STATUS.md" "$folder/briefs/new.md"
[[ -z $(notes_report) ]] || fail "notes written in the last 30 minutes aren't reported, got: $(notes_report)"
ok "notes written in the last 30 minutes aren't reported"
old "$folder/STATUS.md" "$folder/briefs/new.md"
want="notes: uncommitted in $folder: STATUS.md, briefs/new.md; commit them with workflow-notes commit"
[[ $(notes_report) == "$want" ]] || fail "changed and new notes are reported, got: $(notes_report)"
[[ $(notes_report "$tmp/moved-worktree") == "$want" ]] || fail "from a worktree, got: $(notes_report "$tmp/moved-worktree")"
ok "changed and new notes are reported, also from a worktree"
git -C "$WORKFLOW_NOTES_DIR" checkout -q -- moved/STATUS.md
rm "$folder/briefs/new.md" "$folder/plans/PLAN.md"
[[ $(notes_report) == "notes: uncommitted in $folder: plans/PLAN.md; commit"* ]] ||
    fail "a deleted note is reported at once, got: $(notes_report)"
ok "a deleted note is reported at once"
git -C "$WORKFLOW_NOTES_DIR" checkout -q -- moved/plans/PLAN.md
for i in 1 2 3 4 5 6 7; do
    echo "$i" >"$folder/briefs/n$i.md"
    old "$folder/briefs/n$i.md"
done
[[ $(notes_report) == "notes: uncommitted in $folder: briefs/n1.md, briefs/n2.md, briefs/n3.md, briefs/n4.md, briefs/n5.md and 2 more; commit them with workflow-notes commit" ]] ||
    fail "five files are named and the rest counted, got: $(notes_report)"
ok "five files are named and the rest counted"
[[ -z $(notes_report "$repo") ]] || fail "a repo that hasn't moved has no notes line, got: $(notes_report "$repo")"
ok "a repo that hasn't moved has no notes line"
