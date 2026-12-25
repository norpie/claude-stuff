#!/usr/bin/env bash
# Checks workflow-lock against a runtime directory and resource list of its own, never the real locks.
# Usage: lock-test.sh <workflow-lock> [load|memory]. `load` runs only the check of --load, which needs a systemd
# user session and keeps two cores busy for a few seconds. `memory` runs only the checks of the memory limit, which
# need one too and write 768 MB under the temporary directory. OLD_LOCK may name an earlier version of the script,
# whose runs are then mixed with those of this one.
# shellcheck disable=SC2016,SC2329
set -euo pipefail

lock=$(realpath "$1")
old_lock=${OLD_LOCK:+$(realpath "$OLD_LOCK")}
tmp=$(mktemp -d)
real_runtime=${XDG_RUNTIME_DIR-}
export XDG_RUNTIME_DIR=$tmp/run WORKFLOW_RESOURCES=$tmp/resources.toml HOME=$tmp/home T=$tmp
unset WORKFLOW_LOCKS RESOURCE_LOCKED CLAUDE_PID CLAUDE_CODE_SESSION_ID WORKFLOW_LOCK_LOAD_SECONDS \
    WORKFLOW_LOCK_LIMIT_SECONDS WORKFLOW_LOCK_BATCH_EVERY WORKFLOW_LOCK_BATCH_SECONDS WORKFLOW_LOCK_PACE_FREE \
    WORKFLOW_LOCK_PACE_SECONDS WORKFLOW_LOCK_PACE_PRESSURE WORKFLOW_LOCK_PACE_LONGEST WORKFLOW_LOCK_PACE_LATE_SECONDS \
    WORKFLOW_LOCK_MEMORY_MB WORKFLOW_LAND_PLACE WORKFLOW_LOCK_PACE_CALM WORKFLOW_LOCK_PACE_BURST_BUILDS NIX_CONFIG \
    WORKFLOW_LOCK_DRAIN_SECONDS WORKFLOW_LOCK_DRAIN_AGAIN_SECONDS WORKFLOW_LOCK_MACHINE_FILE WORKFLOW_LAND_RUN \
    WORKFLOW_LOCK_LIMIT_AFTER
# A machine of 62 GB and 24 threads, so that no case's figures depend on the one that runs them.
export WORKFLOW_LOCK_MEMINFO=$tmp/meminfo WORKFLOW_LOCK_THREADS=24
# Only the cases of bursts have them; the others count on the usual spacing.
export WORKFLOW_LOCK_PACE_BURST=0
# Likewise only the cases of long drains put a run off; in the others a slow machine mustn't.
export WORKFLOW_LOCK_DRAIN_TIMES=0
# No pacing until a case asks for it: the machine's own pressure must not decide what starts.
export WORKFLOW_LOCK_PRESSURE_FILE=$tmp/no-pressure WORKFLOW_LOCK_IO_PRESSURE_FILE=$tmp/no-pressure
mkdir "$tmp/run" "$tmp/home"
meminfo() { printf 'MemTotal:       %s kB\n' "$1" >"$tmp/meminfo"; }
meminfo 65563104
printf '[%s]\ndescription = "x"\n' alpha beta >"$WORKFLOW_RESOURCES"
cd "$tmp"

# The pids of the locks that may have made a unit, and the service the `memory` part starts.
: >"$tmp/pids"
parent=''
units_of() { # <lock pid>
    systemctl --user list-units --all --plain --no-legend "workflow-run-$1-*" "workflow-load-$1-*"
}
stop_units() {
    local pid
    [[ -z $parent ]] || systemctl --user stop "$parent" 2>/dev/null || true
    for pid in $(<"$tmp/pids"); do
        systemctl --user stop "workflow-run-$pid-*.scope" "workflow-load-$pid-*.scope" 2>/dev/null || true
        systemctl --user reset-failed "workflow-run-$pid-*.scope" "workflow-load-$pid-*.scope" 2>/dev/null || true
    done
}

finish() {
    local pids
    pids=$(jobs -p)
    # shellcheck disable=SC2086
    [[ -z $pids ]] || kill -KILL $pids 2>/dev/null || true
    touch "$tmp/stop"
    stop_units
    sleep 0.2
    rm -rf -- "${tmp:?}"
}
trap finish EXIT

fail() {
    echo "FAILED: $*" >&2
    tail -n 5 "$tmp"/*.err >&2 2>/dev/null || true
    exit 1
}
ok() { echo "ok: $*"; }
matches() { # <glob>
    local files
    shopt -s nullglob
    # shellcheck disable=SC2206
    files=($1)
    shopt -u nullglob
    [[ ${#files[@]} -gt 0 ]]
}
eventually() { # <what> <command...>
    local what=$1
    shift
    for _ in $(seq 400); do
        if "$@" 2>/dev/null; then return 0; fi
        sleep 0.05
    done
    fail "timed out: $what"
}
exits() { # <status> <command...>
    local want=$1 got=0
    shift
    "$@" >"$tmp/exits.out" 2>"$tmp/exits.err" </dev/null || got=$?
    [[ $got == "$want" ]] || fail "exit $got, not $want: $*"
}

# Says it started, then runs until it is let go.
cat >"$tmp/hold" <<'EOF'
#!/bin/sh
read -r up _ </proc/uptime
echo "$up" >"$T/$1.at"
echo "$1" >>"$T/order"
echo $$ >"$T/$1.pid"
until [ -e "$T/go.$1" ] || [ -e "$T/stop" ]; do sleep 0.05; done
EOF
chmod +x "$tmp/hold"

declare -A pid
# A script's background jobs start with SIGINT ignored, hence env.
start() { # <name> <options...>
    local name=$1
    shift
    env --default-signal=INT "$lock" "$@" "$tmp/hold" "$name" 2>"$tmp/$name.err" &
    pid[$name]=$!
}
started() { grep -qx "$1" "$tmp/order"; }
running() { eventually "$1 runs" started "$1"; }
go() { touch "$tmp/go.$1"; }
gone() { ! kill -0 "$1" 2>/dev/null; }
is_blocked() {
    local child
    for child in $(<"/proc/$1/task/$1/children"); do
        [[ $(<"/proc/$child/comm") =~ ^(flock|inotifywait|sleep)$ ]] && grep -q '^State:.S' "/proc/$child/status" && return 0
    done
    return 1
}
waits() {
    eventually "$1 waits" is_blocked "${pid[$1]}"
    ! started "$1" || fail "$1 started, and should have waited"
}
new_case() {
    wait
    rm -f -- "$tmp"/go.* "$tmp"/*.err "$tmp"/*.pid "$tmp"/*.at "$tmp/run/workflow-locks/machine.state"
    : >"$tmp/order"
    ! matches "$tmp/run/workflow-locks/*.holder" || fail "holder files left behind"
    ! matches "$tmp/run/workflow-locks/*.waiter" || fail "waiter files left behind"
    ! matches "$tmp/run/workflow-locks/*.ticket" || fail "ticket files left behind"
}
time_format='^[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}:[0-9]{2}$'
# Each record is the pid on line 1 and, on line 7, the time it took the lock or began waiting.
record_ok() { # <file> <pid>
    local fields
    mapfile -t fields <"$1"
    [[ ${#fields[@]} -eq 7 && ${fields[0]} == "$2" && ${fields[6]} =~ $time_format ]]
}
waiter_of() { echo "$tmp/run/workflow-locks/$1.${pid[$2]}.waiter"; }
holder_of() { echo "$tmp/run/workflow-locks/$1.${pid[$2]}.holder"; }
exists() { [[ -e $1 ]]; }
not_exists() { [[ ! -e $1 ]]; }
order() {
    local got
    got=$(paste -sd ' ' "$tmp/order")
    [[ $got == "$*" ]] || fail "order was $got, not $*"
}

# systemd-run and systemctl find the user's manager through the runtime directory.
link_systemd() { ln -s "$real_runtime/systemd" "$real_runtime/bus" "$tmp/run/"; }

if [[ ${2-} == load ]]; then
    link_systemd
    # `timeout` gives each loop a process group of its own, which is how loops once outlived their script.
    cat >"$tmp/load" <<'EOF'
#!/bin/sh
for i in 1 2; do
    timeout 60 sh -c 'echo $$ >>"$T/loops"; while :; do :; done' &
done
[ "$1" = leave ] || wait
until [ "$(wc -l <"$T/loops")" = 2 ]; do sleep 0.05; done
EOF
    chmod +x "$tmp/load"
    none_left() {
        local loop
        for loop in $(<"$tmp/loops"); do gone "$loop" || return 1; done
        ! systemctl --user --quiet is-active 'workflow-load-*'
    }
    : >"$tmp/loops"
    began=$SECONDS got=0
    WORKFLOW_LOCK_LOAD_SECONDS=3 "$lock" --load "$tmp/load" wait 2>"$tmp/load.err" || got=$?
    [[ $got != 0 ]] || fail "a load stopped at its limit exits 0"
    grep -q 'stopped at its limit' "$tmp/load.err" || fail "the limit isn't reported"
    [[ $(wc -l <"$tmp/loops") == 2 ]] || fail "the loops never ran"
    none_left || fail "loops left after the limit"
    ok "a load is stopped at its limit with nothing left (after $((SECONDS - began)) s, exit $got)"

    : >"$tmp/loops"
    "$lock" --load "$tmp/load" leave || fail "a load that ends by itself fails"
    none_left || fail "loops left after the command ended"
    ok "loops the command left behind are stopped when it ends"

    : >"$tmp/loops"
    "$lock" --load "$tmp/load" wait 2>"$tmp/load.err" &
    holder=$!
    two_loops() { [[ $(wc -l <"$tmp/loops") == 2 ]]; }
    eventually "the loops run" two_loops
    kill -TERM "$holder"
    sleep 1
    kill -KILL "$holder" 2>/dev/null || true
    eventually "the loops end" none_left
    ok "a load stopped the way a Bash call is (SIGTERM, then SIGKILL) leaves nothing"
    exit 0
fi

if [[ ${2-} == memory ]]; then
    link_systemd
    export LOCK=$lock WORKFLOW_LOCK_MEMORY_MB=300
    # Runs the lock as a job, to know its pid and with it the names of its units.
    locked() {
        local run got=0
        env --default-signal=INT "$lock" "$@" <&0 &
        run=$!
        echo "$run" >>"$tmp/pids"
        wait "$run" || got=$?
        return "$got"
    }
    no_units() { # <lock pid>
        local units
        units=$(units_of "$1") && [[ -z $units ]]
    }
    passed() { # <what>
        local run
        for run in $(<"$tmp/pids"); do eventually "the units of lock $run are gone" no_units "$run"; done
        ok "$1"
    }
    cgroup='sed -n s/^0:://p /proc/self/cgroup'
    limit_of="cat /sys/fs/cgroup\$($cgroup)/memory.max"

    # The allocation ends at 600 MB, so that a run without its limit can't fill the machine.
    cat >"$tmp/hog" <<'EOF'
#!/bin/sh
sleep 300 </dev/null >/dev/null 2>&1 &
echo $! >"$T/child.pid"
head -c 600000000 /dev/zero | tail >/dev/null
EOF
    chmod +x "$tmp/hog"
    said='workflow-lock: killed at its memory limit of 300 MB; one that needs more takes --memory-limit <GB>'
    for options in --build --quiet "--need alpha" --load; do
        rm -f "$tmp/child.pid"
        # shellcheck disable=SC2086
        exits 137 locked $options "$tmp/hog"
        grep -qxF "$said" "$tmp/exits.err" || fail "$options: no message: $(<"$tmp/exits.err")"
        eventually "$options: the background child is killed" gone "$(<"$tmp/child.pid")"
        passed "$options: a run past its limit is killed whole, and says why"
    done

    WORKFLOW_LOCK_MEMORY_MB=256 exits 0 locked --build sh -c \
        'head -c 805306368 /dev/zero >"$T/big" && cat "$T/big" >/dev/null'
    [[ $(stat -c %s "$tmp/big") == 805306368 ]] || fail "the file wasn't written"
    rm -- "$tmp/big"
    passed "writing and reading files of three times the limit isn't killed"

    exits 0 locked --build sh -c "cat /sys/fs/cgroup\$($cgroup)/memory.swap.max; $limit_of"
    [[ $(paste -sd ' ' "$tmp/exits.out") == "0 $((300 << 20))" ]] || fail "swap and limit: $(<"$tmp/exits.out")"
    passed "a run has its limit and no swap"

    exits 0 locked --need alpha sh -c "$cgroup >\"\$T/outer\"
        \"\$LOCK\" --memory-limit 1 --build sh -c '$cgroup >\"\$T/inner\"'"
    [[ $(<"$tmp/outer") == */workflow-run-*.scope && $(<"$tmp/inner") == "$(<"$tmp/outer")" ]] ||
        fail "a nested run has the cgroup $(<"$tmp/inner"), the outer one $(<"$tmp/outer")"
    grep -q 'whose memory limit holds instead of --memory-limit' "$tmp/exits.err" ||
        fail "a nested --memory-limit says nothing"
    passed "a nested run stays in the outer run's scope, and its --memory-limit says so"

    exits 0 locked --need alpha sh -c "WORKFLOW_LOCK_MEMORY_MB=400 \"\$LOCK\" --load sh -c '$cgroup; $limit_of'"
    [[ $(head -n 1 "$tmp/exits.out") == */workflow-load-*.scope ]] || fail "a nested load has no scope"
    inner=$(head -n 1 "$tmp/exits.out")
    inner=${inner##*/workflow-load-}
    echo "${inner%%-*}" >>"$tmp/pids"
    [[ $(tail -n 1 "$tmp/exits.out") == $((300 << 20)) ]] || fail "a nested load's limit is $(tail -n 1 "$tmp/exits.out")"
    WORKFLOW_LOCK_MEMORY_MB='' exits 0 locked --need alpha --memory-limit 1 sh -c \
        "WORKFLOW_LOCK_MEMORY_MB=400 \"\$LOCK\" --load sh -c '$cgroup; $limit_of'"
    [[ $(tail -n 1 "$tmp/exits.out") == $((400 << 20)) ]] || fail "a smaller nested load got $(tail -n 1 "$tmp/exits.out")"
    inner=$(head -n 1 "$tmp/exits.out")
    inner=${inner##*/workflow-load-}
    echo "${inner%%-*}" >>"$tmp/pids"
    passed "a nested load gets the smaller of its limit and the outer one"

    WORKFLOW_LOCK_MEMORY_MB='' exits 0 locked --build --memory-limit 1 sh -c "$limit_of"
    [[ $(<"$tmp/exits.out") == $((1 << 30)) ]] || fail "--memory-limit 1 gave $(<"$tmp/exits.out")"
    passed "--memory-limit 1 is 1 GB"

    for case in 65563104:32 15900000:8; do
        meminfo "${case%:*}"
        WORKFLOW_LOCK_MEMORY_MB='' exits 0 locked --build sh -c "$limit_of"
        [[ $(<"$tmp/exits.out") == $((${case#*:} << 30)) ]] ||
            fail "a machine of ${case%:*} kB gives a run $(<"$tmp/exits.out")"
    done
    meminfo 65563104
    passed "without --memory-limit a run gets the machine's figure"

    : >"$tmp/ran"
    exits 7 locked --build sh -c 'echo ran >>"$T/ran"; exit 7'
    [[ $(wc -l <"$tmp/ran") == 1 ]] || fail "a command that fails ran $(wc -l <"$tmp/ran") times"
    ! grep -q '^workflow-lock:' "$tmp/exits.err" || fail "exit 7 comes with a message"
    exits 127 locked --build no-such-command
    ! grep -q '^workflow-lock:' "$tmp/exits.err" || fail "exit 127 comes with a message"
    exits 137 locked --build sh -c 'kill -KILL $$'
    ! grep -q '^workflow-lock:' "$tmp/exits.err" || fail "a command killed by another comes with a message"
    [[ $(echo text | locked --build cat) == text ]] || fail "stdin doesn't reach the command"
    passed "exit codes and stdin pass through, with no message"

    [[ $(locked --build printf '%s\n' '$$' '${HOME}') == $'$$\n${HOME}' ]] || fail "an argument with \$ is changed"
    passed "\$\$ and \${HOME} in an argument arrive as written"

    # WORKFLOW_LOCKS names the lock's own process.
    environment() { locked --build env -0 | sort -z | grep -zvE '^(INVOCATION_ID|WORKFLOW_LOCKS)='; }
    environment >"$tmp/with"
    rm "$tmp/run/systemd"
    environment >"$tmp/without"
    ln -s "$real_runtime/systemd" "$tmp/run/"
    cmp -s "$tmp/with" "$tmp/without" ||
        fail "the environment differs: $(diff <(tr '\0' '\n' <"$tmp/without") <(tr '\0' '\n' <"$tmp/with"))"
    passed "the environment is that of a run without a scope"

    cat >"$tmp/trapping" <<'EOF'
#!/bin/sh
trap 'echo INT >"$T/got"; exit 41' INT
trap 'echo TERM >"$T/got"; exit 42' TERM
echo $$ >"$T/trapping.pid"
while [ ! -e "$T/stop" ]; do sleep 0.05; done
EOF
    chmod +x "$tmp/trapping"
    for case in INT:41 TERM:42; do
        rm -f "$tmp/trapping.pid" "$tmp/got"
        env --default-signal=INT "$lock" --quiet "$tmp/trapping" &
        holder=$!
        echo "$holder" >>"$tmp/pids"
        eventually "the command runs" test -s "$tmp/trapping.pid"
        kill -s "${case%:*}" "$holder"
        eventually "${case%:*} ends the command" gone "$holder"
        got=0
        wait "$holder" || got=$?
        [[ $got == "${case#*:}" && $(<"$tmp/got") == "${case%:*}" ]] || fail "${case%:*} gave exit $got"
    done
    passed "SIGINT and SIGTERM reach the command, and its exit code comes back"

    new_case
    start killed --build
    echo "${pid[killed]}" >>"$tmp/pids"
    running killed
    kill -KILL "${pid[killed]}"
    wait "${pid[killed]}" 2>/dev/null || true
    eventually "the killed lock's command ends" gone "$(<"$tmp/killed.pid")"
    rm -f -- "$tmp"/run/workflow-locks/*."${pid[killed]}".holder
    passed "a killed lock ends its command"

    exits 0 locked --build sh -c 'sleep 60 </dev/null >/dev/null 2>&1 & echo $! >"$T/daemon.pid"'
    daemon=$(<"$tmp/daemon.pid")
    run=$(tail -n 1 "$tmp/pids")
    kill -0 "$daemon" || fail "a background process ends with its run"
    [[ $(units_of "$run") == *workflow-run-"$run"-* ]] || fail "the background process has left its scope"
    exits 0 timeout 20 "$lock" --quiet true
    kill "$daemon"
    passed "a background process outlives its run, without keeping the lock"

    rm -f "$tmp/child.pid"
    WORKFLOW_LOCK_LIMIT_SECONDS=5 exits 124 locked --build sh -c \
        'sh -c "trap \"\" TERM; echo \$\$ >\"$T/child.pid\"; while [ ! -e \"$T/stop\" ]; do sleep 0.05; done" & wait'
    grep -q 'stopped at its limit of 5 s' "$tmp/exits.err" || fail "the time limit isn't reported"
    eventually "a child that ignores SIGTERM ends" gone "$(<"$tmp/child.pid")"
    passed "the time limit ends a child that ignores SIGTERM"

    rm -f "$tmp/orphan.pid"
    WORKFLOW_LOCK_LIMIT_SECONDS=5 exits 124 locked --build sh -c \
        '(sh -c "echo \$\$ >\"$T/orphan.pid\"; exec sleep 60" &); sleep 60'
    eventually "a process whose parent has ended is stopped at the limit" gone "$(<"$tmp/orphan.pid")"
    passed "the time limit ends a process whose parent has ended"

    # Runs the script as a job, sends the lock the signals a second apart and leaves its exit code in $got.
    signalled() { # <script> <signal...>
        local script=$1 holder signal
        shift
        rm -f "$tmp/kid.pid"
        "$lock" --build sh -c "$script" 2>"$tmp/signalled.err" &
        holder=$!
        echo "$holder" >>"$tmp/pids"
        eventually "the command starts its child" test -s "$tmp/kid.pid"
        for signal; do
            kill -s "$signal" "$holder"
            sleep 1
        done
        got=0
        wait "$holder" || got=$?
    }
    for case in TERM:143 HUP:129; do
        signalled 'sleep 60 & echo $! >"$T/kid.pid"; wait' "${case%:*}"
        [[ $got == "${case#*:}" ]] || fail "${case%:*} gave exit $got"
        eventually "${case%:*} to the lock ends the command's child" gone "$(<"$tmp/kid.pid")"
        passed "${case%:*} to the lock ends the command's children too"
    done

    # The child takes note of SIGTERM and goes on, so only SIGKILL ends it.
    stubborn='sh -c "trap \"echo >\\\"\$T/asked\\\"\" TERM; echo \$\$ >\"$T/kid.pid\"
        while [ ! -e \"$T/stop\" ]; do sleep 0.05; done" & wait'
    rm -f "$tmp/asked"
    began=$BASH_MONOSECONDS
    signalled "$stubborn" TERM
    took=$((BASH_MONOSECONDS - began))
    [[ $got == 143 && -e $tmp/asked ]] || fail "exit $got, and the child wasn't sent SIGTERM first"
    ((took >= 4 && took < 15)) || fail "a child that ignores SIGTERM held the lock $took s"
    eventually "a child that ignores SIGTERM is killed" gone "$(<"$tmp/kid.pid")"
    passed "a child that goes on after SIGTERM is killed a few seconds later, with the lock held till then"

    began=$BASH_MONOSECONDS
    signalled "$stubborn" TERM TERM
    took=$((BASH_MONOSECONDS - began))
    ((took < 4)) || fail "after a second signal the lock was held $took s"
    eventually "a second signal kills the child" gone "$(<"$tmp/kid.pid")"
    exits 0 timeout 10 "$lock" --quiet true
    passed "a second signal kills what is left and frees the lock"

    exits 0 locked --need alpha sh -c 'sleep 60 </dev/null >/dev/null 2>&1 & echo $! >"$T/beside.pid"
        WORKFLOW_LOCK_LIMIT_SECONDS=1 "$LOCK" --build sleep 30
        [ $? = 124 ] && kill -0 "$(cat "$T/beside.pid")"'
    kill "$(<"$tmp/beside.pid")"
    passed "a nested run stopped at its limit leaves the outer run's processes"

    mkdir "$tmp/fake"
    printf '#!/bin/sh\necho called >>"$T/calls"\nexit 1\n' >"$tmp/fake/systemd-run"
    chmod +x "$tmp/fake/systemd-run"
    : >"$tmp/ran"
    : >"$tmp/calls"
    PATH=$tmp/fake:$PATH exits 5 locked --build sh -c 'echo ran >>"$T/ran"; exit 5'
    [[ $(wc -l <"$tmp/ran") == 1 && $(wc -l <"$tmp/calls") == 1 ]] ||
        fail "the command ran $(wc -l <"$tmp/ran") times after $(wc -l <"$tmp/calls") of systemd-run"
    grep -q 'systemd-run failed; running the command without a memory limit' "$tmp/exits.err" ||
        fail "a failed systemd-run says nothing"
    : >"$tmp/ran"
    PATH=$tmp/fake:$PATH exits 1 locked --load sh -c 'echo ran >>"$T/ran"'
    [[ ! -s $tmp/ran ]] || fail "a load ran without its scope"
    passed "when systemd-run fails the command runs once, without a limit, and a load not at all"

    cat >"$tmp/child" <<'EOF'
#!/bin/sh
sleep 300 </dev/null >/dev/null 2>&1 &
echo "$PPID" >>"$T/pids"
echo $! >"$T/child.pid"
while [ ! -e "$T/stop" ]; do sleep 0.05; done
EOF
    chmod +x "$tmp/child"
    rm -f "$tmp/child.pid"
    parent=workflow-lock-test-$$-${tmp##*.}.service
    systemd-run --user --collect --quiet --unit="$parent" --working-directory="$tmp" --setenv=PATH --setenv=HOME \
        --setenv=T --setenv=XDG_RUNTIME_DIR --setenv=WORKFLOW_RESOURCES --setenv=WORKFLOW_LOCK_PRESSURE_FILE --setenv=WORKFLOW_LOCK_IO_PRESSURE_FILE \
        --setenv=WORKFLOW_LOCK_MEMORY_MB --setenv=WORKFLOW_LOCK_MEMINFO --setenv=WORKFLOW_LOCK_THREADS -- "$(command -v bash)" "$lock" --build "$tmp/child"
    eventually "the command in the service runs" test -s "$tmp/child.pid"
    systemctl --user stop "$parent"
    parent=''
    # The background child has no death signal from the lock: only the stop of its scope reaches it.
    eventually "stopping the lock's unit ends the run" gone "$(<"$tmp/child.pid")"
    passed "stopping the unit the lock runs in stops the run"
    echo "all passed"
    exit 0
fi

new_case
start b1 --build
running b1
start b2 --build
running b2
ok "builds run side by side"
start q --quiet
waits q
grep -q 'held by.*--build.*hold b1' "$tmp/q.err" || fail "the waiting run doesn't show who holds the machine"
start b3 --build
waits b3
grep -q 'next:.*--quiet' "$tmp/b3.err" || fail "the waiting run doesn't show who is next"
eventually "q's waiter is written" exists "$(waiter_of machine.lock q)"
record_ok "$(waiter_of machine.lock q)" "${pid[q]}" || fail "q's waiter isn't a 7-line record"
record_ok "$(holder_of machine.lock b1)" "${pid[b1]}" || fail "b1's holder isn't a 7-line record"
record_ok "$(holder_of machine.lock b2)" "${pid[b2]}" || fail "b2's holder isn't a 7-line record"
go b1
go b2
running q
eventually "q's waiter is gone" not_exists "$(waiter_of machine.lock q)"
record_ok "$(holder_of machine.lock q)" "${pid[q]}" || fail "q's holder isn't a 7-line record"
waits b3
go q
running b3
go b3
order b1 b2 q b3
ok "a waiting quiet run goes before a build that came later, and runs alone"

new_case
start n1 --need alpha
running n1
record_ok "$(holder_of need-alpha.lock n1)" "${pid[n1]}" || fail "n1's holder isn't a 7-line record"
! matches "$tmp/run/workflow-locks/*.waiter" || fail "a run that didn't wait wrote a waiter"
start n2 --need alpha
waits n2
eventually "n2's waiter is written" exists "$(waiter_of need-alpha.lock n2)"
record_ok "$(waiter_of need-alpha.lock n2)" "${pid[n2]}" || fail "n2's waiter isn't a 7-line record"
[[ $(sed -n 6p "$(waiter_of need-alpha.lock n2)") == "--need=alpha $tmp/hold n2 " ]] || fail "the command line of a --need run starts with an empty word"
! matches "$tmp/run/workflow-locks/*.gate.*.waiter" || fail "a waiter was written for a gate"
go n1
running n2
eventually "n2's waiter is gone" not_exists "$(waiter_of need-alpha.lock n2)"
exists "$(holder_of need-alpha.lock n2)" || fail "n2's holder is missing"
go n2
ok "a waiting run has a waiter for its lock until it holds it, and records have 7 lines"

new_case
start q --quiet
running q
! matches "$tmp/run/workflow-locks/*.waiter" || fail "a run that didn't wait wrote a waiter"
go q
wait "${pid[q]}"
ok "a run that doesn't wait leaves no waiter"

new_case
exits 0 "$lock" --build "$lock" --build true
exits 0 "$lock" --quiet "$lock" --build true
exits 0 "$lock" --need alpha "$lock" --need alpha true
exits 0 "$lock" --need alpha "$lock" --quiet true
start b1 --build
running b1
start q --quiet
waits q
cat >"$tmp/nested" <<'EOF'
#!/bin/sh
exec "$LOCK" --build "$T/hold" inner
EOF
chmod +x "$tmp/nested"
go b1
running q
go q
new_case
LOCK=$lock "$lock" --build sh -c 'until [ -e "$T/go.outer" ]; do sleep 0.05; done; "$T/nested"' 2>"$tmp/outer.err" &
eventually "the outer build holds the machine" matches "$tmp/run/workflow-locks/machine.lock.*.holder"
start q --quiet
waits q
go outer
running inner
go inner
running q
go q
order inner q
ok "a nested build doesn't wait, even with a quiet run waiting"

new_case
for inside in --build --quiet "--need alpha"; do
    # shellcheck disable=SC2086
    exits 2 "$lock" $inside "$lock" --need beta true
done
for inside in --build --quiet; do
    exits 2 "$lock" $inside "$lock" --quiet true
    exits 2 "$lock" $inside "$lock" --load true
    exits 2 "$lock" $inside "$lock" true
done
exits 2 "$lock" --need gamma true
grep -q 'alpha beta' "$tmp/exits.err" || fail "the refusal doesn't list the registered names"
exits 2 "$lock" --need 'alph.' true
exits 2 "$lock" --first --quiet true
exits 2 "$lock" --build --quiet true
exits 2 "$lock" --build
WORKFLOW_LOCK_LOAD_SECONDS=181 exits 2 "$lock" --load true
ok "refusals: from inside a lock, an unregistered name, bad combinations"

new_case
WORKFLOW_LOCKS="$$:1:machine" exits 0 "$lock" --quiet true
ok "a lock variable left over from an ended lock counts for nothing"

new_case
start n1 --need alpha
running n1
start n2 --need alpha
waits n2
start n3 --need alpha
waits n3
start other --need beta --build
running other
start f1 --first --need alpha
waits f1
start f2 --first --need alpha
waits f2
go n1
running f1
waits f2
waits n2
go f1
running f2
waits n2
go f2
running n2
waits n3
go n2
running n3
go n3
go other
order n1 other f1 f2 n2 n3
ok "--first goes before everyone waiting, who keep their order"

new_case
start n1 --need beta --need alpha
running n1
start n2 --need alpha --need beta
waits n2
go n1
running n2
go n2
ok "names given in either order don't deadlock"

new_case
exits 7 "$lock" --build sh -c 'exit 7'
exits 127 "$lock" --build no-such-command
exits 137 "$lock" --build sh -c 'kill -KILL $$'
[[ $(echo text | "$lock" --build cat) == text ]] || fail "stdin doesn't reach the command"
ok "exit codes and stdin pass through"

cat >"$tmp/trapping" <<'EOF'
#!/bin/sh
trap 'echo INT >"$T/got"; exit 41' INT
trap 'echo TERM >"$T/got"; exit 42' TERM
echo $$ >"$T/trapping.pid"
while :; do sleep 0.05; done
EOF
chmod +x "$tmp/trapping"
for case in INT:41 TERM:42; do
    new_case
    env --default-signal=INT "$lock" --quiet "$tmp/trapping" &
    holder=$!
    eventually "the command runs" test -s "$tmp/trapping.pid"
    kill -s "${case%:*}" "$holder"
    eventually "${case%:*} ends the command" gone "$holder"
    got=0
    wait "$holder" || got=$?
    [[ $got == "${case#*:}" && $(<"$tmp/got") == "${case%:*}" ]] || fail "${case%:*} gave exit $got"
done
ok "SIGINT and SIGTERM reach the command, and its exit code comes back"

new_case
start q --quiet
running q
command_pid=$(<"$tmp/q.pid")
kill -KILL "${pid[q]}"
start q2 --quiet
running q2
eventually "the killed holder's command ends" gone "$command_pid"
start q3 --quiet
waits q3
! grep -q "pid ${pid[q]}," "$tmp/q3.err" || fail "a killed holder is still shown"
grep -q "pid ${pid[q2]}," "$tmp/q3.err" || fail "the present holder isn't shown"
go q2
running q3
go q3
wait "${pid[q]}" 2>/dev/null || true
ok "a killed holder frees the lock, takes its command with it and isn't shown"

for signal in TERM INT KILL; do
    new_case
    start b1 --build
    running b1
    start q --need alpha --quiet
    waits q
    eventually "q's waiter is written" exists "$(waiter_of machine.lock q)"
    kill -s "$signal" "${pid[q]}"
    wait "${pid[q]}" 2>/dev/null || true
    if [[ $signal == KILL ]]; then
        # Nothing could remove it. A reader drops it because the pid's start ticks no longer match, and the next
        # run that waits for the same lock sweeps it away.
        exists "$(waiter_of machine.lock q)" || fail "a killed run's waiter was removed by someone"
        start q2 --quiet
        waits q2
        eventually "the sweep removes the killed run's waiter" not_exists "$(waiter_of machine.lock q)"
        go b1
        running q2
        go q2
    else
        not_exists "$(waiter_of machine.lock q)" || fail "$signal left the waiter behind"
    fi
    start b2 --need alpha --build
    running b2
    go b1
    go b2
    wait
    rm -f -- "$tmp"/run/workflow-locks/*.holder
done
ok "a waiting run that is stopped lets go of its place and its resources"

new_case
"$lock" --build sh -c 'sleep 60 & echo $! >"$T/daemon.pid"' >/dev/null
exits 0 timeout 10 "$lock" --quiet true
kill "$(<"$tmp/daemon.pid")"
ok "a background process the command leaves doesn't keep the lock"

new_case
for bad in 0 1000 x 01; do exits 2 "$lock" --build --memory-limit "$bad" true; done
exits 2 "$lock" --build --memory-limit
exits 0 "$lock" --build --memory-limit 999 true
grep -q 'this run has no memory limit' "$tmp/exits.err" || fail "a limit that can't be applied isn't reported"
exits 0 "$lock" --build true
[[ ! -s $tmp/exits.err ]] || fail "a run without systemd says: $(<"$tmp/exits.err")"
exits 0 "$lock" --need alpha "$lock" --memory-limit 2 --build true
grep -q 'whose memory limit holds' "$tmp/exits.err" || fail "a nested --memory-limit says nothing"
[[ $("$lock" --need alpha --memory-limit 2 sh -c \
    'sed -n 6p "$XDG_RUNTIME_DIR"/workflow-locks/need-alpha.lock.*.holder' 2>/dev/null) == '--need=alpha --memory-limit=2 '* ]] ||
    fail "the record doesn't have --memory-limit after the names"
ok "without systemd --memory-limit is checked and recorded, and says that there is no limit"

new_case
# The test binary under cargo is the case: a child that ignores SIGTERM, under a parent that waits for it.
began=$SECONDS got=0
WORKFLOW_LOCK_LIMIT_SECONDS=1 "$lock" --build sh -c \
    'sh -c "trap \"\" TERM; echo \$\$ >\"$T/hung.pid\"; while :; do sleep 0.05; done" & wait' \
    2>"$tmp/limit.err" || got=$?
[[ $got == 124 ]] || fail "a run stopped at its limit exits $got, not 124"
grep -q 'stopped at its limit of 1 s' "$tmp/limit.err" || fail "the limit isn't reported"
gone "$(<"$tmp/hung.pid")" || fail "a child that ignores SIGTERM outlives the limit"
((SECONDS - began < 15)) || fail "the stop took $((SECONDS - began)) s"
exits 0 timeout 10 "$lock" --quiet true
ok "a run is stopped at its limit with its children, and the lock is free"

new_case
WORKFLOW_LOCK_LIMIT_SECONDS=30 exits 0 "$lock" --build sleep 1
WORKFLOW_LOCK_LIMIT_SECONDS=1 exits 0 "$lock" --need alpha --first sleep 2
[[ $(WORKFLOW_LOCK_LIMIT_SECONDS=1 "$lock" --build sh -c 'sleep 30; echo done' 2>/dev/null) == '' ]] ||
    fail "a run past its limit went on"
for bad in 0 241 x; do exits 2 "$lock" --build --limit "$bad" true; done
exits 0 "$lock" --build --limit 1 true
WORKFLOW_LOCK_LIMIT_SECONDS=1 exits 124 "$lock" --build --first sleep 20
ok "--first has no limit by default with --need, and --limit takes 1 to 240"

has_limit() { # <minutes> <WORKFLOW_LAND_RUN> <options...>
    local minutes=$1 run=$2
    shift 2
    WORKFLOW_LOCK_LIMIT_AFTER=1 WORKFLOW_LAND_RUN=$run exits 124 "$lock" "$@" sleep 30
    grep -q "stopped at its limit of $minutes min," "$tmp/exits.err" ||
        fail "with WORKFLOW_LAND_RUN='$run', $* says $(<"$tmp/exits.err"), not $minutes min"
}
land_run=$$:$(awk '{ sub(/.*\) /, ""); print $20 }' "/proc/$$/stat")
sleep 0 &
dead=$!
wait "$dead"
has_limit 45 "$land_run" --build
has_limit 45 "$land_run" --build --need alpha
has_limit 7 "$land_run" --build --limit 7
has_limit 60 "$land_run" --quiet
has_limit 60 "$land_run" --need alpha
for run in '' "$dead:${land_run#*:}" "$$:1" "$$" "$$:" "$land_run:x" garbage; do has_limit 20 "$run" --build; done
ok "a build of a live workflow-land run has 45 min, and any other 20"

# Stopping a task kills whatever a lock runs beside its command, such as a timer for the limit.
beside() { # <lock pid> <command pid>
    local child
    for child in $(<"/proc/$1/task/$1/children"); do
        [[ $child == "$2" ]] || echo "$child"
    done
}
kill_beside() { # <lock pid> <the file with the command's pid>
    local others
    eventually "the command runs" test -s "$2"
    sleep 0.2
    others=$(beside "$1" "$(<"$2")")
    # shellcheck disable=SC2086
    [[ -z $others ]] || kill -TERM $others
}

new_case
WORKFLOW_LOCK_LIMIT_SECONDS=30 "$lock" --build sh -c \
    'echo $$ >"$T/killed.pid"; until [ -e "$T/go.killed" ] || [ -e "$T/stop" ]; do sleep 0.05; done; exit 7' \
    2>"$tmp/killed.err" &
holder=$!
kill_beside "$holder" "$tmp/killed.pid"
sleep 0.2
! gone "$holder" || fail "a run ends when the processes beside its command are killed"
go killed
got=0
wait "$holder" || got=$?
[[ $got == 7 ]] || fail "a run exits $got, not 7, after the processes beside its command were killed"
! grep -q 'stopped at its limit' "$tmp/killed.err" || fail "a killed process is reported as the limit"
ok "a run goes on when the processes beside its command are killed, and its status comes back"

new_case
read -r began _ </proc/uptime
WORKFLOW_LOCK_LIMIT_SECONDS=3 "$lock" --build sh -c 'echo $$ >"$T/killed.pid"; sleep 30; :' 2>"$tmp/killed.err" &
holder=$!
kill_beside "$holder" "$tmp/killed.pid"
got=0
wait "$holder" || got=$?
read -r ended _ </proc/uptime
took=$((10#${ended/./} - 10#${began/./}))
[[ $got == 124 ]] || fail "a run past its limit exits $got, not 124, after the processes beside its command were killed"
grep -q 'stopped at its limit of 3 s' "$tmp/killed.err" || fail "the limit isn't reported"
((took >= 300 && took < 2500)) || fail "a limit of 3 s stopped the run after $took cs"
ok "a run is still stopped at its limit when the processes beside its command were killed"

new_case
# At wake-up /proc/uptime has moved on by the time that the machine was suspended. A file mounted over it does the same.
cat /proc/uptime >"$tmp/uptime"
WORKFLOW_LOCK_LIMIT_SECONDS=30 unshare -rm sh -c 'mount --bind "$T/uptime" /proc/uptime && exec "$@"' sh \
    "$lock" --build sh -c \
    'cat /proc/uptime >"$T/slept.pid"; until [ -e "$T/go.slept" ] || [ -e "$T/stop" ]; do sleep 0.05; done; exit 7' \
    2>"$tmp/slept.err" &
holder=$!
eventually "the command runs" test -s "$tmp/slept.pid"
cmp -s "$tmp/uptime" "$tmp/slept.pid" || fail "the file isn't mounted over /proc/uptime"
echo "9999999.00 0.00" >"$tmp/uptime"
sleep 1
go slept
got=0
wait "$holder" || got=$?
[[ $got == 7 ]] || fail "a run exits $got, not 7, after the machine was suspended for longer than its limit"
ok "the time that the machine is suspended doesn't count for the limit"

# Bash loses the status of a child that ends just before a signal interrupts its `wait`. For that the lock may get no
# CPU time between the two: until its command has ended it has idle priority and shares a CPU with busy loops.
cpu=$(taskset -cp $$ | sed 's/.*: //; s/[-,].*//')
is_over() { gone "$1" || grep -q '^State:.Z' "/proc/$1/status"; }
mkfifo "$tmp/never"
for round in 1 2 3 4 5; do
    new_case
    WORKFLOW_LOCK_LIMIT_SECONDS=30 "$lock" --build sh -c \
        'trap "exit 42" TERM; echo $$ >"$T/stopped.pid"; read -r _ <>"$T/never"' 2>"$tmp/stopped.err" &
    holder=$!
    eventually "the command runs" test -s "$tmp/stopped.pid"
    command=$(<"$tmp/stopped.pid")
    sleep 0.05
    others=$(beside "$holder" "$command")
    taskset -cp "$cpu" "$holder" >/dev/null
    chrt -i -p 0 "$holder"
    taskset -c "$cpu" timeout 5 sh -c \
        'for i in 1 2 3 4; do until [ -e "$T/go.stopped" ]; do :; done & done; wait' &
    busy=$!
    sleep 0.05
    # shellcheck disable=SC2086
    kill -TERM $others "$command" "$holder"
    eventually "the command ends" is_over "$command"
    go stopped
    wait "$busy" || true
    got=0
    wait "$holder" || got=$?
    [[ $got == 42 ]] || fail "round $round: a run stopped together with its lock exits $got, not 42"
    ! grep -q 'stopped at its limit' "$tmp/stopped.err" || fail "round $round: a stop is reported as the limit"
done
ok "a signal to the lock and all under it at once gives the command's status (5 rounds)"

# Starts the runs behind a holder h, 0.2 s apart, each waiting before the next arrives.
line_up() { # <options for every run> -- <names...>
    local options=()
    while [[ $1 != -- ]]; do
        options+=("$1")
        shift
    done
    shift
    local name
    for name in "$@"; do
        start "$name" "${options[@]}"
        waits "$name"
        sleep 0.2
    done
}
served() { # <count>
    [[ $(wc -l <"$tmp/order") -ge $1 ]]
}
let_all_go() {
    local name
    for name in "$@"; do go "$name"; done
}
no_ticket() { ! has_ticket "$1"; }
has_ticket() { # <pid>
    local file
    for file in "$tmp"/run/workflow-locks/*.ticket; do
        [[ -e $file && $(sed -n 1p "$file") == "$1" ]] && return 0
    done
    return 1
}

for round in 1 2 3 4 5; do
    new_case
    start h --need alpha
    running h
    line_up --need alpha -- w1 w2 w3 w4 w5
    let_all_go h w1 w2 w3 w4 w5
    eventually "all six are served" served 6
    order h w1 w2 w3 w4 w5
done
ok "waiters for a resource are served in the order they came (5 rounds)"

new_case
start h --need alpha
running h
line_up --need alpha -- w1 w2 w3 w4
kill -KILL "${pid[w3]}"
wait "${pid[w3]}" 2>/dev/null || true
start w5 --need alpha
waits w5
eventually "the killed run's ticket is swept" no_ticket "${pid[w3]}"
let_all_go h w1 w2 w4 w5
eventually "all five are served" served 5
order h w1 w2 w4 w5
ok "a waiter killed in the middle is skipped and its ticket is removed"

new_case
start h --need alpha
running h
line_up --need alpha -- w1 w2
line_up --need alpha --first -- f1 f2
let_all_go h w1 w2 f1 f2
eventually "all five are served" served 5
order h f1 f2 w1 w2
ok "--first jumps ahead of waiters that came earlier, and keeps its own order"

new_case
start b1 --build
running b1
start b2 --build
running b2
start q --quiet
waits q
start b3 --build
waits b3
go b1
sleep 0.3
! started q || fail "q started while b2 still holds the machine"
! started b3 || fail "b3 started beside b2, ahead of q"
go b2
running q
waits b3
go q
running b3
go b3
order b1 b2 q b3
ok "a quiet run waits for the builds ahead of it and holds back the build behind it"

new_case
start b1 --build
running b1
start b2 --build
running b2
go b1
go b2
ok "a build arriving while only builds hold the machine starts at once"

new_case
start m0 --need alpha --quiet
running m0
line_up --need alpha --quiet -- e1 e2 e3
let_all_go m0 e1 e2 e3
eventually "all four are served" served 4
order m0 e1 e2 e3
ok "runs that need a resource and the machine are served in order"

new_case
start h --need alpha
running h
line_up --need alpha -- w1 w2 w3 w4
grep -q 'waiting for alpha (4th in line)' "$tmp/w4.err" || fail "w4 doesn't say it is 4th in line"
go h
running w1
eventually "w4 moves up" grep -q 'waiting for alpha (3rd in line)' "$tmp/w4.err"
let_all_go w1 w2 w3 w4
eventually "all five are served" served 5
[[ -z $(grep 'in line' "$tmp/w4.err" | sort | uniq -d) ]] || fail "w4 printed a place twice"
ok "a waiting run says its place, and again only when it moves up"

ended() { # <name...>
    local name
    for name in "$@"; do wait "${pid[$name]}" || fail "$name failed"; done
}
says() { grep -q "$2" "$tmp/$1.err"; }
quiet_once() { # <name> <options...>: a quiet run that starts and ends
    start "$@"
    running "$1"
    go "$1"
    ended "$1"
}

new_case
quiet_once q0 --quiet
start b1 --build
running b1
start q1 --quiet
waits q1
eventually "q1 says that builds go first" says q1 '(1st in line to have it alone); builds go first for up to 20 min'
start b2 --build
running b2
go b1
go b2
running q1
go q1
ended b1 b2 q1
order q0 b1 b2 q1
ok "a quiet run after another lets builds go first"

# The period is over after a sleep that is longer than it, whatever the load.
for need in '' '--need alpha'; do
    new_case
    export WORKFLOW_LOCK_BATCH_EVERY=5
    # shellcheck disable=SC2086
    quiet_once q0 --quiet $need
    start b1 --build
    running b1
    # shellcheck disable=SC2086
    line_up --quiet $need -- q1 q2 q3
    sleep 6
    start b2 --build
    waits b2
    eventually "b2 says what it waits for" says b2 'behind [0-9]* run(s) that take it alone'
    says b2 'next:.*--quiet' || fail "b2 doesn't show who is next"
    go b1
    running q1
    eventually "q1 said that the builds end first" says q1 'the builds running now end first'
    waits b2
    go q1
    running q2
    waits b2
    go q2
    running q3
    waits b2
    go q3
    running b2
    go b2
    ended b1 q1 q2 q3 b2
    order q0 b1 q1 q2 q3 b2
    unset WORKFLOW_LOCK_BATCH_EVERY
    ok "once the period is up, the quiet runs waiting go back to back before a build ${need:+(with $need)}"
done

new_case
export WORKFLOW_LOCK_BATCH_SECONDS=3
start q1 --quiet
running q1
start q2 --quiet
waits q2
start b1 --build
waits b1
sleep 4
go q1
running b1
waits q2
go b1
running q2
go q2
ended q1 q2 b1
order q1 b1 q2
unset WORKFLOW_LOCK_BATCH_SECONDS
ok "past the batch's length the build goes before the next quiet run"

new_case
quiet_once q0 --quiet
start b1 --build
running b1
go b1
ended b1
quiet_once q1 --quiet
! says q1 waiting || fail "q1 waited with no build about"
ok "with no build, a quiet run starts at once inside the period"

for need in '' '--need alpha'; do
    new_case
    # shellcheck disable=SC2086
    start q1 --quiet $need
    running q1
    # shellcheck disable=SC2086
    start q2 --quiet $need
    waits q2
    start b1 --build
    waits b1
    kill -KILL "${pid[q1]}"
    wait "${pid[q1]}" 2>/dev/null || true
    running q2
    waits b1
    go q2
    running b1
    go b1
    ended q2 b1
    order q1 q2 b1
    # A killed run leaves its records for a reader to drop.
    rm -f -- "$tmp"/run/workflow-locks/*."${pid[q1]}".holder
    ok "a killed quiet holder lets the batch go on ${need:+(with $need)}"
done

new_case
state=$tmp/run/workflow-locks/machine.state
for content in 'x y' '1 2 3' '1 2 3 4 5' '08 09 0 0' '999999999999999 999999999999999 0 0' '1 1 999999999 1' ''; do
    echo "$content" >"$state"
    exits 0 timeout 60 "$lock" --quiet true
    exits 0 timeout 60 "$lock" --build true
    grep -qE '^[0-9]+ [0-9]+ [0-9]+ [0-9]+$' "$state" || fail "the state after '$content' is $(<"$state")"
done
rm -- "$state"
exits 0 timeout 60 "$lock" --build true
rm -- "$state"
exits 0 timeout 60 "$lock" --quiet true
ok "a garbage or missing machine.state is read as no history"

pressure() { # <avg10> [<avg60> [<file>]]
    echo "some avg10=$1 avg60=${2-$1} avg300=0.00 total=0" >"$tmp/pressure.new"
    mv "$tmp/pressure.new" "$tmp/${3-pressure}"
}
centiseconds() { # <file with an uptime>
    local up
    read -r up _ <"$1"
    echo $((10#${up/./}))
}
# The builds named started in that order, each a while after the one before and no faster than one per <seconds>
# from <since>. A command notes its own start some time after the lock let it go, hence 2 s off each gap.
paced() { # <since> <seconds> <names...>
    local since=$1 apart=$2 name at last='' count=0
    shift 2
    [[ " $(paste -sd ' ' "$tmp/order") " == *" $* "* ]] || fail "$* didn't start in that order"
    for name in "$@"; do
        at=$(centiseconds "$tmp/$name.at")
        [[ -z $last ]] || ((at - last >= (apart - 2) * 100)) || fail "$name started $((at - last)) cs after the one before"
        last=$at
        count=$((count + 1))
    done
    ((last - since >= (count - 1) * apart * 100)) || fail "$count builds started within $((last - since)) cs"
}

new_case
export WORKFLOW_LOCK_PRESSURE_FILE=$tmp/pressure WORKFLOW_LOCK_PACE_SECONDS=5
pressure 83.85
start q --quiet
running q
line_up --build -- b1 b2 b3 b4 b5 b6 b7 b8 b9 b10
go q
eventually "six builds start" served 7
sleep 6
[[ $(tail -n +2 "$tmp/order" | sort | paste -sd ' ') == 'b1 b2 b3 b4 b5 b6' ]] ||
    fail "at high pressure these started: $(paste -sd ' ' "$tmp/order")"
eventually "b7 says what it waits for" says b7 \
    '(1st build in line); 6 builds run, and more start one at a time while each figure of CPU pressure (83% over 10 s, 83% over 60 s) is under 60%'
says b10 'build in line)' || fail "b10 doesn't say its place"
ok "of ten builds behind a quiet run, six start at high pressure"

read -r since _ </proc/uptime
echo "$since" >"$tmp/since"
pressure 10.00
for name in b7 b8 b9 b10; do running "$name"; done
paced "$(centiseconds "$tmp/since")" 5 b7 b8 b9 b10
let_all_go b1 b2 b3 b4 b5 b6 b7 b8 b9 b10
ended q b1 b2 b3 b4 b5 b6 b7 b8 b9 b10
ok "at low pressure the rest start in order, apart"

new_case
pressure 90.00
for name in b1 b2 b3 b4 b5 b6; do
    start "$name" --build
    running "$name"
done
line_up --build -- b7 b8 b9
sleep 6
! started b7 || fail "a seventh build started at high pressure"
read -r since _ </proc/uptime
echo "$since" >"$tmp/since"
pressure 0.00
for name in b7 b8 b9; do running "$name"; done
paced "$(centiseconds "$tmp/since")" 5 b7 b8 b9
let_all_go b1 b2 b3 b4 b5 b6 b7 b8 b9
ended b1 b2 b3 b4 b5 b6 b7 b8 b9
ok "with no quiet run about, builds past the sixth wait and then start apart"

# The late spacing has to fit the queueing of six builds, so that all are held too long before the first may go.
new_case
pressure 5.00 60.00
for name in b1 b2 b3 b4 b5 b6; do
    start "$name" --build
    running "$name"
done
start b7 --build
waits b7
eventually "b7 names both figures" says b7 '(5% over 10 s, 60% over 60 s) is under 60%'
sleep 6
! started b7 || fail "a seventh build started with the 60 s figure high"
pressure 5.00 10.00
running b7
let_all_go b1 b2 b3 b4 b5 b6 b7
ended b1 b2 b3 b4 b5 b6 b7
ok "a build waits while either pressure figure is high"

new_case
export WORKFLOW_LOCK_IO_PRESSURE_FILE=$tmp/io-pressure
pressure 5.00
pressure 95.00 95.00 io-pressure
for name in b1 b2 b3 b4 b5 b6; do
    start "$name" --build
    running "$name"
done
start b7 --build
waits b7
eventually "b7 names the I/O figures" says b7 \
    'CPU pressure (5% over 10 s, 5% over 60 s) and I/O pressure (95% over 10 s, 95% over 60 s) is under 60%'
pressure 20.00 75.00 io-pressure
sleep 6
! started b7 || fail "a seventh build started with the 60 s I/O figure high"
rm -- "$tmp/pressure"
sleep 6
! started b7 || fail "a seventh build started at high I/O pressure without a CPU figure"
pressure 20.00 30.00 io-pressure
running b7
let_all_go b1 b2 b3 b4 b5 b6 b7
ended b1 b2 b3 b4 b5 b6 b7
export WORKFLOW_LOCK_IO_PRESSURE_FILE=$tmp/no-pressure
ok "a build waits while I/O pressure is high, whatever the CPU pressure"

export WORKFLOW_LOCK_PACE_FREE=1 WORKFLOW_LOCK_PACE_LONGEST=3 WORKFLOW_LOCK_PACE_LATE_SECONDS=15
new_case
pressure 90.00
start b1 --build
running b1
line_up --build -- b2 b3 b4 b5 b6 b7
[[ $(wc -l <"$tmp/order") == 1 ]] || fail "queueing took longer than the late spacing"
for name in b2 b3 b4 b5 b6 b7; do running "$name"; done
paced "$(centiseconds "$tmp/b1.at")" 15 b2 b3 b4 b5 b6 b7
order b1 b2 b3 b4 b5 b6 b7
let_all_go b1 b2 b3 b4 b5 b6 b7
ended b1 b2 b3 b4 b5 b6 b7
ok "builds held too long by the pressure start one at a time, oldest first"
unset WORKFLOW_LOCK_PACE_LONGEST WORKFLOW_LOCK_PACE_LATE_SECONDS

new_case
pressure 90.00
start b1 --build
running b1
line_up --build -- b2 b3
start q1 --quiet
waits q1
start f1 --build --first
running f1
start f2 --first --build
running f2
! started b2 || fail "b2 started with a --first build"
let_all_go b1 f1 f2 b2 b3 q1
ended b1 f1 f2 b2 b3 q1
[[ $(head -n 3 "$tmp/order" | paste -sd ' ') == 'b1 f1 f2' ]] || fail "--first builds: $(paste -sd ' ' "$tmp/order")"
ok "a --first build starts at once at high pressure, before builds and quiet runs that wait"

new_case
start q1 --quiet
running q1
line_up --quiet -- q2 q3
start f1 --build --first
waits f1
start b1 --build
waits b1
go q1
running f1
waits q2
go f1
running q2
let_all_go q2 q3 b1
ended q1 q2 q3 f1 b1
order q1 f1 q2 q3 b1
ok "a --first build waits for the quiet run that has the machine, then goes before the rest of the batch"

new_case
for content in missing 'full avg10=99.00 avg60=99.00' 'some avg10=x avg60=99.00' 'some avg10=99.00' ''; do
    rm -f -- "$tmp/pressure"
    [[ $content == missing ]] || echo "$content" >"$tmp/pressure"
    new_case
    for name in b1 b2 b3; do
        start "$name" --build
        running "$name"
    done
    let_all_go b1 b2 b3
    ended b1 b2 b3
done
ok "a pressure file that is missing or can't be parsed means no pacing"

new_case
export WORKFLOW_LOCK_PACE_SECONDS=1
pressure 90.00
start b1 --build
running b1
line_up --build -- b2 b3
kill -KILL "${pid[b2]}"
wait "${pid[b2]}" 2>/dev/null || true
waits b3
pressure 0.00
running b3
let_all_go b1 b3
ended b1 b3
rm -f -- "$tmp"/run/workflow-locks/*."${pid[b2]}".waiter
ok "a killed build at the head of the line doesn't hold the others"
unset WORKFLOW_LOCK_PACE_FREE WORKFLOW_LOCK_PACE_SECONDS
export WORKFLOW_LOCK_PRESSURE_FILE=$tmp/no-pressure

# A landing's place in the queue. One build runs at a time here, so each run's ticket decides the order.
export WORKFLOW_LOCK_PRESSURE_FILE=$tmp/pressure WORKFLOW_LOCK_PACE_FREE=1
locks=$tmp/run/workflow-locks
own_ticks=$(awk '{ sub(/.*\) /, ""); print $20 }' "/proc/$$/stat")
counter() { echo $((10#$(<"$locks/machine.seq"))); }
# Draws a number as a landing does, naming this script as the landing, and leaves the variable's value in $drawn.
draw() {
    local seq
    seq=$(($(counter) + 1))
    echo "$seq" >"$locks/machine.seq"
    drawn=$$:$own_ticks:$seq:$locks
}
number_of() { # <name>: the number of its waiting machine ticket
    local file
    for file in "$locks"/machine.*.ticket; do
        [[ $(sed -n 1p "$file") != "${pid[$1]}" ]] || {
            file=${file##*/machine.?}
            echo $((10#${file%.ticket}))
            return
        }
    done
    fail "$1 has no ticket"
}
waits_at() { # <name> <number>
    waits "$1"
    [[ $(number_of "$1") == "$2" ]] || fail "$1 waits under $(number_of "$1"), not $2"
}
queue() { # <name> <options...>: a build that waits
    start "$@"
    waits "$1"
}
one_by_one() { # <names...>: they run in this order, each let go after it started
    local name
    for name in "$@"; do
        running "$name"
        go "$name"
    done
}

new_case
pressure 90.00
start h --build
running h
queue o1 --build
draw
number=$(counter)
queue o2 --build
WORKFLOW_LAND_PLACE=$$:$own_ticks:0$number:$locks queue s --build
[[ $(number_of s) == "$number" && $(counter) == $((number + 1)) ]] ||
    fail "s waits under $(number_of s) with the counter at $(counter), not under $number"
go h
one_by_one o1 s o2
ended h o1 s o2
order h o1 s o2
ok "a landing's build passes builds that queued after it drew its number, and none that queued before"

new_case
start h --build
running h
draw
number=$(counter)
queue o --build
WORKFLOW_LAND_PLACE=$drawn queue s1 --build
WORKFLOW_LAND_PLACE=$drawn queue s2 --build
waits_at s1 "$number"
waits_at s2 $((number + 2))
go h
one_by_one s1 o s2
ended h s1 o s2
order h s1 o s2
ok "two runs under one number both run, the second in a later place of its own"

new_case
start h --build
running h
draw
number=$(counter)
queue o --build
sleep 0 &
dead=$!
wait "$dead"
bad=("$dead:$own_ticks:$number:$locks" "$$:1:$number:$locks" "$$:$own_ticks:$number:$tmp/other/workflow-locks"
    "$$:$own_ticks:999999:$locks" garbage "$$:$own_ticks:${number}x:$locks" "$$:$own_ticks:-1:$locks"
    "$$:$own_ticks:1234567890123:$locks" ":::$locks")
names=()
for ((i = 0; i < ${#bad[@]}; i++)); do
    WORKFLOW_LAND_PLACE=${bad[i]} queue "c$i" --build
    waits_at "c$i" "$(counter)"
    names+=("c$i")
done
go h
one_by_one o "${names[@]}"
ended h o "${names[@]}"
order h o "${names[@]}"
ok "a number of a dead process, of another directory, above the counter or garbled is ignored"

new_case
start h --build
running h
draw
start q --quiet
waits q
WORKFLOW_LAND_PLACE=$drawn queue s --build
go h
one_by_one q s
ended h q s
order h q s
ok "a due quiet run goes before a landing's waiting build"

new_case
start h --build
running h
draw
first_landing=$drawn
draw
second_landing=$drawn
queue o --build
draw
third_landing=$drawn
WORKFLOW_LAND_PLACE=$first_landing queue a1 --build
WORKFLOW_LAND_PLACE=$second_landing queue b1 --build
WORKFLOW_LAND_PLACE=$third_landing queue c1 --build
go h
running a1
WORKFLOW_LAND_PLACE=$first_landing queue a2 --build
go a1
running a2
go a2
running b1
WORKFLOW_LAND_PLACE=$second_landing queue b2 --build
go b1
one_by_one b2 o c1
ended h a1 a2 b1 b2 o c1
order h a1 a2 b1 b2 o c1
ok "a build queued after two landings runs when their steps are done, before a later landing's"

if [[ -n $old_lock ]]; then
    start_old() { # <name> <options...>
        local name=$1
        shift
        env --default-signal=INT bash "$old_lock" "$@" "$tmp/hold" "$name" 2>"$tmp/$name.err" &
        pid[$name]=$!
    }
    # How to start the holder, the build queued before the number is drawn, and the one queued after.
    for copies in 'start_old start_old start_old' 'start start_old start_old' 'start_old start start_old' \
        'start_old start_old start'; do
        read -r holds before after <<<"$copies"
        new_case
        "$holds" h --build
        running h
        "$before" o1 --build
        waits o1
        draw
        "$after" o2 --build
        waits o2
        WORKFLOW_LAND_PLACE=$drawn queue s --build
        go h
        one_by_one o1 s o2
        ended h o1 s o2
        order h o1 s o2
    done
    ok "a landing's build takes its place among builds of an older copy, waiting before and behind it"

    # An older copy that knows landing places rightly uses the number, so there is nothing to show then.
    if ! grep -q WORKFLOW_LAND_PLACE "$old_lock"; then
        new_case
        start h --build
        running h
        draw
        queue o --build
        WORKFLOW_LAND_PLACE=$drawn start_old x --build
        waits x
        waits_at x "$(counter)"
        go h
        one_by_one o x
        ended h o x
        order h o x
        ok "an older copy ignores a landing's number"
    fi
fi
unset WORKFLOW_LOCK_PACE_FREE
export WORKFLOW_LOCK_PRESSURE_FILE=$tmp/no-pressure

# Bursts. The spacing is longer than any case, so a build beyond the free one starts early only as part of a burst.
export WORKFLOW_LOCK_PRESSURE_FILE=$tmp/pressure WORKFLOW_LOCK_IO_PRESSURE_FILE=$tmp/io-pressure \
    WORKFLOW_LOCK_PACE_FREE=1 WORKFLOW_LOCK_PACE_SECONDS=300 WORKFLOW_LOCK_PACE_BURST=3

new_case
pressure 5.00
pressure 5.00 5.00 io-pressure
for name in b1 b2 b3; do
    start "$name" --build
    running "$name"
done
start b4 --build
waits b4
sleep 3
! started b4 || fail "a fourth build started in the burst"
go b1
running b4
let_all_go b2 b3 b4
ended b1 b2 b3 b4
ok "at low pressure three builds start at once, and the fourth waits"

# <CPU pressure> <I/O pressure>, or - for a file that is missing
for figures in '40.00 5.00' '5.00 40.00' '- 5.00' '5.00 -'; do
    read -r cpu io <<<"$figures"
    new_case
    rm -f -- "$tmp/pressure" "$tmp/io-pressure"
    [[ $cpu == - ]] || pressure "$cpu"
    [[ $io == - ]] || pressure "$io" "$io" io-pressure
    start b1 --build
    running b1
    start b2 --build
    waits b2
    sleep 3
    ! started b2 || fail "a second build started at once with CPU pressure $cpu and I/O pressure $io"
    go b1
    running b2
    go b2
    ended b1 b2
done
ok "no burst while a pressure figure is 40%, or one of the files is missing"

new_case
pressure 5.00
pressure 5.00 5.00 io-pressure
export WORKFLOW_LOCK_PACE_BURST_BUILDS=2
for name in b1 b2; do
    start "$name" --build
    running "$name"
done
start b3 --build
waits b3
sleep 3
! started b3 || fail "a burst went past the number of builds it may reach"
go b1
running b3
let_all_go b2 b3
ended b1 b2 b3
unset WORKFLOW_LOCK_PACE_BURST_BUILDS
ok "no burst once as many builds run as it may reach"

if [[ -n $old_lock ]]; then
    new_case
    pressure 90.00
    pressure 5.00 5.00 io-pressure
    start h --build
    running h
    start_old o --build
    waits o
    start n --build
    waits n
    pressure 5.00
    sleep 3
    ! started n || fail "a burst passed an older copy's build that was first in line"
    ! started o || fail "the older copy's build didn't keep apart"
    go h
    running o
    running n
    let_all_go o n
    ended h o n
    ok "a burst doesn't pass an older copy's build that is first in line"

    new_case
    start_old h --build
    running h
    for name in b1 b2; do
        start "$name" --build
        running "$name"
    done
    start b3 --build
    waits b3
    sleep 3
    ! started b3 || fail "an older copy's build didn't count as a start"
    go h
    running b3
    let_all_go b1 b2 b3
    ended h b1 b2 b3
    ok "an older copy's build counts as a start of a burst"
fi
unset WORKFLOW_LOCK_PACE_FREE WORKFLOW_LOCK_PACE_SECONDS
export WORKFLOW_LOCK_PRESSURE_FILE=$tmp/no-pressure WORKFLOW_LOCK_IO_PRESSURE_FILE=$tmp/no-pressure \
    WORKFLOW_LOCK_PACE_BURST=0

# Exclusive runs that wait too long for the running builds.
says_times() { # <name> <pattern> <count>
    [[ $(grep -c "$2" "$tmp/$1.err") -ge $3 ]]
}
drains() { # <name> <count>: it has begun to wait for the running builds that many times
    eventually "$1 drains" says_times "$1" 'waiting.*the builds running now end first' "$2"
}
export WORKFLOW_LOCK_DRAIN_SECONDS=3 WORKFLOW_LOCK_DRAIN_AGAIN_SECONDS=300 WORKFLOW_LOCK_DRAIN_TIMES=1

new_case
start b1 --build
running b1
start q --quiet
drains q 1
read -r since _ </proc/uptime
echo "$since" >"$tmp/since"
start b2 --build
waits b2
running b2
(($(centiseconds "$tmp/b2.at") - $(centiseconds "$tmp/since") >= 150)) || fail "b2 didn't wait for the drain's limit"
eventually "q says it was put off" says q \
    'put off 1 of 1 times.*tries again at [0-9][0-9]:[0-9][0-9], or sooner if no build runs or waits'
eventually "q's later message says so too" says q \
    'builds go first for up to 5 min; put off 1 of 1 times to let builds go, trying again from [0-9][0-9]:[0-9][0-9]'
grep -qE '^0 [1-9][0-9]* 0 [0-9]+$' "$tmp/run/workflow-locks/machine.state" ||
    fail "the state after a put-off is $(<"$tmp/run/workflow-locks/machine.state")"
not_exists "$(holder_of machine.gate q)" || fail "a put-off run still records the gate"
waits q
go b2
ended b2
waits q
go b1
running q
go q
ended b1 q
order b1 b2 q
ok "a long drain lets a waiting build start, and the run goes once nothing runs or waits"

new_case
export WORKFLOW_LOCK_DRAIN_AGAIN_SECONDS=3 WORKFLOW_LOCK_DRAIN_TIMES=2
start b1 --build
running b1
start q --quiet
drains q 1
start b2 --build
running b2
drains q 2
start b3 --build
running b3
says q 'put off 2 of 2 times' || fail "q wasn't put off a second time"
drains q 3
start b4 --build
waits b4
sleep 5
! started b4 || fail "q was put off more often than it may be"
! started q || fail "q started beside builds"
let_all_go b1 b2 b3
running q
waits b4
go q
running b4
go b4
ended b1 b2 b3 b4 q
order b1 b2 b3 q b4
ok "after its last put-off a run drains until it has the machine, while builds keep coming"

new_case
export WORKFLOW_LOCK_DRAIN_AGAIN_SECONDS=300 WORKFLOW_LOCK_DRAIN_TIMES=1
start b1 --build
running b1
start q --quiet
drains q 1
sleep 7
! says q 'put off' || fail "q was put off with no build waiting"
exists "$(holder_of machine.gate q)" || fail "q let go of the gate with no build waiting"
start b2 --build
running b2
says q 'put off 1 of 1 times' || fail "a drain with no build waiting counted as a put-off"
let_all_go b1 b2
running q
go q
ended b1 b2 q
ok "a run keeps the gate while no build waits, and that counts as no put-off"

new_case
start b1 --build
running b1
start q1 --quiet
drains q1 1
start q2 --quiet
waits q2
start b2 --build
running b2
! started q1 || fail "q1 started beside builds"
waits q2
go b2
ended b2
go b1
running q1
waits q2
go q1
running q2
go q2
ended b1 q1 q2
order b1 b2 q1 q2
ok "two exclusive runs keep their order when the first is put off"

new_case
export WORKFLOW_LOCK_DRAIN_SECONDS=300
start b1 --build
running b1
start q --quiet
drains q 1
kill -TERM "${pid[q]}"
got=0
wait "${pid[q]}" || got=$?
[[ $got == 143 ]] || fail "a run stopped in a drain with a limit exits $got"
start b2 --build
running b2
let_all_go b1 b2
ended b1 b2
ok "a run stopped in a drain with a limit lets go of the gate and its place"

new_case
export WORKFLOW_LOCK_DRAIN_TIMES=0
start b1 --build
running b1
start q --quiet
drains q 1
waits q
for child in $(<"/proc/${pid[q]}/task/${pid[q]}/children"); do
    [[ $(<"/proc/$child/comm") != flock ]] || kill -TERM "$child"
done
eventually "q ends" gone "${pid[q]}"
got=0
wait "${pid[q]}" || got=$?
[[ $got != 0 ]] || fail "a run whose flock was killed exits 0"
! started q || fail "a run whose flock was killed started its command"
start b2 --build
running b2
let_all_go b1 b2
ended b1 b2
ok "a run whose wait for the machine is killed ends and leaves the gate free"
export WORKFLOW_LOCK_DRAIN_TIMES=1
export WORKFLOW_LOCK_DRAIN_SECONDS=3

if [[ -n $old_lock ]]; then
    for holds in start start_old; do
        new_case
        "$holds" b1 --build
        running b1
        start q --quiet
        drains q 1
        start_old o --build
        waits o
        running o
        says q 'put off 1 of 1 times' || fail "o started without q being put off"
        let_all_go b1 o
        running q
        go q
        ended b1 o q
        order b1 o q
    done
    ok "a waiting build of an older copy starts when an exclusive run is put off"

    new_case
    export WORKFLOW_LOCK_DRAIN_AGAIN_SECONDS=3
    start b1 --build
    running b1
    start q --quiet
    drains q 1
    start_old old --quiet
    waits old
    start b2 --build
    running b2
    waits old
    drains q 2
    start b3 --build
    waits b3
    let_all_go b1 b2
    running q
    waits old
    go q
    running old
    waits b3
    go old
    running b3
    go b3
    ended b1 b2 b3 q old
    order b1 b2 q old b3
    ok "an older copy's exclusive run behind a put-off one runs after it, while builds keep coming"

    # The batch ends before the older run does, so that the builds go before the run behind it.
    new_case
    export WORKFLOW_LOCK_BATCH_EVERY=6 WORKFLOW_LOCK_BATCH_SECONDS=2
    start b1 --build
    running b1
    WORKFLOW_LOCK_DRAIN_TIMES=0 start_old old --quiet
    waits old
    start q --quiet
    waits q
    start b2 --build
    waits b2
    go b1
    running old
    sleep 3
    go old
    running b2
    drains q 1
    start b3 --build
    running b3
    says q 'put off 1 of 1 times' || fail "b3 started without q being put off"
    drains q 2
    start b4 --build
    waits b4
    let_all_go b2 b3
    running q
    waits b4
    go q
    running b4
    go b4
    ended b1 b2 b3 b4 q old
    order b1 old b2 b3 q b4
    unset WORKFLOW_LOCK_BATCH_EVERY WORKFLOW_LOCK_BATCH_SECONDS
    ok "an exclusive run behind an older copy's is put off and still runs, while builds keep coming"
fi
export WORKFLOW_LOCK_DRAIN_TIMES=0
unset WORKFLOW_LOCK_DRAIN_SECONDS WORKFLOW_LOCK_DRAIN_AGAIN_SECONDS

if [[ -n $old_lock ]]; then
    new_case
    export WORKFLOW_LOCK_BATCH_EVERY=2 WORKFLOW_LOCK_BATCH_SECONDS=3
    : >"$tmp/log"
    cat >"$tmp/logged" <<'EOF'
#!/bin/sh
echo "start $1 $2" >>"$T/log"
sleep 0.3
echo "end $1 $2" >>"$T/log"
EOF
    chmod +x "$tmp/logged"
    runs=()
    for i in 1 2 3; do
        for version in old new; do
            script=$lock
            [[ $version == new ]] || script=$old_lock
            for options in --build --quiet --build "--quiet --need alpha" "--need alpha --build"; do
                kind=build
                [[ $options != *--quiet* ]] || kind=quiet
                # shellcheck disable=SC2086
                timeout 300 bash "$script" $options "$tmp/logged" "$kind" "$version$i" 2>>"$tmp/mixed.err" &
                runs+=($!)
                sleep 0.1
            done
        done
    done
    for run in "${runs[@]}"; do wait "$run" || fail "a run of the mix ended with $?"; done
    [[ $(grep -c '^end' "$tmp/log") == "${#runs[@]}" ]] || fail "not every command of the mix ran"
    running_now=0 alone_now=0
    while read -r what kind _; do
        if [[ $what == start ]]; then
            ((alone_now == 0)) || fail "a run started beside a quiet one"
            [[ $kind != quiet ]] || { ((running_now == 0)) || fail "a quiet run started beside another" && alone_now=1; }
            running_now=$((running_now + 1))
        else
            [[ $kind != quiet ]] || alone_now=0
            running_now=$((running_now - 1))
        fi
    done <"$tmp/log"
    unset WORKFLOW_LOCK_BATCH_EVERY WORKFLOW_LOCK_BATCH_SECONDS
    ok "old and new runs mixed all finish, and no quiet run overlaps anything"
fi

new_case
show='printf %s "${NIX_CONFIG-unset}"'
capped=$'cores = 6\nmax-jobs = 2'
theirs=$'cores = 3\nextra-substituters = $HOME  a b\n'
got=$("$lock" --build sh -c "$show")
[[ $got == "$capped" ]] || fail "a build's NIX_CONFIG is '$got'"
# The x keeps the command substitution from dropping the value's last newline.
got=$(NIX_CONFIG=$theirs "$lock" --build sh -c "$show; echo x")
[[ $got == "$capped"$'\n'"$theirs"x ]] || fail "with the caller's settings it is '$got'"
got=$("$lock" --build "$lock" --build sh -c "$show")
[[ $got == "$capped" ]] || fail "a build inside a build has '$got'"
got=$("$lock" --quiet "$lock" --build sh -c "$show")
[[ $got == unset ]] || fail "a build inside a quiet run has '$got'"
for options in --quiet '--need alpha'; do
    # shellcheck disable=SC2086
    got=$("$lock" $options sh -c "$show")
    [[ $got == unset ]] || fail "$options sets NIX_CONFIG to '$got'"
    # shellcheck disable=SC2086
    got=$(NIX_CONFIG='cores = 3' "$lock" $options sh -c "$show")
    [[ $got == 'cores = 3' ]] || fail "$options changes NIX_CONFIG to '$got'"
done
ok "a --build run caps nix, the caller's settings come after, and other runs keep theirs"

# The figures --help names, as "memory free burst cores jobs"; its stderr is left in help.err.
figures() {
    "$lock" --help >"$tmp/help.out" 2>"$tmp/help.err" || fail "--help fails"
    sed -nE -e 's/.*this much memory instead of ([0-9]+) GB.*/\1/p' -e 's/^While ([0-9]+) or more builds.*/\1/p' \
        -e 's/.*fewer than ([0-9]+) builds run.*/\1/p' -e 's/.*cores = ([0-9]+) and max-jobs = ([0-9]+).*/\1 \2/p' \
        "$tmp/help.out" | paste -sd ' '
}
gives() { # <figures> <what they are of>
    local got
    got=$(figures)
    [[ $got == "$1" ]] || fail "$2: the figures are $got, not $1"
}
silent() { [[ ! -s $tmp/help.err ]] || fail "$1: --help says $(<"$tmp/help.err")"; }
new_case
jupiter='32 6 12 6 2'
gives "$jupiter" "62 GB and 24 threads"
silent "no machine.toml"
grep -q 'get 32 GB of memory' "$tmp/help.out" || fail "--help doesn't say what a run gets"
exits 0 "$lock" --build true
[[ ! -s $tmp/exits.err ]] || fail "a run without machine.toml says: $(<"$tmp/exits.err")"
meminfo 15900000
WORKFLOW_LOCK_THREADS=8 gives '8 2 4 2 2' "15 GB and 8 threads"
[[ $(WORKFLOW_LOCK_THREADS=8 "$lock" --build sh -c "$show") == $'cores = 2\nmax-jobs = 2' ]] ||
    fail "NIX_CONFIG doesn't follow the machine"
meminfo 65563104
WORKFLOW_LOCK_THREADS=1 gives '32 1 2 2 2' "1 thread"
meminfo x
WORKFLOW_LOCK_THREADS=x gives "$jupiter" "a machine that can't be read"
silent "a machine that can't be read"
meminfo 65563104
ok "the figures follow the machine's memory and threads"

machine=$tmp/home/.claude/workflow/machine.toml
mkdir -p "${machine%/*}"
for case in 'memory_gb:5 6 12 6 2' 'free_builds:32 5 12 6 2' 'burst_builds:32 6 5 6 2' 'nix_cores:32 6 12 5 2' \
    'nix_jobs:32 6 12 6 5'; do
    echo "${case%%:*} = 5" >"$machine"
    gives "${case#*:}" "${case%%:*} alone"
    silent "${case%%:*} alone"
done
printf '# mine\n\n  memory_gb=007   # GB\n\tfree_builds\t=\t3\r\nnix_jobs = 1\nfree_builds = 4\n   \nnix_cores = 999' >"$machine"
gives '7 4 12 999 1' "comments, spacing and a last line without a newline"
silent "comments, spacing and a last line without a newline"
[[ $("$lock" --build sh -c "$show") == $'cores = 999\nmax-jobs = 1' ]] || fail "NIX_CONFIG doesn't follow machine.toml"
WORKFLOW_LOCK_MACHINE_FILE=$tmp/elsewhere.toml gives "$jupiter" "a file named by the variable that is missing"
ok "each key of machine.toml sets its own figure"

bad_line() { # <what is said> <what the file has>
    echo "$2" >"$machine"
    gives "$jupiter" "$2"
    [[ $(<"$tmp/help.err") == "workflow-lock: $machine: $1" ]] || fail "$2: --help says $(<"$tmp/help.err")"
    exits 0 "$lock" --build true
    grep -qxF "workflow-lock: $machine: $1" "$tmp/exits.err" || fail "$2: a run says $(<"$tmp/exits.err")"
}
for value in 0 1000 x -1 '"6"' ''; do
    bad_line "free_builds takes 1 to 999, not '$value'; using 6" "free_builds = $value"
done
bad_line "unknown key 'foo'" 'foo = 1'
# A key that bash would run if it were ever used as an array subscript.
bad_line "unknown key 'a[\$(touch\$IFS\$T/evaluated)]'" 'a[$(touch$IFS$T/evaluated)] = 1'
not_exists "$tmp/evaluated" || fail "a key was evaluated"
bad_line "not \"key = number\": 'free_builds 3'" 'free_builds 3'
bad_line "free_builds takes 1 to 999, not 'x'; using 6" $'free_builds = 3\nfree_builds = x'
rm -- "$machine"
mkdir "$machine"
gives "$jupiter" "a directory"
[[ $(<"$tmp/help.err") == "workflow-lock: $machine: not a readable file; using the defaults" ]] ||
    fail "a directory: --help says $(<"$tmp/help.err")"
exits 0 "$lock" --build true
rmdir "$machine"
ok "a bad line or file is named, the default holds and the run goes on"

exits 0 "$lock" --build --memory-limit 63 true
grep -qxF "workflow-lock: --memory-limit 63 is more than this machine's 62 GB of memory" "$tmp/exits.err" ||
    fail "--memory-limit 63 on 62 GB says: $(<"$tmp/exits.err")"
exits 0 "$lock" --build --memory-limit 62 true
! grep -q "more than this machine's" "$tmp/exits.err" || fail "--memory-limit 62 on 62 GB warns"
ok "--memory-limit above the machine's memory warns and goes on"

free_now() { cat "$tmp/run/workflow-locks/machine.free"; }
export WORKFLOW_LOCK_PRESSURE_FILE=$tmp/pressure WORKFLOW_LOCK_PACE_SECONDS=300
pressure 90.00
new_case
meminfo 15900000
export WORKFLOW_LOCK_THREADS=8
start b1 --build
running b1
start b2 --build
running b2
start b3 --build
waits b3
eventually "b3 says how many run" says b3 '2 builds run, and more start one at a time'
[[ $(free_now) == 2 ]] || fail "machine.free has $(free_now), not 2"
go b1
running b3
let_all_go b2 b3
ended b1 b2 b3
ok "with mars' figures two builds start at high pressure and a third waits"
meminfo 65563104
export WORKFLOW_LOCK_THREADS=24

new_case
echo 'free_builds = 3' >"$machine"
export WORKFLOW_LOCK_PACE_FREE=1
start b1 --build
running b1
start b2 --build
waits b2
[[ $(free_now) == 1 ]] || fail "machine.free has $(free_now), not 1"
go b1
running b2
go b2
ended b1 b2
unset WORKFLOW_LOCK_PACE_FREE WORKFLOW_LOCK_PACE_SECONDS
export WORKFLOW_LOCK_PRESSURE_FILE=$tmp/no-pressure
exits 0 "$lock" --build true
[[ $(free_now) == 3 ]] || fail "machine.free has $(free_now), not 3"
rm -- "$machine"
ok "the variable wins over machine.toml, and machine.free has the figure in use"

if command -v git >/dev/null; then
    new_case
    git init -q "$tmp/repo"
    cd "$tmp/repo"
    # shellcheck disable=SC2016
    [[ $("$lock" sh -c 'echo "$RESOURCE_LOCKED"; "$0" echo inner' "$lock") == $'1\ninner' ]] || fail "the old form"
    ! flock -n .git/resource.lock true || ok "the form without options takes the repo's lock"
    cd "$tmp"
fi
new_case
echo "all passed"
