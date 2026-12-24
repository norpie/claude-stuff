#!/usr/bin/env bash
# Runs a command holding the machine or a registered resource, waiting while another session has it.
# The design and the reasons are in plans/locks.md of the claude repo.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: workflow-lock [options] <command> [args]

  --build        hold the machine, shared with other builds
  --quiet        hold the machine alone
  --load         hold the machine alone, in a systemd scope stopped after 3 minutes
  --need <name>  hold a resource from ~/.claude/workflow/resources.toml; may be repeated and combined
  --first        go before everyone else waiting for the --need resources; for runs the user starts by hand
  --limit <min>  stop the command and its children after this many minutes of holding the lock (1 to 240)

A run is stopped at its limit, 20 minutes for --build and 60 otherwise; a --first run has none unless given one.
The lock ends with the command, and background processes the command leaves don't keep it.
Without options the command holds its repo's own lock, kept for repos that still use it.
EOF
}

die() {
    echo "workflow-lock: $*" >&2
    exit 2
}

# WORKFLOW_LOCKS lists what the callers hold, as <pid>:<start ticks>:<what>. An entry counts only while that
# process lives: a daemon started under a lock keeps the variable after the lock is gone.
start_ticks() {
    local stat
    { stat=$(<"/proc/$1/stat"); } 2>/dev/null || return 1
    stat=${stat##*) }
    # shellcheck disable=SC2086
    set -- $stat
    echo "${20}"
}

held_machine='' held_names=' ' held_entries=''
for entry in ${WORKFLOW_LOCKS-}; do
    IFS=: read -r pid ticks what <<<"$entry"
    [[ $(start_ticks "$pid") == "$ticks" ]] || continue
    held_entries+="$entry "
    if [[ $what == machine ]]; then held_machine=1; else held_names+="$what "; fi
done

if [[ $# -gt 0 && $1 != -* ]]; then
    # One repo's lock, beside the main checkout's .git so that every worktree takes the same one. It is held on
    # fd 9, which the command's children inherit, so it stays taken while any of them lives.
    if [[ ${RESOURCE_LOCKED-} != 1 ]]; then
        [[ -z $held_entries ]] || die "the repo's lock can't be taken from inside another lock; take it outside"
        common=$(git rev-parse --path-format=absolute --git-common-dir)
        lock="$common/resource.lock"
        exec 9>>"$lock"
        if ! flock -n 9; then
            echo "waiting for the lock ($lock)" >&2
            flock 9
        fi
        export RESOURCE_LOCKED=1
    fi
    exec "$@"
fi

mode='' first='' limit='' names=()
while [[ $# -gt 0 ]]; do
    case $1 in
        --limit)
            [[ $# -gt 1 && $2 =~ ^[1-9][0-9]{0,2}$ && $2 -le 240 ]] || die "--limit takes 1 to 240 minutes"
            limit=$2
            shift
            ;;
        --build | --quiet | --load)
            [[ -z $mode || $mode == "${1#--}" ]] || die "--$mode and $1 can't be combined"
            mode=${1#--}
            ;;
        --need)
            [[ $# -gt 1 ]] || die "--need takes a name"
            names+=("$2")
            shift
            ;;
        --first) first=1 ;;
        --help | -h)
            usage
            exit 0
            ;;
        --)
            shift
            break
            ;;
        -*) die "unknown option $1 (see --help)" ;;
        *) break ;;
    esac
    shift
done
[[ $# -gt 0 ]] || die "no command given (see --help)"
[[ -n $mode || ${#names[@]} -gt 0 ]] || die "say what to hold: --build, --quiet, --load or --need <name>"
[[ -z $first || ${#names[@]} -gt 0 ]] || die "--first goes with --need"

resources=${WORKFLOW_RESOURCES:-$HOME/.claude/workflow/resources.toml}
wanted=()
for name in "${names[@]}"; do
    if ! [[ $name =~ ^[a-z0-9_-]+$ ]] || ! grep -qxE "\[$name\][[:space:]]*" "$resources"; then
        die "'$name' isn't a registered resource; $resources has: $(
            sed -nE 's/^\[([a-z0-9_-]+)\].*/\1/p' "$resources" | paste -sd ' '
        )"
    fi
    [[ $held_names == *" $name "* ]] || wanted+=("$name")
done

if [[ ${#wanted[@]} -gt 0 ]]; then
    [[ -z $held_entries ]] ||
        die "--need ${wanted[0]} can't be taken from inside another lock; take it in the outermost workflow-lock"
    mapfile -t wanted < <(printf '%s\n' "${wanted[@]}" | LC_ALL=C sort -u)
fi
if [[ -n $held_machine ]]; then
    [[ $mode != quiet && $mode != load ]] ||
        die "--$mode can't be taken from inside a command that holds the machine; it could wait for its own parent"
    mode=''
fi

# `tools` is the PATH prefix the package adds for this script. The command gets the caller's PATH back, since a
# build script that watches PATH would otherwise rebuild whenever the lock is added or dropped.
command_path=${PATH#"${tools-}:"}
if [[ -z $mode && ${#wanted[@]} -eq 0 ]]; then
    export PATH=$command_path
    exec "$@"
fi

runtime=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
[[ -d $runtime ]] || die "no runtime directory ($runtime)"
dir=$runtime/workflow-locks
mkdir -p "$dir"

env_bin=$(command -v env) setpriv_bin=$(command -v setpriv)
ticks=$(start_ticks $$)
load_seconds=180
if [[ $mode == load ]]; then
    load_seconds=${WORKFLOW_LOCK_LOAD_SECONDS:-180}
    [[ $load_seconds =~ ^[1-9][0-9]{0,2}$ && $load_seconds -le 180 ]] || die "a load runs for 1 to 180 seconds"
    systemd_run=$(command -v systemd-run) || die "--load needs systemd-run"
fi
# A hung build or test holds every repo's builds behind it, and a check-in sees it only after a quarter of an hour.
# (constellation, 12-16: a deadlocked test held the machine 31 minutes while inference and hearth waited.)
# WORKFLOW_LOCK_LIMIT_SECONDS is for the tests.
limit_seconds=0
if [[ $mode != load ]]; then
    if [[ -n $limit ]]; then
        limit_seconds=$((limit * 60))
    elif [[ -z $first ]]; then
        limit_seconds=3600
        [[ $mode != build ]] || limit_seconds=1200
    fi
    ((limit_seconds == 0)) || limit_seconds=${WORKFLOW_LOCK_LIMIT_SECONDS:-$limit_seconds}
fi

describe_self() {
    local repo session common top
    if common=$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null); then
        repo=$(basename "${common%/.git}")
        top=$(git rev-parse --show-toplevel 2>/dev/null) || top=''
        [[ -z $top || $top == "${common%/.git}" ]] || repo+=" (worktree $(basename "$top"))"
        # A run started in the notes repo belongs to the project whose folder (the one with a STATUS.md) holds it.
        local notes dir
        notes=$(realpath -m -- "${WORKFLOW_NOTES_DIR:-$HOME/repos/notes}")
        if [[ ${common%/.git} == "$notes" ]]; then
            dir=$(realpath -- "$PWD")
            while [[ $dir == "$notes"/* && ! -e $dir/STATUS.md ]]; do dir=${dir%/*}; done
            [[ $dir == "$notes"/* ]] && repo="${dir#"$notes"/} (notes)"
        fi
    else
        repo=$PWD
    fi
    session=$(jq -r '.name // empty' "$HOME/.claude/sessions/${CLAUDE_PID:-none}.json" 2>/dev/null) || session=''
    session=${session:-${CLAUDE_CODE_SESSION_ID:-none}}
    printf '%s\n' "$$" "$ticks" "$repo" "$session" "$(date '+%F %T')" "$(printf '%q ' "$@")"
}
description=$(describe_self ${mode:+"--$mode"} ${first:+--first} ${limit:+--limit=$limit} "${wanted[@]/#/--need=}" "$@")

holder_files=()
record() {
    holder_files+=("$dir/$1.$$.holder")
    printf '%s\n' "$description" "$(printf '%(%F %T)T' -1)" >"$dir/.$1.$$"
    mv -f -- "$dir/.$1.$$" "$dir/$1.$$.holder"
}
want='' waiter_file=''
# The record of a run that waits for $want, which the reader lists as queued. Only a run that has to wait writes one.
write_waiter() {
    local file fields
    for file in "$dir/$want".*.waiter; do
        { mapfile -t fields <"$file"; } 2>/dev/null || continue
        [[ ${#fields[@]} -ge 6 && $(start_ticks "${fields[0]}") != "${fields[1]}" ]] || continue
        rm -f -- "$file"
    done
    waiter_file=$dir/$want.$$.waiter
    printf '%s\n' "$description" "$(printf '%(%F %T)T' -1)" >"$dir/.$want.$$.waiter"
    mv -f -- "$dir/.$want.$$.waiter" "$waiter_file"
}
drop_waiter() {
    [[ -z $waiter_file ]] || rm -f -- "$waiter_file"
    waiter_file=''
}
forget() {
    rm -f -- "$dir/$1.$$.holder"
}

show_holders() {
    local file fields
    for file in "$dir/$1".*.holder; do
        { mapfile -t fields <"$file"; } 2>/dev/null || continue
        [[ ${#fields[@]} -ge 6 ]] || continue
        if [[ $(start_ticks "${fields[0]}") != "${fields[1]}" ]]; then
            rm -f -- "$file"
            continue
        fi
        echo "  $2 ${fields[2]}, session \"${fields[3]}\", pid ${fields[0]}, since ${fields[4]}: ${fields[5]:0:200}" >&2
    done
}

child='' phase=waiting signalled='' ticket_file='' ticket_kind=''
# A terminal's Ctrl-C reaches the command as well, and a second SIGINT makes some programs quit without cleaning up.
# shellcheck disable=SC2329
from_terminal() {
    local stat
    stat=$(</proc/$$/stat)
    stat=${stat##*) }
    # shellcheck disable=SC2086
    set -- $stat
    [[ $3 == "$6" ]]
}
# shellcheck disable=SC2329
on_signal() {
    signalled=$1
    if [[ $phase == waiting ]]; then
        [[ -z $child ]] || kill -KILL "$child" 2>/dev/null || true
        trap - "$1"
        kill -s "$1" $$
    elif [[ $1 == TERM && -n $scope ]]; then
        systemctl --user stop --no-block "$scope" 2>/dev/null || kill -TERM "$child" 2>/dev/null || true
    elif [[ $1 != INT && $1 != QUIT ]] || ! from_terminal; then
        kill -s "$1" "$child" 2>/dev/null || true
    fi
}
# shellcheck disable=SC2329
cleanup() {
    [[ ${#holder_files[@]} -eq 0 ]] || rm -f -- "${holder_files[@]}"
    [[ -z $waiter_file ]] || rm -f -- "$waiter_file"
    [[ -z $ticket_file ]] || rm -f -- "$ticket_file"
}
trap cleanup EXIT
for signal in HUP INT TERM QUIT; do
    # shellcheck disable=SC2064
    trap "on_signal $signal" "$signal"
done

# The waiting flock has every descriptor taken so far, so it must not outlive this process. It runs in the
# background because bash handles a signal only after a foreground child ends.
wait_lock() {
    "$setpriv_bin" --pdeathsig KILL flock "$@" &
    child=$!
    wait "$child"
    child=''
}

# A queue of tickets in front of the locks decides when a run may try for one; the flock on the lock file is still
# the exclusion, so a copy of workflow-lock without the queue can run beside this one.
inotify_bin=$(command -v inotifywait) || inotify_bin=''
wait_queue() {
    if [[ -n $inotify_bin ]]; then
        # Exit 2 is its timeout, which is what finds a killed owner: it leaves no event.
        "$setpriv_bin" --pdeathsig KILL "$inotify_bin" -qq -t 2 -e delete -e moved_from "$dir" &
    else
        "$setpriv_bin" --pdeathsig KILL sleep 1 &
    fi
    child=$!
    wait "$child" || true
    child=''
}

# The ticket is written under the lock on the counter, so tickets appear in the order the numbers were given.
take_ticket() { # <base> <kind>
    local base=$1 seq seq_fd class=1 file
    ticket_kind=$2
    [[ -z $first || $base != need-* ]] || class=0
    exec {seq_fd}>>"$dir/$base.seq"
    flock "$seq_fd"
    seq=''
    { read -r seq <"$dir/$base.seq"; } 2>/dev/null || true
    seq=$((10#${seq:-0} + 1))
    printf '%s\n' "$seq" >"$dir/$base.seq"
    file=$dir/$base.$class$(printf '%012d' "$seq").ticket
    printf '%s\n' "$description" "$(printf '%(%F %T)T' -1)" "$ticket_kind" >"$dir/.$base.$$.ticket"
    mv -f -- "$dir/.$base.$$.ticket" "$file"
    ticket_file=$file
    exec {seq_fd}>&-
}
drop_ticket() {
    [[ -z $ticket_file ]] || rm -f -- "$ticket_file"
    ticket_file=''
}

live_tickets=() live_kinds=()
# The live tickets of a queue in the order they were taken; those whose owner is gone are removed.
sweep_tickets() { # <base>
    local LC_COLLATE=C file fields
    live_tickets=() live_kinds=()
    for file in "$dir/$1".*.ticket; do
        { mapfile -t fields <"$file"; } 2>/dev/null || continue
        [[ ${#fields[@]} -ge 8 ]] || continue
        if [[ $(start_ticks "${fields[0]}") != "${fields[1]}" ]]; then
            rm -f -- "$file"
            continue
        fi
        live_tickets+=("$file")
        live_kinds+=("${fields[7]}")
    done
}

ahead=0 can_go='' next_ticket=''
# How many live tickets are ahead of this run's, and whether it may try now: a name needs none ahead, a build also
# goes beside builds, and a run that takes the machine alone needs none ahead.
queue_state() { # <base>
    local i found=''
    sweep_tickets "$1"
    ahead=0 can_go=1 next_ticket=''
    for ((i = 0; i < ${#live_tickets[@]}; i++)); do
        if [[ ${live_tickets[i]} == "$ticket_file" ]]; then
            found=1
            break
        fi
        ahead=$((ahead + 1))
        [[ -n $next_ticket ]] || next_ticket=${live_tickets[i]}
        [[ $ticket_kind == build && ${live_kinds[i]} == build ]] || can_go=''
    done
    [[ -n $found ]] || die "this run's ticket $ticket_file is gone"
}

ordinal() {
    local n=$1 suffix=th
    if ((n % 100 < 11 || n % 100 > 13)); then
        case $((n % 10)) in
            1) suffix=st ;;
            2) suffix=nd ;;
            3) suffix=rd ;;
            *) ;;
        esac
    fi
    echo "$n$suffix"
}

waiting_since=''
await_turn() { # <base> <what to call it>
    local base=$1 label=$2 best=0 place fields
    while :; do
        queue_state "$base"
        [[ -z $can_go ]] || return 0
        [[ -n $waiter_file ]] || write_waiter
        if [[ -z $waiting_since ]]; then waiting_since=$SECONDS; fi
        place=$((ahead + 1))
        if ((best == 0 || place < best)); then
            echo "workflow-lock: waiting for $label ($(ordinal "$place") in line)" >&2
            if ((best == 0)); then
                show_holders "$base.lock" "held by"
                if { mapfile -t fields <"$next_ticket"; } 2>/dev/null && [[ ${#fields[@]} -ge 6 ]]; then
                    echo "  next: ${fields[2]}, session \"${fields[3]}\", pid ${fields[0]}, since ${fields[4]}: ${fields[5]:0:200}" >&2
                fi
            fi
            best=$place
        fi
        wait_queue
    done
}

take() { # <lock> <fd> <what to call it> [flock options]
    local lock=$1 fd=$2 label=$3
    shift 3
    flock -n "$@" "$fd" && return
    [[ -n $waiter_file ]] || write_waiter
    if [[ -z $waiting_since ]]; then waiting_since=$SECONDS; fi
    echo "workflow-lock: waiting for $label" >&2
    if [[ $lock == *.gate ]]; then
        show_holders "${lock%.gate}.lock" "held by"
        show_holders "$lock" "next:"
    else
        show_holders "$lock" "held by"
    fi
    wait_lock "$@" "$fd"
}

fds=() entries=$held_entries
take_name() {
    local name=$1 gate_fd lock_fd first_fd
    want=need-$name.lock
    exec {lock_fd}>>"$dir/need-$name.lock" {first_fd}>>"$dir/need-$name.first"
    take_ticket "need-$name" need
    if [[ -n $first ]]; then
        await_turn "need-$name" "$name"
        take "need-$name.first" "$first_fd" "$name, behind another --first run"
        record "need-$name.first"
        take "need-$name.lock" "$lock_fd" "$name; this run goes next"
        forget "need-$name.first"
    else
        exec {gate_fd}>>"$dir/need-$name.gate"
        while :; do
            await_turn "need-$name" "$name"
            take "need-$name.gate" "$gate_fd" "$name"
            record "need-$name.gate"
            take "need-$name.lock" "$lock_fd" "$name"
            if flock -n -s "$first_fd"; then
                queue_state "need-$name"
                [[ -z $can_go ]] || break
            fi
            flock -u "$lock_fd"
            flock -u "$gate_fd"
            forget "need-$name.gate"
            # A --first run of a copy without the queue holds .first and has no ticket; waiting for it avoids a busy loop.
            queue_state "need-$name"
            [[ -z $can_go ]] || take "need-$name.first" "$first_fd" "$name, behind a --first run" -s
            flock -u "$first_fd"
        done
        forget "need-$name.gate"
        exec {gate_fd}>&-
    fi
    exec {first_fd}>&-
    record "need-$name.lock"
    drop_ticket
    drop_waiter
    fds+=("$lock_fd")
    entries+="$$:$ticks:$name "
}

for name in "${wanted[@]}"; do take_name "$name"; done
if [[ -n $mode ]]; then
    exec {gate_fd}>>"$dir/machine.gate" {machine_fd}>>"$dir/machine.lock"
    want=machine.lock
    share=-x kind=alone
    [[ $mode != build ]] || share=-s kind=build
    take_ticket machine "$kind"
    await_turn machine "the machine"
    take machine.gate "$gate_fd" "the machine"
    record machine.gate
    take machine.lock "$machine_fd" "the machine" "$share"
    record machine.lock
    drop_ticket
    drop_waiter
    forget machine.gate
    exec {gate_fd}>&-
    fds+=("$machine_fd")
    entries+="$$:$ticks:machine "
fi
[[ -z $waiting_since ]] || echo "workflow-lock: started after waiting $((SECONDS - waiting_since)) s" >&2

scope='' prefix=()
if [[ $mode == load ]]; then
    scope=workflow-load-$$-$ticks.scope
    prefix=("$systemd_run" --user --scope --quiet --collect --unit="$scope"
        -p "RuntimeMaxSec=$load_seconds" -p TimeoutStopSec=5 --)
fi

tree_of() { # <pid>: it and every process under it
    local root=$1 file line pid queue out=()
    local -A kids=()
    for file in /proc/[0-9]*/stat; do
        { read -r line <"$file"; } 2>/dev/null || continue
        pid=${file#/proc/}
        line=${line##*) }
        # shellcheck disable=SC2086
        set -- $line
        kids[$2]+=" ${pid%/stat}"
    done
    queue=("$root")
    while ((${#queue[@]} > 0)); do
        pid=${queue[0]}
        queue=("${queue[@]:1}")
        out+=("$pid")
        # shellcheck disable=SC2206
        queue+=(${kids[$pid]-})
    done
    echo "${out[*]}"
}
timer=''
start_timer() { # <seconds>
    (
        for fd in "${fds[@]}"; do exec {fd}>&-; done
        exec "$setpriv_bin" --pdeathsig KILL sleep "$1"
    ) &
    timer=$!
}
# Centiseconds since boot, left in $now.
uptime_now() {
    local up
    read -r up _ </proc/uptime
    now=$((10#${up/./}))
}
# The timer for what is left of a period that began at <start>, at least 1 s.
resume_timer() { # <seconds> <start>
    local left
    uptime_now
    left=$(($1 * 100 - (now - $2)))
    ((left >= 100)) || left=100
    start_timer "$((left / 100)).$((left / 10 % 10))$((left % 10))"
}

started=$SECONDS
uptime_now
limit_from=$now stop_from=0
# Bash starts background jobs with SIGINT and SIGQUIT ignored and stdin on /dev/null, hence env and <&0.
(
    for fd in "${fds[@]}"; do exec {fd}>&-; done
    export WORKFLOW_LOCKS=${entries% } PATH=$command_path
    exec "$env_bin" --default-signal=INT,QUIT "$setpriv_bin" --pdeathsig TERM -- "${prefix[@]}" "$@"
) <&0 &
child=$! phase=running
((limit_seconds == 0)) || start_timer "$limit_seconds"
timed_out='' stop_pids=''
while :; do
    signalled='' ended=''
    status=0
    if [[ -n $timer ]]; then
        wait -n -p ended "$child" "$timer" || status=$?
    else
        wait "$child" || status=$?
    fi
    # An ending is acted on even with a signal pending: a second wait for a collected job gives 127.
    if [[ -n $timer && ${ended-} == "$timer" ]]; then
        timer=''
        # A timer that didn't end with 0 was killed, as TaskStop does to every process it finds: no time ran out.
        if ((status != 0)); then
            if [[ -z $timed_out ]]; then
                resume_timer "$limit_seconds" "$limit_from"
            else
                resume_timer 5 "$stop_from"
            fi
        elif [[ -z $timed_out ]]; then
            timed_out=1
            stop_pids=$(tree_of "$child")
            if ((limit_seconds % 60 == 0)); then shown="$((limit_seconds / 60)) min"; else shown="$limit_seconds s"; fi
            echo "workflow-lock: stopped at its limit of $shown, a hang or a run too long to share the lock;" \
                "one that needs longer takes --limit <minutes>" >&2
            # shellcheck disable=SC2086
            kill -TERM $stop_pids 2>/dev/null || true
            uptime_now
            stop_from=$now
            start_timer 5
        else
            # shellcheck disable=SC2086
            kill -KILL $stop_pids 2>/dev/null || true
        fi
        continue
    fi
    [[ -n $signalled && ${ended-} != "$child" ]] || break
done
[[ -z $timer ]] || kill "$timer" 2>/dev/null || true
if [[ -n $timed_out ]]; then
    # shellcheck disable=SC2086
    kill -KILL $stop_pids 2>/dev/null || true
    status=124
fi

if [[ -n $scope ]]; then
    systemctl --user stop "$scope" 2>/dev/null || true
    if ((SECONDS - started >= load_seconds)); then
        echo "workflow-lock: the load was stopped at its limit of $load_seconds s" >&2
    fi
fi
exit "$status"
