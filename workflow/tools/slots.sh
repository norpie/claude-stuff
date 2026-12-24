#!/usr/bin/env bash
# Counts the worker slots that leads in different repos share, so that the machine runs only so many workers.
# The design and the reasons are in plans/orchestrator.md of the claude repo.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: workflow-slots take N [--wait]
       workflow-slots release [N]
       workflow-slots status [--json]

  take N [--wait]  record up to N slots (1 to 999) for this repo and session, on top of those it holds; prints
                   "took <got> of N; now holds <total>", the total being this session's in this repo.
                   --wait waits up to 5 minutes (WORKFLOW_SLOTS_WAIT_SECONDS) for all N before taking what is free
  release [N]      give back N slots, or all of them; prints how many are still held
  status [--json]  the cap, how many are taken and by whom

The cap is `cap = N` in ~/.claude/workflow/slots.toml (8 when the file is missing). Taking over the cap records
nothing and is logged to ~/.local/state/workflow-hooks/slots.jsonl; nothing refuses work.
EOF
}

die() {
    echo "workflow-slots: $*" >&2
    exit 2
}

bad_usage() {
    echo "workflow-slots: $* (see --help)" >&2
    exit 2
}

start_ticks() {
    local stat
    { stat=$(<"/proc/$1/stat"); } 2>/dev/null || return 1
    stat=${stat##*) }
    # shellcheck disable=SC2086
    set -- $stat
    echo "${20}"
}

read_cap() {
    local file=${WORKFLOW_SLOTS_SETTINGS:-$HOME/.claude/workflow/slots.toml} line
    cap=8
    [[ -e $file ]] || return 0
    while IFS= read -r line || [[ -n $line ]]; do
        line=${line%%#*}
        if [[ $line =~ ^[[:space:]]*cap[[:space:]]*=[[:space:]]*([0-9]{1,3})[[:space:]]*$ ]]; then
            cap=$((10#${BASH_REMATCH[1]}))
            return 0
        fi
    done <"$file" 2>/dev/null || true
    echo "workflow-slots: $file has no valid \"cap = N\"; using 8" >&2
}

runtime=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
[[ -d $runtime ]] || die "no runtime directory ($runtime)"
dir=$runtime/workflow-slots

# The caller. CLAUDE_PID is the Claude Code process, which a subagent's shell shares with its lead.
owner=$PPID
if [[ -n ${CLAUDE_PID-} && $CLAUDE_PID =~ ^[0-9]+$ ]] && start_ticks "$CLAUDE_PID" >/dev/null; then
    owner=$CLAUDE_PID
fi
session=${CLAUDE_CODE_SESSION_ID:-pid-$owner}
if common=$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null); then
    repo=${common%/.git}
else
    repo=$PWD
fi
# A project's folder in the notes repo (the one with a STATUS.md) has the path its code repo has under ~/repos.
notes=$(realpath -m -- "${WORKFLOW_NOTES_DIR:-$HOME/repos/notes}")
if [[ $repo == "$notes" ]]; then
    at=$(realpath -- "$PWD")
    while [[ $at == "$notes"/* && ! -e $at/STATUS.md ]]; do at=${at%/*}; done
    [[ $at != "$notes"/* ]] || repo=$(realpath -m -- "${WORKFLOW_REPOS_DIR:-$HOME/repos}")/${at#"$notes"/}
fi
holder_key() { # <repo>
    printf '%s\n%s' "$1" "$session" | sha256sum | cut -c1-16
}
key=$(holder_key "$repo")
mine=$dir/$key.holder
# Slots this session took from its notes folder before that counted as the code repo.
in_notes=$dir/$(holder_key "$notes").holder

lock_table() {
    mkdir -p "$dir"
    exec 8>>"$dir/table.lock"
    flock 8
}
unlock_table() {
    flock -u 8
}

# Reads the table into parallel arrays, deleting the holders whose owner is gone. Run with the table locked.
files=() pids=() repos=() sessions=() counts=() sinces=()
taken=0
load_table() {
    local file f
    files=() pids=() repos=() sessions=() counts=() sinces=()
    taken=0
    for file in "$dir"/*.holder; do
        { mapfile -t f <"$file"; } 2>/dev/null || continue
        if [[ ${#f[@]} -lt 6 || ! ${f[4]} =~ ^[0-9]+$ ]]; then
            rm -f -- "$file"
            continue
        fi
        if [[ $(start_ticks "${f[0]}" 2>/dev/null) != "${f[1]}" ]]; then
            rm -f -- "$file"
            continue
        fi
        files+=("$file") pids+=("${f[0]}") repos+=("${f[2]}") sessions+=("${f[3]}") counts+=("${f[4]}")
        sinces+=("${f[5]}")
        taken=$((taken + f[4]))
    done
}

# The caller's slots in the loaded table: sets my_count and my_since.
find_mine() {
    local i
    my_count=0 my_since=''
    for i in "${!files[@]}"; do
        if [[ ${files[i]} == "$mine" || ${files[i]} == "$in_notes" ]]; then
            my_count=$((my_count + counts[i]))
            [[ -n $my_since && $my_since < ${sinces[i]} ]] || my_since=${sinces[i]}
        fi
    done
}

write_mine() { # <count> <since>
    local ticks
    ticks=$(start_ticks "$owner")
    printf '%s\n' "$owner" "$ticks" "$repo" "$session" "$1" "$2" >"$dir/.$key.$$"
    mv -f -- "$dir/.$key.$$" "$mine"
    [[ $in_notes == "$mine" ]] || rm -f -- "$in_notes"
}

log_short() { # <asked> <got>
    local log=${XDG_STATE_HOME:-$HOME/.local/state}/workflow-hooks/slots.jsonl
    {
        mkdir -p "${log%/*}"
        jq -nc --arg time "$(date -u +%FT%TZ)" --arg repo "$repo" --arg session "$session" \
            --argjson asked "$1" --argjson got "$2" \
            '{time: $time, repo: $repo, session: $session, asked: $asked, got: $got}' >>"$log"
    } 2>/dev/null || true
}

# Takes what is free, up to $1. Run with the table locked and loaded.
do_take() {
    local asked=$1 free got
    free=$((cap - taken))
    ((free >= 0)) || free=0
    got=$((asked < free ? asked : free))
    find_mine
    if ((got > 0)); then
        write_mine $((my_count + got)) "${my_since:-$(date -u +%FT%TZ)}"
    fi
    ((got >= asked)) || log_short "$asked" "$got"
    echo "took $got of $asked; now holds $((my_count + got))"
}

cmd_take() {
    local n='' wait='' arg
    for arg in "$@"; do
        case $arg in
            --wait) wait=1 ;;
            *)
                [[ -z $n && $arg =~ ^[1-9][0-9]{0,2}$ ]] || bad_usage "take takes a number from 1 to 999 and --wait"
                n=$arg
                ;;
        esac
    done
    [[ -n $n ]] || bad_usage "take takes a number from 1 to 999"
    local limit=${WORKFLOW_SLOTS_WAIT_SECONDS:-300} told='' start=$SECONDS
    [[ $limit =~ ^[0-9]+$ ]] || die "WORKFLOW_SLOTS_WAIT_SECONDS must be a number"
    read_cap
    while :; do
        lock_table
        load_table
        if [[ -z $wait ]] || ((cap - taken >= n)) || ((SECONDS - start >= limit)); then
            do_take "$n"
            return 0
        fi
        if [[ -z $told ]]; then
            echo "workflow-slots: waiting for $n slots ($((cap - taken > 0 ? cap - taken : 0)) free)" >&2
            told=1
        fi
        unlock_table
        sleep 1
    done
}

cmd_release() {
    local n=''
    if [[ $# -gt 0 ]]; then
        [[ $# -eq 1 && $1 =~ ^[1-9][0-9]{0,2}$ ]] || bad_usage "release takes a number from 1 to 999"
        n=$1
    fi
    lock_table
    load_table
    find_mine
    if ((my_count > 0)); then
        if [[ -z $n ]] || ((n >= my_count)); then
            rm -f -- "$mine" "$in_notes"
            my_count=0
        else
            my_count=$((my_count - n))
            write_mine "$my_count" "$my_since"
        fi
    fi
    echo "$my_count"
}

cmd_status() {
    local json=''
    case $# in
        0) ;;
        1) [[ $1 == --json ]] || bad_usage "status takes --json"; json=1 ;;
        *) bad_usage "status takes --json" ;;
    esac
    read_cap
    lock_table
    load_table
    local free=$((cap - taken)) i order=()
    ((free >= 0)) || free=0
    mapfile -t order < <(
        for i in "${!files[@]}"; do printf '%s\t%s\n' "${sinces[i]}" "$i"; done | LC_ALL=C sort | cut -f2
    )
    if [[ -n $json ]]; then
        for i in "${order[@]}"; do
            jq -nc --arg repo "${repos[i]}" --arg session "${sessions[i]}" --argjson count "${counts[i]}" \
                --arg since "${sinces[i]}" --argjson pid "${pids[i]}" \
                '{repo: $repo, session: $session, count: $count, since: $since, pid: $pid}'
        done | jq -sc --argjson cap "$cap" --argjson taken "$taken" --argjson free "$free" \
            '{cap: $cap, taken: $taken, free: $free, holders: .}'
    else
        echo "cap $cap, taken $taken, free $free"
        for i in "${order[@]}"; do
            echo "  $(basename "${repos[i]}"), session ${sessions[i]}, ${counts[i]} since ${sinces[i]} (pid ${pids[i]})"
        done
    fi
}

[[ $# -gt 0 ]] || bad_usage "no command given"
cmd=$1
shift
case $cmd in
    take) cmd_take "$@" ;;
    release) cmd_release "$@" ;;
    status) cmd_status "$@" ;;
    --help | -h)
        usage
        ;;
    *) bad_usage "unknown command $cmd" ;;
esac
