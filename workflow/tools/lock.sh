#!/usr/bin/env bash
# Runs a command holding the machine or a registered resource, waiting while another session has it.
# The design and the reasons are in plans/locks.md of the claude repo.
set -euo pipefail

usage() {
    machine_limits
    cat <<EOF
Usage: workflow-lock [options] <command> [args]

  --build        hold the machine, shared with other builds
  --quiet        hold the machine alone
  --load         hold the machine alone, in a systemd scope stopped after 3 minutes
  --need <name>  hold a resource from ~/.claude/workflow/resources.toml; may be repeated and combined
  --first        go before everyone else waiting for the --need resources, and as a --build run also for the machine,
                 whatever the pressure; only for runs the user starts by hand or is waiting for
  --limit <min>  stop the command and its children after this many minutes of holding the lock (1 to 240)
  --memory-limit <GB>  give the run this much memory instead of $memory_gb GB (1 to 999)

While builds run or wait, --quiet and --load runs let them go first until 20 minutes after the last such run
ended; then all that wait run one after another, starting for at most 10 minutes before the builds go again.
One that has waited 3 minutes for the running builds to end lets the waiting builds start and tries again 10 minutes
later, at most 3 times.
While $free_builds or more builds run, further ones start one at a time, and only while CPU and I/O pressure are low; while
both are very low and fewer than $burst_builds builds run, up to 3 may start within 10 s.
A build of a workflow-land landing's check queues where the landing started, before builds that came later.
A run is stopped at its limit, 20 minutes for --build, 45 for a --build run of a workflow-land check, and 60 otherwise;
one with --first and --need has none unless given one.
A run and all its processes get $memory_gb GB of memory, without swap, and one that passes it is killed.
A --build run's NIX_CONFIG starts with cores = $nix_cores and max-jobs = $nix_jobs; the caller's own settings follow and win.
The lock ends with the command, and background processes the command leaves don't keep it.
Without options the command holds its repo's own lock, kept for repos that still use it.

The figures above follow this machine's memory and threads. ~/.claude/workflow/machine.toml can set memory_gb,
free_builds, burst_builds, nix_cores and nix_jobs, one "key = number" a line.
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

# The figures that depend on the machine: its memory and threads give the defaults, and machine.toml may set each.
machine_limits() {
    local key value rest threads line file
    total_kb=0
    {
        while read -r key value rest; do
            [[ $key != MemTotal: ]] || total_kb=$value
        done <"${WORKFLOW_LOCK_MEMINFO:-/proc/meminfo}"
    } 2>/dev/null || true
    # All of them: plain nproc follows the caller's CPU affinity and OMP_NUM_THREADS.
    threads=${WORKFLOW_LOCK_THREADS:-$(nproc --all 2>/dev/null || true)}
    memory_gb=32 free_builds=6 burst_builds=12 nix_cores=6 nix_jobs=2
    if [[ $total_kb =~ ^[1-9][0-9]{0,14}$ ]]; then
        # Half the memory, rounded up to a multiple of 4 GB.
        memory_gb=$(((total_kb + (8 << 20) - 1) / (8 << 20)))
        memory_gb=$((memory_gb * 4))
    else
        total_kb=0
    fi
    if [[ $threads =~ ^[1-9][0-9]{0,5}$ ]]; then
        free_builds=$((threads / 4 > 1 ? threads / 4 : 1))
        burst_builds=$((threads / 2 > 2 ? threads / 2 : 2))
        nix_cores=$((threads / 4 > 2 ? threads / 4 : 2))
    fi

    file=${WORKFLOW_LOCK_MACHINE_FILE:-$HOME/.claude/workflow/machine.toml}
    [[ -e $file ]] || return 0
    if [[ ! -f $file || ! -r $file ]]; then
        echo "workflow-lock: $file: not a readable file; using the defaults" >&2
        return 0
    fi
    local -A default=([memory_gb]=$memory_gb [free_builds]=$free_builds [burst_builds]=$burst_builds
        [nix_cores]=$nix_cores [nix_jobs]=$nix_jobs)
    while IFS= read -r line || [[ -n $line ]]; do
        line=${line%%#*}
        [[ $line =~ [^[:space:]] ]] || continue
        if ! [[ $line =~ ^[[:space:]]*([^[:space:]=]+)[[:space:]]*=[[:space:]]*(.*)$ ]]; then
            echo "workflow-lock: $file: not \"key = number\": '$line'" >&2
            continue
        fi
        key=${BASH_REMATCH[1]} value=${BASH_REMATCH[2]}
        value=${value%"${value##*[![:space:]]}"}
        case $key in
            memory_gb | free_builds | burst_builds | nix_cores | nix_jobs) ;;
            *)
                echo "workflow-lock: $file: unknown key '$key'" >&2
                continue
                ;;
        esac
        if [[ $value =~ ^[0-9]{1,3}$ ]] && ((10#$value > 0)); then
            printf -v "$key" '%s' "$((10#$value))"
        else
            echo "workflow-lock: $file: $key takes 1 to 999, not '$value'; using ${default[$key]}" >&2
            printf -v "$key" '%s' "${default[$key]}"
        fi
    done <"$file"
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

mode='' first='' limit='' memory='' names=()
while [[ $# -gt 0 ]]; do
    case $1 in
        --limit)
            [[ $# -gt 1 && $2 =~ ^[1-9][0-9]{0,2}$ && $2 -le 240 ]] || die "--limit takes 1 to 240 minutes"
            limit=$2
            shift
            ;;
        --memory-limit)
            [[ $# -gt 1 && $2 =~ ^[1-9][0-9]{0,2}$ ]] || die "--memory-limit takes 1 to 999 GB"
            memory=$2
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
[[ -z $first || ${#names[@]} -gt 0 || $mode == build ]] || die "--first goes with --need or --build"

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
[[ -z $memory || -z $held_entries || $mode == load ]] ||
    echo "workflow-lock: inside another lock, whose memory limit holds instead of --memory-limit" >&2

# `tools` is the PATH prefix the package adds for this script. The command gets the caller's PATH back, since a
# build script that watches PATH would otherwise rebuild whenever the lock is added or dropped.
command_path=${PATH#"${tools-}:"}
if [[ -z $mode && ${#wanted[@]} -eq 0 ]]; then
    export PATH=$command_path
    exec "$@"
fi

machine_limits
if [[ -n $memory ]] && ((total_kb > 0 && memory << 20 > total_kb)); then
    echo "workflow-lock: --memory-limit $memory is more than this machine's $((total_kb >> 20)) GB of memory" >&2
fi

runtime=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
[[ -d $runtime ]] || die "no runtime directory ($runtime)"
dir=$runtime/workflow-locks
mkdir -p "$dir"

env_bin=$(command -v env) setpriv_bin=$(command -v setpriv)
ticks=$(start_ticks $$)
systemd_run=$(command -v systemd-run) || systemd_run=''
load_seconds=180
if [[ $mode == load ]]; then
    load_seconds=${WORKFLOW_LOCK_LOAD_SECONDS:-180}
    [[ $load_seconds =~ ^[1-9][0-9]{0,2}$ && $load_seconds -le 180 ]] || die "a load runs for 1 to 180 seconds"
    [[ -n $systemd_run ]] || die "--load needs systemd-run"
fi
# A hung build or test holds every repo's builds behind it, and a check-in sees it only after a quarter of an hour.
# (constellation, 12-16: a deadlocked test held the machine 31 minutes while inference and hearth waited.)
# The steps of a landing's check, or of --check, get longer: under load they pass 20 minutes without hanging. (claude and
# media, 12-24: two checks were stopped at 20 minutes and rerun.) WORKFLOW_LAND_RUN is the pid and start ticks of the
# workflow-land that runs the check, which a process left behind by the check keeps after the run has ended.
# WORKFLOW_LOCK_LIMIT_SECONDS is for the tests.
in_land_run() {
    local pid started
    [[ ${WORKFLOW_LAND_RUN-} =~ ^([1-9][0-9]*):([0-9]+)$ ]] || return 1
    pid=${BASH_REMATCH[1]} started=${BASH_REMATCH[2]}
    [[ $(start_ticks "$pid") == "$started" ]]
}
limit_seconds=0
if [[ $mode != load ]]; then
    if [[ -n $limit ]]; then
        limit_seconds=$((limit * 60))
    elif [[ -z $first || ${#names[@]} -eq 0 ]]; then
        limit_seconds=3600
        if [[ $mode == build ]]; then
            limit_seconds=1200
            ! in_land_run || limit_seconds=2700
        fi
    fi
    ((limit_seconds == 0)) || limit_seconds=${WORKFLOW_LOCK_LIMIT_SECONDS:-$limit_seconds}
fi

# The periods, the pacing and the pressure files can be set for the tests.
batch_every=$((${WORKFLOW_LOCK_BATCH_EVERY:-1200} * 100))
batch_length=$((${WORKFLOW_LOCK_BATCH_SECONDS:-600} * 100))
# A run that takes the machine alone holds new builds back while the running ones end. Past drain_longest seconds it
# lets the waiting ones go and is due again drain_again later, up to drain_most times.
drain_longest=${WORKFLOW_LOCK_DRAIN_SECONDS:-180}
drain_again=$((${WORKFLOW_LOCK_DRAIN_AGAIN_SECONDS:-600} * 100))
drain_most=${WORKFLOW_LOCK_DRAIN_TIMES:-3}
((drain_longest * 100 <= batch_every)) || drain_longest=$((batch_every / 100))
((drain_again <= batch_every)) || drain_again=$batch_every
pace_free=${WORKFLOW_LOCK_PACE_FREE:-$free_builds}
pace_apart=$((${WORKFLOW_LOCK_PACE_SECONDS:-10} * 100))
pace_pressure=${WORKFLOW_LOCK_PACE_PRESSURE:-60}
pace_longest=$((${WORKFLOW_LOCK_PACE_LONGEST:-600} * 100))
pace_late=$((${WORKFLOW_LOCK_PACE_LATE_SECONDS:-60} * 100))
# Pressure shows a new build only after 20 to 30 s, so the number running is what bounds a burst.
pace_burst=${WORKFLOW_LOCK_PACE_BURST:-3}
pace_calm=${WORKFLOW_LOCK_PACE_CALM:-30}
pace_burst_builds=${WORKFLOW_LOCK_PACE_BURST_BUILDS:-$burst_builds}
pressure_file=${WORKFLOW_LOCK_PRESSURE_FILE:-/proc/pressure/cpu}
io_pressure_file=${WORKFLOW_LOCK_IO_PRESSURE_FILE:-/proc/pressure/io}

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
description=$(describe_self ${mode:+"--$mode"} ${first:+--first} ${limit:+--limit=$limit} "${wanted[@]/#/--need=}" \
    ${memory:+--memory-limit=$memory} "$@")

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

child='' phase=waiting signalled='' got_signal='' ticket_file='' ticket_kind='' need_ticket='' alone_mine=''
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
    signalled=$1 got_signal=1
    if [[ $phase == waiting ]]; then
        [[ -z $child ]] || kill -KILL "$child" 2>/dev/null || true
        trap - "$1"
        kill -s "$1" $$
    elif [[ $1 == TERM && $mode == load ]]; then
        systemctl --user stop --no-block "$scope" 2>/dev/null || kill -TERM "$child" 2>/dev/null || true
    elif [[ $1 != INT && $1 != QUIT ]] || ! from_terminal; then
        kill -s "$1" "$child" 2>/dev/null || true
    fi
}
# shellcheck disable=SC2329
cleanup() {
    [[ -z $alone_mine ]] || end_alone
    [[ -z $need_ticket ]] || rm -f -- "$need_ticket"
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
    local status=0
    "$setpriv_bin" --pdeathsig KILL flock "$@" &
    child=$!
    wait "$child" || status=$?
    child=''
    return "$status"
}

# A queue of tickets in front of the locks decides when a run may try for one; the flock on the lock file is still
# the exclusion, so a copy of workflow-lock without the queue can run beside this one.
inotify_bin=$(command -v inotifywait) || inotify_bin=''
wait_queue() {
    if [[ -n $inotify_bin ]]; then
        # Exit 2 is its timeout, which is what finds a killed owner: it leaves no event.
        # Only tickets and holders: the renames of machine.state and the temporary files would wake every waiter.
        "$setpriv_bin" --pdeathsig KILL "$inotify_bin" -qq -t 2 -e delete -e moved_from \
            --include '/[^./][^/]*\.(ticket|holder)$' "$dir" &
    else
        "$setpriv_bin" --pdeathsig KILL sleep 1 &
    fi
    child=$!
    wait "$child" || true
    child=''
}

# A landing draws a number when it starts (WORKFLOW_LAND_PLACE, see land.sh), and each of its builds queues under
# it unless another of its runs waits there. Sets $landing_number, or returns 1 when there is none to use.
landing_number=''
landing_place() { # <the counter>
    local pid started number place_dir file fields
    IFS=: read -r pid started number place_dir <<<"${WORKFLOW_LAND_PLACE-}"
    [[ $pid =~ ^[0-9]+$ && $number =~ ^[0-9]{1,12}$ && $place_dir == "$dir" ]] || return 1
    is_live "$pid" "$started" || return 1
    landing_number=$((10#$number))
    ((landing_number <= $1)) || return 1
    for file in "$dir"/machine.[01]"$(printf '%012d' "$landing_number")".ticket; do
        { mapfile -t fields <"$file"; } 2>/dev/null || continue
        ! is_live "${fields[0]-}" "${fields[1]-}" || return 1
    done
}

# The ticket is written under the lock on the counter, so tickets appear in the order the numbers were given.
take_ticket() { # <base> <kind> [alone]
    local base=$1 seq seq_fd class=1 file
    # A 9th line marks a ticket of this version; `alone` on a name's says the run will want the machine alone.
    local version="2${3:+ $3}"
    ticket_kind=$2
    [[ -z $first || ($base != need-* && $2 != build) ]] || class=0
    exec {seq_fd}>>"$dir/$base.seq"
    flock "$seq_fd"
    seq=''
    { read -r seq <"$dir/$base.seq"; } 2>/dev/null || true
    seq=$((10#${seq:-0}))
    if [[ $base == machine && $ticket_kind == build && -z $first ]] && landing_place "$seq"; then
        seq=$landing_number
    else
        seq=$((seq + 1))
        printf '%s\n' "$seq" >"$dir/$base.seq"
    fi
    file=$dir/$base.$class$(printf '%012d' "$seq").ticket
    printf '%s\n' "$description" "$(printf '%(%F %T)T' -1)" "$ticket_kind" "$version" >"$dir/.$base.$$.ticket"
    mv -f -- "$dir/.$base.$$.ticket" "$file"
    ticket_file=$file
    exec {seq_fd}>&-
}
drop_ticket() {
    [[ -z $ticket_file ]] || rm -f -- "$ticket_file"
    ticket_file=''
}

# Without a fork: every waiter checks every ticket and holder each time it wakes.
is_live() { # <pid> <start ticks>
    local stat='' want=$2
    { read -r -d '' stat <"/proc/$1/stat"; } 2>/dev/null || true
    [[ -n $stat ]] || return 1
    stat=${stat##*) }
    # shellcheck disable=SC2086
    set -- $stat
    [[ ${20} == "$want" ]]
}

live_tickets=() live_kinds=() live_new=()
# The live tickets of a queue in the order they were taken; those whose owner is gone are removed.
sweep_tickets() { # <base>
    local LC_COLLATE=C file fields
    live_tickets=() live_kinds=() live_new=()
    for file in "$dir/$1".*.ticket; do
        { mapfile -t fields <"$file"; } 2>/dev/null || continue
        [[ ${#fields[@]} -ge 8 ]] || continue
        if ! is_live "${fields[0]}" "${fields[1]}"; then
            rm -f -- "$file"
            continue
        fi
        live_tickets+=("$file")
        live_kinds+=("${fields[7]}")
        live_new+=("${fields[8]-}")
    done
}

ahead=0 can_go='' next_ticket=''
# How many live tickets are ahead of this run's in a name's queue, and whether it may try now, which takes none.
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
        can_go=''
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

# Centiseconds since boot, left in $now.
uptime_now() {
    local up
    read -r up _ </proc/uptime
    now=$((10#${up/./}))
}

# machine.state is one line: when the present batch of runs that take the machine alone began, when the last such run
# ended, the pid of the one running and when the last build started. Times are uptime_now's and 0 is never. It is
# written only while holding machine.gate, or machine.lock alone.
batch_start=0 last_end=0 alone_pid=0 last_build=0
read_state() {
    local line='' number='(0|[1-9][0-9]{0,14})'
    { read -r line <"$dir/machine.state"; } 2>/dev/null || true
    batch_start=0 last_end=0 alone_pid=0 last_build=0
    uptime_now
    [[ $line =~ ^$number\ $number\ $number\ $number$ ]] || return 0
    # A time still to come can't be real, and would keep a batch open for good.
    ((BASH_REMATCH[1] <= now && BASH_REMATCH[2] <= now && BASH_REMATCH[4] <= now)) || return 0
    read -r batch_start last_end alone_pid last_build <<<"$line"
}
write_state() {
    printf '%s %s %s %s\n' "$batch_start" "$last_end" "$alone_pid" "$last_build" >"$dir/.machine.state.$$"
    mv -f -- "$dir/.machine.state.$$" "$dir/machine.state"
}
end_alone() {
    [[ -n $alone_mine ]] || return 0
    alone_mine=''
    read_state
    last_end=$now alone_pid=0
    write_state
}

# The runs that hold the names for a --quiet or --load run and are about to take their machine ticket: first in the
# queue of their last name, which nobody else holds. Their pids and tickets.
joining=()
find_joining() {
    local LC_COLLATE=C file other base pid fields held
    joining=()
    for file in "$dir"/need-*.ticket; do
        { mapfile -t fields <"$file"; } 2>/dev/null || continue
        [[ ${#fields[@]} -ge 9 && ${fields[8]} == '2 alone' ]] || continue
        pid=${fields[0]}
        is_live "$pid" "${fields[1]}" || continue
        base=${file##*/}
        base=${base%.*.ticket}
        for other in "$dir/$base".*.ticket; do
            { mapfile -t fields <"$other"; } 2>/dev/null || continue
            [[ ${#fields[@]} -ge 8 ]] && is_live "${fields[0]}" "${fields[1]}" && break
        done
        [[ $other == "$file" ]] || continue
        held=''
        for other in "$dir/$base.lock".*.holder; do
            { mapfile -t fields <"$other"; } 2>/dev/null || continue
            [[ ${#fields[@]} -ge 6 && ${fields[0]} != "$pid" ]] && is_live "${fields[0]}" "${fields[1]}" && held=1
        done
        [[ -n $held ]] || joining+=("$pid $file")
    done
}

# The whole percent of the last 10 and 60 s in which some task waited for a CPU and for I/O, as text in `pressures`,
# which is empty if neither can be told; `pressure_high` when one of them has reached the limit, `pressure_calm` when
# both can be told and are under pace_calm. For I/O too it is the `some` figure: `full` falls to a few percent on a
# saturated disk as soon as other tasks compute.
pressures='' pressure_high='' pressure_calm=''
read_pressure() {
    local what file line percent='([0-9]{1,3})(\.[0-9]+)?' last10 last60 calm=0
    pressures='' pressure_high='' pressure_calm=''
    for what in CPU I/O; do
        file=$pressure_file line=''
        [[ $what == CPU ]] || file=$io_pressure_file
        { read -r line <"$file"; } 2>/dev/null || true
        [[ $line =~ ^some\ avg10=$percent\ avg60=$percent(\ |$) ]] || continue
        last10=$((10#${BASH_REMATCH[1]})) last60=$((10#${BASH_REMATCH[3]}))
        pressures+="${pressures:+ and }$what pressure ($last10% over 10 s, $last60% over 60 s)"
        ((last10 < pace_pressure && last60 < pace_pressure)) || pressure_high=1
        ((last10 >= pace_calm || last60 >= pace_calm)) || calm=$((calm + 1))
    done
    ((calm < 2)) || pressure_calm=1
}

# Whether a build may start beside those that run: freely up to pace_free of them, beyond that only the first in
# line, apart from the last start and while all pressure figures are low, as the 10 s ones alone can fall for a minute
# on a loaded machine. While the pressure is calm, the first in line needn't keep apart until pace_burst have started
# within pace_apart. One held for pace_longest goes despite the pressure.
paced_since=''
pace_allows() { # <builds running> <0-based place in line> <of those running, started within pace_apart>
    (($2 >= pace_free - $1)) || return 0
    read_pressure
    [[ -n $pressures ]] || return 0
    [[ -n $paced_since ]] || paced_since=$now
    (($2 == 0)) || return 1
    { [[ -z $pressure_high ]] && ((now - last_build >= pace_apart)); } ||
        { [[ -n $pressure_calm ]] && (($1 < pace_burst_builds && $3 < pace_burst)); } ||
        ((now - paced_since >= pace_longest && now - last_build >= pace_late))
}

# Whether this run may try for the machine now, and if not, why: `reason` names the case, `detail` ends the message
# and `place` is this run's, smaller being better. `open` says that a batch is going on.
open='' reason='' detail='' place=0
machine_state() {
    local i file fields due='' alone_held='' builds=0 builds_waiting=0 first_alone='' mine='' alone_ahead=0
    local alone_waiting=0 entry pids=' ' build_place=0 first_build='' recent=0 since
    can_go='' next_ticket='' open='' reason='' detail='' place=0
    read_state
    if ((batch_start > 0 && now - batch_start < batch_length)); then open=1; fi
    if ((last_end == 0 || now - last_end >= batch_every)); then due=1; fi
    # Names' tickets before the machine's, and those before the holders: a run moving on has the later record
    # before it drops the earlier one.
    joining=()
    [[ -z $open || $ticket_kind != build ]] || find_joining
    sweep_tickets machine
    # A copy without batches lets no run take the machine alone while anyone is ahead of it, so this one doesn't wait
    # for such a run; nor does such a copy's build pass a run of this one, so it isn't counted as waiting behind one.
    for ((i = 0; i < ${#live_tickets[@]}; i++)); do
        file=${live_tickets[i]}
        if [[ $file == "$ticket_file" ]]; then
            mine=$i
            build_place=$builds_waiting
        fi
        [[ ${live_kinds[i]} != build || ${file##*/machine.} != 0* ]] || first_build=1
        if [[ ${live_kinds[i]} == alone && -n ${live_new[i]} ]]; then
            [[ -n $first_alone ]] || first_alone=$i
            [[ -n $mine ]] || alone_ahead=$((alone_ahead + 1))
            alone_waiting=$((alone_waiting + 1))
            { mapfile -t fields <"$file"; } 2>/dev/null && pids+="${fields[0]-} "
        elif [[ ${live_kinds[i]} == build && (-n ${live_new[i]} || -z $first_alone) ]]; then
            builds_waiting=$((builds_waiting + 1))
        fi
    done
    [[ -n $mine ]] || die "this run's ticket $ticket_file is gone"
    # A record's 7th line is when its run got the lock, in this form, which sorts by time.
    printf -v since '%(%F %T)T' "$((EPOCHSECONDS - pace_apart / 100))"
    for file in "$dir"/machine.lock.*.holder; do
        { mapfile -t fields <"$file"; } 2>/dev/null || continue
        [[ ${#fields[@]} -ge 6 ]] || continue
        is_live "${fields[0]}" "${fields[1]}" || continue
        if [[ ${fields[5]} == '--build '* ]]; then builds=$((builds + 1)); else alone_held=1; fi
        [[ ${fields[6]-} < $since ]] || recent=$((recent + 1))
    done

    if [[ $ticket_kind == alone ]]; then
        place=$((alone_ahead + 1))
        [[ $first_alone == "$mine" ]] || next_ticket=${live_tickets[${first_alone:-$mine}]}
        if [[ -n $first_build ]]; then
            reason=line
            detail='; a --first build goes before it'
        elif [[ -z $alone_held && $first_alone == "$mine" ]]; then
            if [[ -n $open || -n $due ]] || ((builds == 0 && builds_waiting == 0)); then
                can_go=1
                return 0
            fi
            reason=deferred
            detail="; builds go first for up to $(((batch_every - (now - last_end) + 5999) / 6000)) min"
        else
            reason=line
        fi
        detail=" ($(ordinal "$place") in line to have it alone)$detail"
    elif [[ -n $first ]]; then
        if [[ -z $alone_held ]]; then
            can_go=1
            return 0
        fi
        reason=behind place=1 detail=', behind the run that has it alone'
    else
        [[ -z $first_alone ]] || next_ticket=${live_tickets[first_alone]}
        for entry in "${joining[@]}"; do
            [[ $pids != *" ${entry%% *} "* ]] || continue
            alone_waiting=$((alone_waiting + 1))
            [[ -n $next_ticket ]] || next_ticket=${entry#* }
        done
        if [[ -z $alone_held && (-z $first_alone || -z $open$due) ]] && ((${#joining[@]} == 0)); then
            if pace_allows "$builds" "$build_place" "$recent"; then
                can_go=1
                return 0
            fi
            place=$((build_place + 1))
            reason=pace
            detail=" ($(ordinal "$place") build in line); $builds builds run, and more start one at a time"
            detail+=" while each figure of $pressures is under $pace_pressure%"
            return 0
        fi
        paced_since=''
        place=$((alone_waiting + ${alone_held:-0}))
        reason=behind
        detail=", behind $place run(s) that take it alone"
    fi
}

said='' said_place=0 put_off=0 put_off_note=''
# Prints what this run waits for when the reason changes or its place gets better.
say_waiting() { # <reason> <place> <end of the message>
    local fields
    [[ -n $waiter_file ]] || write_waiter
    if [[ -z $waiting_since ]]; then waiting_since=$SECONDS; fi
    [[ $1 != "$said" ]] || (($2 < said_place)) || return 0
    echo "workflow-lock: waiting for the machine$3$put_off_note" >&2
    if [[ $1 != "$said" ]]; then
        show_holders machine.lock "held by"
        if [[ -n $next_ticket ]] && { mapfile -t fields <"$next_ticket"; } 2>/dev/null && [[ ${#fields[@]} -ge 6 ]]; then
            echo "  next: ${fields[2]}, session \"${fields[3]}\", pid ${fields[0]}, since ${fields[4]}: ${fields[5]:0:200}" >&2
        fi
    fi
    said=$1 said_place=$2
}

# With the gate held, waits for the runs on the machine to end and sets $drained, or lets go of the gate instead, to
# let the waiting builds start. Call it as a plain command: in a condition bash would ignore its failures.
drained=''
drain() {
    local status again
    drained=1
    record machine.gate
    ! flock -n -x "$machine_fd" || return 0
    next_ticket=''
    say_waiting drain 1 " (1st in line to have it alone); the builds running now end first"
    while ((put_off < drain_most)); do
        status=0
        wait_lock -w "$drain_longest" -x "$machine_fd" || status=$?
        ((status != 0)) || return 0
        # 1 is flock's timeout.
        ((status == 1)) || exit "$status"
        sweep_tickets machine
        # With no build waiting, letting go would only delay this run.
        [[ " ${live_kinds[*]} " == *" build "* ]] || continue
        read_state
        batch_start=0 last_end=$((now - batch_every + drain_again))
        ((last_end >= 1)) || last_end=1
        # Before the gate is free, so that no run sees it free beside the old state.
        write_state
        forget machine.gate
        flock -u "$gate_fd"
        put_off=$((put_off + 1)) said=''
        printf -v again '%(%H:%M)T' "$((EPOCHSECONDS + drain_again / 100))"
        put_off_note="; put off $put_off of $drain_most times to let builds go, trying again from $again"
        echo "workflow-lock: put off $put_off of $drain_most times, as the running builds didn't end in" \
            "$drain_longest s; waiting builds start now, and this run tries again at $again," \
            "or sooner if no build runs or waits" >&2
        drained=''
        return 0
    done
    wait_lock -x "$machine_fd"
}

take_machine() {
    local gate_fd opened
    exec {gate_fd}>>"$dir/machine.gate" {machine_fd}>>"$dir/machine.lock"
    want=machine.lock
    local kind=alone
    [[ $mode != build ]] || kind=build
    # The hub's locks.rs reads it, to list the waiting builds in the order they will start.
    local free=''
    { read -r free <"$dir/machine.free"; } 2>/dev/null || true
    if [[ $free != "$pace_free" ]]; then
        printf '%s\n' "$pace_free" >"$dir/.machine.free.$$"
        mv -f -- "$dir/.machine.free.$$" "$dir/machine.free"
    fi
    take_ticket machine "$kind"
    [[ -z $need_ticket ]] || rm -f -- "$need_ticket"
    need_ticket=''
    while :; do
        machine_state
        if [[ -z $can_go ]]; then
            say_waiting "$reason" "$place" "$detail"
            wait_queue
            continue
        fi
        # A --first build also passes a run that holds the gate until the builds end. Without the gate it leaves
        # machine.state alone.
        if [[ -n $first && $ticket_kind == build ]]; then
            ! flock -n -s "$machine_fd" || break
            wait_queue
            continue
        fi
        if ! flock -n "$gate_fd"; then
            [[ -n $said ]] || say_waiting gate 0 ''
            wait_lock -w 2 "$gate_fd" || continue
        fi
        read_state
        if ((alone_pid != 0)) && [[ ! -d /proc/$alone_pid ]]; then
            last_end=$now alone_pid=0
            write_state
        fi
        machine_state
        if [[ -n $can_go ]]; then
            if [[ $ticket_kind == build ]]; then
                ! flock -n -s "$machine_fd" || break
            else
                # Holding the gate, so that no build starts while the running ones end.
                opened=$open
                drain
                [[ -z $drained ]] || break
                continue
            fi
        fi
        flock -u "$gate_fd"
        wait_queue
    done
    if [[ $ticket_kind == alone ]]; then
        read_state
        [[ -n $opened ]] || batch_start=$now
        last_end=$now alone_pid=$$ alone_mine=1
        write_state
    elif [[ -z $first ]]; then
        read_state
        batch_start=0 last_build=$now
        write_state
    fi
    record machine.lock
    drop_ticket
    drop_waiter
    forget machine.gate
    exec {gate_fd}>&-
}

fds=() entries=$held_entries
take_name() {
    local name=$1 gate_fd lock_fd first_fd alone=''
    want=need-$name.lock
    exec {lock_fd}>>"$dir/need-$name.lock" {first_fd}>>"$dir/need-$name.first"
    # A --quiet or --load run keeps the ticket of its last name until it has one for the machine, so that a batch
    # sees it coming.
    [[ $name != "${wanted[-1]}" || -n $first || ($mode != quiet && $mode != load) ]] || alone=alone
    take_ticket "need-$name" need $alone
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
    if [[ -n $alone ]]; then
        need_ticket=$ticket_file
        ticket_file=''
    else
        drop_ticket
    fi
    drop_waiter
    fds+=("$lock_fd")
    entries+="$$:$ticks:$name "
}

for name in "${wanted[@]}"; do take_name "$name"; done
if [[ -n $mode ]]; then
    take_machine
    fds+=("$machine_fd")
    entries+="$$:$ticks:machine "
fi
[[ -z $waiting_since ]] || echo "workflow-lock: started after waiting $((SECONDS - waiting_since)) s" >&2

# This process's cgroup, as a path below /sys/fs/cgroup.
own_cgroup() {
    local line
    while read -r line; do
        [[ $line != 0::* ]] || echo "${line#0::}"
    done </proc/self/cgroup
}
# The service or scope this process is in. The user's manager itself is nothing to be part of.
own_unit() {
    local part parts unit=''
    IFS=/ read -ra parts <<<"$(own_cgroup)"
    for part in "${parts[@]}"; do
        [[ $part != *.scope && $part != *.service || $part == user@*.service ]] || unit=$part
    done
    printf '%s\n' "$unit"
}

scope='' prefix=() ready_fd=''
if [[ $mode == load ]]; then
    scope=workflow-load-$$-$ticks.scope
elif [[ -n $held_entries ]]; then
    : # The outer run's scope holds this one.
elif [[ -n $systemd_run && -S $runtime/systemd/private ]]; then
    scope=workflow-run-$$-$ticks.scope
elif [[ -n $memory ]]; then
    echo "workflow-lock: no user systemd here, so --memory-limit can't be applied; this run has no memory limit" >&2
fi
if [[ -n $scope ]]; then
    # WORKFLOW_LOCK_MEMORY_MB is for the tests.
    memory_bytes=$((${memory:-$memory_gb} << 30))
    [[ -z ${WORKFLOW_LOCK_MEMORY_MB-} ]] || memory_bytes=$((WORKFLOW_LOCK_MEMORY_MB << 20))
    # A load inside another lock leaves that run's cgroup for a scope of its own, and mustn't get more by it.
    if [[ -n $held_entries ]]; then
        outer=''
        { read -r outer <"/sys/fs/cgroup$(own_cgroup)/memory.max"; } 2>/dev/null || true
        if [[ $outer =~ ^[0-9]+$ ]] && ((outer < memory_bytes)); then
            memory_bytes=$outer
            [[ -z $memory ]] ||
                echo "workflow-lock: inside another lock, whose memory limit holds instead of --memory-limit" >&2
        fi
    fi
    # Without --expand-environment=no a scope's arguments have their $ expanded.
    prefix=("$systemd_run" --user --scope --quiet --expand-environment=no --unit="$scope"
        -p "MemoryMax=$memory_bytes" -p MemorySwapMax=0 -p OOMPolicy=kill)
    unit=$(own_unit)
    # Stopping what the lock runs in, such as the hub's service, has to stop the run too.
    [[ -z $unit ]] || prefix+=(-p "PartOf=${unit//\\/\\\\}")
    [[ $mode != load ]] || prefix+=(-p "RuntimeMaxSec=$load_seconds" -p TimeoutStopSec=5)
    # systemd-run can fail before it runs anything. The line this shell writes says that it got that far.
    exec {ready_fd}<> <(:)
    # shellcheck disable=SC2016
    prefix+=(-- "$BASH" -p -c 'echo >&"$1"; eval "exec $1>&-"; shift; exec "$@"' workflow-lock "$ready_fd"
        "$setpriv_bin" --pdeathsig TERM --)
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
# Nothing is written to this pipe: reading it with a timeout is a sleep that a trap interrupts and that needs no process.
exec {idle_fd}<> <(:)
fds+=("$idle_fd")

started=$SECONDS
# This clock leaves out the time that the machine is suspended, unlike /proc/uptime: a laptop's build goes on at wake-up.
limit_from=$BASH_MONOSECONDS limit_left=$limit_seconds
# For the tests: it stops a run early, and the message keeps the limit the run has.
((limit_left == 0)) || limit_left=${WORKFLOW_LOCK_LIMIT_AFTER:-$limit_left}
# Bash starts background jobs with SIGINT and SIGQUIT ignored and stdin on /dev/null, hence env and <&0.
launch() {
    (
        for fd in "${fds[@]}"; do exec {fd}>&-; done
        export WORKFLOW_LOCKS=${entries% } PATH=$command_path
        # The queue counts a nix build as one build, however many compilers it runs.
        [[ $mode != build ]] || export NIX_CONFIG="cores = $nix_cores"$'\n'"max-jobs = $nix_jobs"${NIX_CONFIG+$'\n'$NIX_CONFIG}
        exec "$env_bin" --default-signal=INT,QUIT "$setpriv_bin" --pdeathsig TERM -- "${prefix[@]}" "$@"
    ) <&0 &
    child=$! phase=running
}
launch "$@"
timed_out='' stop_pids='' pause=20
while :; do
    # Bash loses a child's status for good, and takes the child for running, when a trapped signal ends `wait` in the
    # moment that it collects the child. In a `read` it collects an ended child safely, so `wait` is only for afterwards:
    # it then has the status however often it is interrupted.
    while { read -r stat <"/proc/$child/stat"; } 2>/dev/null; do
        # An ended child that bash didn't collect on its SIGCHLD is collected when bash waits for another.
        [[ ${stat##*) } != Z* ]] || (:)
        if ((limit_left > 0 && BASH_MONOSECONDS - limit_from > limit_left)); then
            if [[ -z $timed_out ]]; then
                timed_out=1
                stop_pids=$(tree_of "$child")
                shown="$limit_seconds s"
                ((limit_seconds % 60 != 0)) || shown="$((limit_seconds / 60)) min"
                echo "workflow-lock: stopped at its limit of $shown, a hang or a run too long to share the lock;" \
                    "one that needs longer takes --limit <minutes>" >&2
                # shellcheck disable=SC2086
                kill -TERM $stop_pids 2>/dev/null || true
                limit_from=$BASH_MONOSECONDS limit_left=5 pause=20
            else
                # shellcheck disable=SC2086
                kill -KILL $stop_pids 2>/dev/null || true
                limit_left=0
            fi
        fi
        printf -v timeout '0.%03d' "$pause"
        read -r -t "$timeout" -u "$idle_fd" || true
        ((pause = pause < 220 ? pause * 9 / 8 : 250))
    done
    signalled=1
    while [[ -n $signalled ]]; do
        signalled='' status=0
        wait "$child" || status=$?
    done
    # A load is never run without its scope, which is what stops it.
    if [[ -n $ready_fd && $mode != load && -z $got_signal$timed_out ]] && ((status > 0 && status <= 128)) &&
        ! read -r -t 0 -u "$ready_fd"; then
        echo "workflow-lock: systemd-run failed; running the command without a memory limit" >&2
        scope='' prefix=() ready_fd=''
        launch "$@"
        continue
    fi
    break
done
if [[ -n $timed_out ]]; then
    # shellcheck disable=SC2086
    kill -KILL $stop_pids 2>/dev/null || true
    status=124
fi

scope_busy() {
    local state
    state=$(systemctl --user show -p ActiveState --value "$scope" 2>/dev/null) || return 1
    [[ $state == active || $state == deactivating ]]
}
# A run stopped at its limit or by a signal leaves nothing in its scope. Past the limit the command has had its SIGTERM;
# after a signal the others get one and a few seconds. The lock is held until they are gone or sent SIGKILL.
stop_scope() {
    local since=$BASH_MONOSECONDS
    if [[ -z $timed_out ]]; then
        got_signal='' child=''
        systemctl --user kill --signal=TERM "$scope" 2>/dev/null || true
        # A second signal ends the wait at once.
        while [[ -z $got_signal ]] && ((BASH_MONOSECONDS - since < 5)) && scope_busy; do
            read -r -t 0.1 -u "$idle_fd" || true
        done
    fi
    systemctl --user kill --signal=KILL "$scope" 2>/dev/null || true
}
# A nested run has no scope of its own, and a run that ends by itself keeps its daemons.
[[ -z $scope || $mode == load || -z $timed_out$got_signal ]] || stop_scope

# Says why a run ended with 137, if its scope was killed for memory. The unit's result can be a moment behind.
report_oom() {
    local try key value result active peak shown
    for ((try = 0; try < 20; try++)); do
        result='' active='' peak=''
        while IFS='=' read -r key value; do
            case $key in
                Result) result=$value ;;
                ActiveState) active=$value ;;
                MemoryPeak) peak=$value ;;
                *) ;;
            esac
        done < <(systemctl --user show -p Result -p ActiveState -p MemoryPeak "$scope" 2>/dev/null)
        [[ $result != oom-kill && ($active == active || $active == deactivating) ]] || break
        sleep 0.05
    done
    [[ $result == oom-kill ]] || return 0
    if [[ $peak =~ ^[0-9]+$ ]] && ((peak < memory_bytes * 99 / 100)); then
        echo "workflow-lock: killed because the machine ran out of memory; the run's peak was $((peak >> 20)) MB" >&2
        return 0
    fi
    shown="$((memory_bytes >> 20)) MB"
    ((memory_bytes % (1 << 30) != 0)) || shown="$((memory_bytes >> 30)) GB"
    echo "workflow-lock: killed at its memory limit of $shown; one that needs more takes --memory-limit <GB>" >&2
}

[[ -z $scope ]] || ((status != 137)) || report_oom
if [[ -n $scope && $mode == load ]]; then
    systemctl --user stop "$scope" 2>/dev/null || true
    if ((SECONDS - started >= load_seconds)); then
        echo "workflow-lock: the load was stopped at its limit of $load_seconds s" >&2
    fi
fi
# A scope that failed stays listed until it is reset. A load's can also fail by its time limit.
if [[ -n $scope ]] && { [[ $mode == load ]] || ((status == 137)); }; then
    systemctl --user reset-failed "$scope" 2>/dev/null || true
fi
end_alone
exit "$status"
