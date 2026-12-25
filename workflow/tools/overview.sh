#!/usr/bin/env bash
# What the machine's orchestrator reads at a check-in: every repo's slots, leads, locks and landings, on one screen.
set -euo pipefail
# The panes are matched on characters outside ASCII.
export LC_ALL=C.UTF-8

usage() {
    cat <<'EOF'
Usage: workflow-overview [--since HH:MM]
       workflow-overview --seen [--since HH:MM]
       workflow-overview --new

  (no option)  print slots, sessions, locks, load, memory, disk, the installed claude tools when they differ from
               origin/main, landings, the notes repo, syncthing and usage
  --seen       the same, after a list of what is new since the last --seen, and record it as seen.
               Only the orchestrator runs this
  --new        print only what is new since the last --seen, and nothing when nothing is; records nothing
  --since      list the landings since this time (default: the last --seen, or an hour ago without one)

New is: another holder or number of slots, or another cap; a session that started, ended, shows a prompt, ended
its turn with a question, or has been idle for 20 minutes; a hung lock holder, a long wait for a lock (as
workflow-checkin has them), 45 minutes in a hand-made flock queue or in a landing; load, CPU pressure, I/O pressure,
memory or disk crossing a limit, either way (I/O pressure at 60% over 5 min; free disk under 250, 150 and 75 GB), and
over 10 GB less disk; syncthing starting or stopping; commits on the notes repo's remote that aren't here, or here
and unpushed for 45 minutes; a weekly limit passing 85, 95 or 100% or resetting; a part that can't be read; and 45
minutes without a --seen. Landings are only listed.
New too: builds that have waited over 5 min while the 1-minute load is under the core count, which lasts while the wait
is over 3 min and the load under 1.25 times the cores; and a quiet or load run that has held builds back over 3 min.
The memory limit is 16% of the machine's memory and the way back 22.4%, each to the nearest GB (10 and 14 GB of 64).
With less than the limit available, the largest process is named, with its folder and Claude session.
New too: /dev/shm holding 4 GB or more, until it is under 3 GB, with the largest file in it.
New too: a system switch to another system, or to the same one while the installed claude tools differ from the claude
repo's origin/main (as last fetched; nothing is fetched). A push that isn't switched to yet isn't news.
What lags in ~/repos/nix/flake.lock is in the view, and goes with that news of a switch: an input that isn't at its
repo's main (the git+file inputs, and the claude repo's origin/main as last fetched), a lock written after the last
switch, and an <input>.service of the user's that runs another commit than the lock's. That commit is the service's
<INPUT>_GIT_COMMIT; one without it, as inference and hearth, gets no line.
New too: a global git user.email ending in .invalid, as a test that wrote the real setting leaves, and its end.

It changes nothing it looks at. The record is in $XDG_RUNTIME_DIR/workflow-overview.
EOF
}

bad_usage() {
    echo "workflow-overview: $* (see --help)" >&2
    exit 2
}

# For the tests: commands to use before the real ones, the clock, /proc, /dev/shm and a part's time limit.
[[ -z ${WORKFLOW_OVERVIEW_BIN-} ]] || PATH=$WORKFLOW_OVERVIEW_BIN:$PATH
now=${WORKFLOW_OVERVIEW_NOW:-$(date +%s)}
proc=${WORKFLOW_OVERVIEW_PROC:-/proc}
shm=${WORKFLOW_OVERVIEW_SHM:-/dev/shm}
# Under the 30 s the hub mod gives the whole run.
part_seconds=${WORKFLOW_OVERVIEW_PART_SECONDS:-20}

longest_silence=45
idle_minutes=20
queue_minutes=45
# A quiet or load run holding builds back this long.
held_back_minutes=3
# Builds waiting beside idle cores: from stuck_minutes under one load per core, until the wait is down to
# stuck_calm_minutes or the load up to stuck_calm_load percent of the cores.
stuck_minutes=5
stuck_calm_minutes=3
stuck_calm_load=125
landing_minutes=45
unpushed_minutes=45
# Of MemTotal, each rounded to the nearest GB.
memory_low_permille=160
memory_calm_permille=224
shm_high_gb=4
shm_calm_gb=3
# These depend on the machine.
disk_fall_gb=10
disk_low_gb=(250 150 75)
disk_calm_gb=(270 180 90)

runtime=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
state=$runtime/workflow-overview
locks=$runtime/workflow-locks
data=${WORKFLOW_ORCHESTRATOR_DIR:-$HOME/.claude/orchestrator}
notes=${WORKFLOW_NOTES_DIR:-$HOME/repos/notes}

# A part prints its lines for the screen and records facts, one per line, tab-separated: type, key, value, the
# words for it when it is new and the words for when it is gone. The types:
#   state   new when the value differs from the seen one, or when the fact is gone
#   alarm   new when it wasn't seen with this value; its end isn't news
#   record  never new; kept for the part's own comparison with the last look
fact() { # <type> <key> <value> [<new>] [<gone>]
    local field out=''
    for field in "$1" "$2" "$3" "${4:--}" "${5:--}"; do out+="${field//[$'\t\n']/ }"$'\t'; done
    printf '%s\n' "${out%$'\t'}" >>"$facts"
}

seen_value() { # <key>
    [[ ! -f $state/$part ]] || awk -F'\t' -v key="$1" '$2 == key { print $3; exit }' "$state/$part"
}

start_ticks() {
    local stat
    { stat=$(<"$proc/$1/stat"); } 2>/dev/null || return 1
    stat=${stat##*) }
    # shellcheck disable=SC2086
    set -- $stat
    echo "${20}"
}

ago() { # <seconds>
    local minutes=$(($1 / 60))
    if ((minutes < 60)); then echo "${minutes}m"; else echo "$((minutes / 60))h$(printf '%02d' $((minutes % 60)))"; fi
}

# A value past its limit stays "over" until it is back at the calmer figure, so hovering around the limit is one crossing.
crossing() { # <key> <value> <limit> <calm> <words> [<more, when over>]; a limit below the calm figure is a lower one
    local over=ok
    if (($3 > $4)); then
        if (($2 >= $3)) || { (($2 >= $4)) && [[ $(seen_value "$1") == over ]]; }; then over=over; fi
    elif (($2 < $3)) || { (($2 < $4)) && [[ $(seen_value "$1") == over ]]; }; then
        over=over
    fi
    if [[ $over == over ]]; then
        fact state "$1" over "$5, past the limit of $3${6-}"
    elif [[ -z $(seen_value "$1") ]]; then
        # So that a key the record doesn't have yet isn't news while it is fine.
        fact record "$1" ok
    else
        fact state "$1" ok "$5, back from past the limit of $3"
    fi
}

part_slots() {
    local json cap taken free repo session count since holders=''
    json=$(workflow-slots status --json)
    read -r cap taken free < <(jq -r '"\(.cap) \(.taken) \(.free)"' <<<"$json")
    echo "slots: $taken of $cap taken, $free free"
    fact state cap "$cap" "slots: the cap is now $cap"
    while IFS=$'\t' read -r repo session count since; do
        repo=${repo##*/}
        holders+=", $repo $count since $(date -d "$since" +%H:%M)"
        fact state "$repo.$session" "$count" "slots: $repo holds $count, $free free" "slots: $repo gave its slots back"
    done < <(jq -r '.holders[] | [.repo, .session, .count, .since] | @tsv' <<<"$json")
    [[ -z $holders ]] || echo "  ${holders#, }"
}

# The question or dialog a pane shows, as `prompt<TAB>text` or `question<TAB>text`.
read_pane() {
    awk -v notice='^● (Agent|Background|Monitor|Task) ' '
        { sub(/[[:space:]]+$/, "") }
        $0 != "" { line[++n] = $0 }
        END {
            # A dialog takes the place of the input box, so the last rule followed by a bare prompt sign means there is none.
            for (i = n; i > 1; i--) if (line[i] ~ /^(❯|>)/ && line[i] !~ /^(❯|>)[[:space:]]*[0-9]+\. / && line[i - 1] ~ /^──/) { box = i - 1; break }
            if (!box) {
                from = n > 25 ? n - 25 : 1
                for (i = from; i <= n; i++) {
                    if (line[i] ~ /(Esc to cancel|Enter to (confirm|select))/ || line[i] ~ /^[[:space:]│]*❯[[:space:]]*[0-9]+\. /) dialog = 1
                    if (line[i] ~ /\?$/) ask = line[i]
                }
                if (dialog) { sub(/^[[:space:]│]+/, "", ask); print "prompt\t" (ask == "" ? "a dialog" : ask) }
                exit
            }
            # The last reply starts at the last bullet that is not a notice about background work, and ends at the line
            # with its time. A line with an ellipsis there is a turn still running.
            for (i = box - 1; i > 0; i--) if (line[i] ~ /^● / && line[i] !~ notice) { start = i; break }
            for (i = start + 1; i < box; i++) if (line[i] ~ /^❯ / || line[i] ~ /^[✻✶✳✢✽·*] .*…/) exit
            for (i = start ? start : 1; i < box; i++) {
                if (line[i] ~ /^[✻✶✳✢✽] / || (i > start && line[i] ~ notice)) break
                if (line[i] ~ /\?[)"”*]*$/) found = line[i]
            }
            if (found != "") { sub(/^[●[:space:]-]+/, "", found); print "question\t" found }
        }'
}

part_leads() {
    local list pid ticks name cwd status waiting changed tmux agent id label shows idle kind text pane
    # `awk 1` ends each file with a newline, so that one cut short costs only itself.
    list=$(awk 1 "$HOME"/.claude/sessions/*.json </dev/null | jq -rR 'fromjson? | objects
        | [.pid, .procStart, .name // "-", .cwd // "-", .status // "-", .waitingFor // "-",
           (.statusUpdatedAt // 0) / 1000, .tmux // "-", .agent // "-"] | map(if . == "" then "-" else . end) | @tsv')
    # The orchestrator's own is always there.
    [[ -n $list ]] || {
        echo "no session records" >&2
        return 1
    }
    echo "sessions:"
    while IFS=$'\t' read -r pid ticks name cwd status waiting changed tmux agent; do
        [[ $pid =~ ^[0-9]+$ && $(start_ticks "$pid") == "$ticks" && $agent != orchestrator ]] || continue
        id=$pid.$ticks
        label="${cwd##*/} (${name:0:40})"
        idle=$((now - ${changed%.*}))
        ((idle >= 0)) || idle=0
        kind='' text=''
        if [[ $tmux == *.%* ]]; then
            if pane=$(tmux capture-pane -p -J -t "%${tmux##*.%}" 2>/dev/null); then
                IFS=$'\t' read -r kind text < <(read_pane <<<"$pane") || true
            else
                kind=unread
            fi
        fi
        case $status in
            idle) shows="idle $(ago "$idle")" ;;
            shell) shows="only background work $(ago "$idle")" ;;
            busy) shows="working $(ago "$idle")" ;;
            waiting) shows="WAITING ($waiting) $(ago "$idle")" ;;
            *) shows="status $status" ;;
        esac
        fact state "$id" running "session started: $label" "session ended: $label"
        if [[ $status == waiting || $kind == prompt ]]; then
            [[ $kind == prompt ]] || text=$waiting
            shows+=", PROMPT: ${text:0:140}"
            fact alarm "prompt.$id" "$text" "prompt: $label shows: ${text:0:200}"
        elif [[ $kind == question ]]; then
            shows+=", ASKS: ${text:0:140}"
            fact alarm "question.$id" "$text" "question: $label asks: ${text:0:200}"
        elif [[ $kind == unread ]]; then
            shows+=", pane can't be read"
            fact alarm "unread.$id" 1 "session: the pane of $label can't be read"
        fi
        if [[ $status == idle ]] && ((idle >= idle_minutes * 60)); then
            fact alarm "idle.$id" "$changed" "idle: $label for $(ago "$idle")"
        fi
        echo "  $label: $shows"
    done <<<"$list"
}

# A lock record's command without the lock's options, the dev shell around it and the shell quoting.
short_command() {
    local command=$1
    while [[ $command == --* ]]; do command=${command#* }; done
    command=${command#nix develop -c }
    command=${command//\\n/ }
    command=${command//\\/}
    printf '%s' "${command:0:80}"
}

part_locks() {
    local file f pid what lines=() queued=() builds=0 alone=0 age line key ticks up
    local oldest_build=0 waiting_builds=0
    local -A alone_age=() alone_run=()
    for file in "$locks"/*.lock.*.holder "$locks"/machine.gate.*.holder "$locks"/*.waiter; do
        { mapfile -t f <"$file"; } 2>/dev/null || continue
        ((${#f[@]} >= 6)) && [[ $(start_ticks "${f[0]}") == "${f[1]}" ]] || continue
        age=$((now - $(stat -c %Y "$file" 2>/dev/null || echo "$now")))
        what=${file##*/}
        what=${what%%.lock*}
        what=${what#need-}
        if [[ $what == machine ]]; then
            case ${f[5]} in
                --quiet\ *) what=quiet ;;
                --load\ *) what=load ;;
                *) what=build ;;
            esac
        fi
        # A run draining the machine has a record at the gate, and one that has the machine may have both.
        if [[ ($file == */machine.gate.* || $what == quiet || $what == load) && $file != *.waiter ]]; then
            if [[ ${f[5]} == --quiet\ * || ${f[5]} == --load\ * ]]; then
                key=${f[0]}.${f[1]}
                ((age <= ${alone_age[$key]:--1})) || alone_age[$key]=$age
                alone_run[$key]="${f[2]/worktree agent-/}: $(short_command "${f[5]}")"
            fi
            [[ $file != */machine.gate.* ]] || continue
        elif [[ $file == *.waiter && $what == build ]]; then
            waiting_builds=$((waiting_builds + 1))
            ((age <= oldest_build)) || oldest_build=$age
        fi
        line="$(printf '%06d' "$age")  $(ago "$age") $what: ${f[2]/worktree agent-/}: $(short_command "${f[5]}")"
        if [[ $file == *.waiter ]]; then
            queued+=("$line")
        else
            lines+=("$line")
            case $what in
                build) builds=$((builds + 1)) ;;
                quiet | load) alone=$((alone + 1)) ;;
            esac
        fi
    done
    echo "locks: $builds builds and $alone quiet or load runs hold the machine, ${#queued[@]} waiting"
    print_oldest "" 8 "${lines[@]}"
    print_oldest "waiting " 4 "${queued[@]}"

    for key in "${!alone_age[@]}"; do
        age=${alone_age[$key]}
        ((age <= oldest_build)) || age=$oldest_build
        ((age <= held_back_minutes * 60)) || fact alarm "held-back.$key" 1 \
            "builds: ${alone_run[$key]} has held $waiting_builds waiting builds back for $(ago "$age")"
    done

    local cores one load
    cores=$(nproc)
    read -r one _ <"$proc/loadavg"
    load=$((10#${one/./}))
    if ((oldest_build > stuck_minutes * 60 && load < cores * 100)) ||
        { [[ $(seen_value stuck-builds) == over ]] &&
            ((oldest_build > stuck_calm_minutes * 60 && load < cores * stuck_calm_load)); }; then
        fact state stuck-builds over \
            "builds: $waiting_builds waiting, the longest $(ago "$oldest_build"), with a load of $one on $cores cores" \
            "builds: none waits long beside idle cores any more"
    fi

    for file in "$locks"/land.*.run; do
        { mapfile -t f <"$file"; } 2>/dev/null || continue
        ((${#f[@]} >= 6)) && [[ $(start_ticks "${f[0]}") == "${f[1]}" ]] || continue
        age=$((now - $(date -d "${f[4]}" +%s)))
        echo "  landing $(ago "$age"): ${f[2]}: ${f[7]-} ${f[8]-}"
        ((age < landing_minutes * 60)) ||
            fact alarm "land.${f[0]}.${f[1]}" 1 "landing: ${f[2]} ${f[7]-} has run for $(ago "$age")"
    done

    # Queues that repos make themselves with `flock <file> <command>`: one without a child process is still waiting.
    # flock on a bare descriptor is a script's own short lock.
    read -r up _ <"$proc/uptime"
    up=${up%.*}
    local -A holds=() waits=() longest=()
    for file in "$proc"/[0-9]*/comm; do
        { read -r what <"$file"; } 2>/dev/null || continue
        [[ $what == flock ]] || continue
        pid=${file%/comm}
        pid=${pid##*/}
        { mapfile -d '' -t f <"$proc/$pid/cmdline"; } 2>/dev/null || continue
        what=''
        for line in "${f[@]:1}"; do
            if [[ $line == */* ]]; then
                what=$line
                break
            fi
        done
        [[ -n $what ]] || continue
        ticks=$(start_ticks "$pid") || continue
        age=$((up - ticks / 100))
        if [[ -n $(cat "$proc/$pid/task/$pid/children" 2>/dev/null) ]]; then
            holds[$what]=$age
        else
            waits[$what]=$((${waits[$what]:-0} + 1))
            ((age <= ${longest[$what]:-0})) || longest[$what]=$age
        fi
    done
    for what in "${!waits[@]}"; do
        line="flock $what: ${waits[$what]} waiting, the longest $(ago "${longest[$what]:-0}")"
        [[ -z ${holds[$what]-} ]] || line+=", held by a run started $(ago "${holds[$what]}") ago"
        echo "  $line"
        ((${longest[$what]:-0} < queue_minutes * 60)) || fact alarm "flock.$what" 1 "queue: $line"
    done

    # From the orchestrator's folder, so that its own agents are checked too.
    [[ ! -d $data ]] || cd "$data"
    if ! what=$(workflow-checkin 2>/dev/null); then
        echo "  long waits and hung runs can't be read (workflow-checkin failed)"
        fact alarm checkin failed "locks: long waits and hung runs can't be read (workflow-checkin failed)"
        return 0
    fi
    while IFS= read -r line; do
        case $line in
            "lock: hung? pid "*)
                key=${line#lock: hung? pid }
                key=hung.${key%% *}
                ;;
            "lock: waited "*)
                key=${line#* min for }
                key=waited.${key%%: *}
                ;;
            "agent: "*)
                [[ $line =~ \((agent-[a-z0-9]+)\)\ ([a-z]+) ]] || continue
                key=${BASH_REMATCH[1]}.${BASH_REMATCH[2]}
                ;;
            *) continue ;;
        esac
        echo "  ${line:0:300}"
        fact alarm "$key" 1 "${line:0:300}"
    done <<<"$what"
}

print_oldest() { # <prefix> <how many> <lines starting with their age in seconds>
    local prefix=$1 most=$2 sorted
    shift 2
    (($# > 0)) || return 0
    mapfile -t sorted < <(printf '%s\n' "$@" | sort -r)
    printf "  $prefix%s\n" "${sorted[@]:0:most}" | sed -E 's/[0-9]{6}  //'
    (($# <= most)) || echo "  $prefix$(($# - most)) more"
}

# The process with the most memory of its own: VmRSS would also count mapped files, which count as available.
largest_process() {
    local kb file pid comm cwd stat ticks name='' line p
    # A process that ends while being read is left out.
    read -r kb file < <({ grep -sHE '^(RssAnon|RssShmem):' "$proc"/[0-9]*/status /dev/null || true; } |
        awk -F: '{ kb[$1] += $3 } END { for (f in kb) if (kb[f] > most) { most = kb[f]; top = f } if (top != "") print most, top }') || return 0
    pid=${file%/status}
    pid=${pid##*/}
    { read -r comm <"$proc/$pid/comm"; } 2>/dev/null || return 0
    line="$comm (pid $pid) with $((kb / 1048576)) GB"
    if cwd=$(readlink "$proc/$pid/cwd" 2>/dev/null); then
        [[ $cwd != "$HOME" && $cwd != "$HOME"/* ]] || cwd="~${cwd#"$HOME"}"
        line+=", in $cwd"
    fi
    p=$pid
    while ((p > 1)); do
        { stat=$(<"$proc/$p/stat"); } 2>/dev/null || break
        # shellcheck disable=SC2086
        set -- ${stat##*) }
        ticks=${20}
        if [[ -f $HOME/.claude/sessions/$p.json ]] &&
            name=$(jq -er --arg ticks "$ticks" 'select(.procStart == $ticks) | .name // ""' \
                "$HOME/.claude/sessions/$p.json" 2>/dev/null); then
            break
        fi
        p=$2
    done
    [[ -z $name ]] || line+=", session \"$name\""
    printf '%s\n' "${line//$'\n'/ }"
}

# By blocks on disk, so that a sparse file counts only what it takes up.
largest_file() { # <folder>
    local blocks path
    # A folder that can't be read or a file that vanishes leaves the others.
    IFS=' ' read -r -d '' blocks path < <(find "$1" -xdev -type f -printf '%b %P\0' 2>/dev/null | sort -z -rn 2>/dev/null) || return 0
    printf '%s with %s GB' "${path//[$'\t\n']/ }" $((blocks / 2097152))
}

part_machine() {
    local cores one five fifteen cpu10 cpu300 io10 io300 total available free before largest='' more=''
    local memory_low_gb memory_calm_gb used shm_gb='' file='' shm_more=''
    cores=$(nproc)
    read -r one five fifteen _ <"$proc/loadavg"
    read -r cpu10 cpu300 < <(sed -nE 's/^some avg10=([0-9]+).* avg300=([0-9]+).*/\1 \2/p' "$proc/pressure/cpu")
    read -r io10 io300 < <(sed -nE 's/^some avg10=([0-9]+).* avg300=([0-9]+).*/\1 \2/p' "$proc/pressure/io")
    read -r total available < <(awk '$1 == "MemTotal:" { total = $2 } $1 == "MemAvailable:" { available = int($2 / 1048576) }
        END { print total, available }' "$proc/meminfo")
    # The disk of the repos; /home, / and /nix can be one.
    free=$(df -BG --output=avail "$HOME" | tail -1 | tr -dc '0-9')
    [[ -n $cpu300 && -n $io300 && -n $available && -n $free ]]
    memory_low_gb=$(((total * memory_low_permille + 524288000) / 1048576000))
    memory_calm_gb=$(((total * memory_calm_permille + 524288000) / 1048576000))
    if [[ -d $shm ]]; then
        used=$(df -Bk --output=used "$shm" | tail -1 | tr -dc '0-9')
        [[ -n $used ]]
        shm_gb=$((used / 1048576))
        if ((shm_gb >= shm_high_gb)); then
            file=$(largest_file "$shm")
            [[ -z $file ]] || shm_more="; the largest file is $file"
        fi
    fi
    if ((available < memory_low_gb)); then
        largest=$(largest_process) || largest=''
        [[ -z $largest ]] || more="; the largest process is $largest"
    fi
    echo "machine: load $one $five $fifteen on $cores cores, CPU pressure $cpu10% now, $cpu300% over 5 min, I/O pressure $io10% now, $io300% over 5 min, $available GB memory available, $free GB disk free"
    if [[ -n $shm_gb ]] && ((shm_gb >= shm_high_gb)); then
        echo "  /dev/shm: $shm_gb GB used${file:+, the largest file $file}"
    fi
    [[ -z $largest ]] || echo "  largest process: $largest"
    crossing load "${five%.*}" $((cores * 6)) $((cores * 4)) "load: $five over 5 min"
    crossing pressure "$cpu300" 80 60 "load: CPU pressure $cpu300% over 5 min"
    crossing io "$io300" 60 45 "load: I/O pressure $io300% over 5 min"
    crossing memory "$available" "$memory_low_gb" "$memory_calm_gb" "memory: $available GB available" "$more"
    [[ -z $shm_gb ]] ||
        crossing shm "$shm_gb" "$shm_high_gb" "$shm_calm_gb" "/dev/shm: $shm_gb GB used" "$shm_more"
    crossing disk-early "$free" "${disk_low_gb[0]}" "${disk_calm_gb[0]}" "disk: $free GB free"
    crossing disk "$free" "${disk_low_gb[1]}" "${disk_calm_gb[1]}" "disk: $free GB free"
    crossing disk-low "$free" "${disk_low_gb[2]}" "${disk_calm_gb[2]}" "disk: $free GB free"
    before=$(seen_value disk-free)
    fact record disk-free "$free"
    if [[ -n $before ]] && ((before - free > disk_fall_gb)); then
        fact alarm disk-fall "$now" "disk: $free GB free, $((before - free)) less than at the last look"
    fi
}

# How the installed claude tools differ from the pushed ones; nothing when they don't or there's nothing to compare.
installed_words() {
    local repo=${WORKFLOW_REPOS_DIR:-$HOME/repos}/claude installed=${WORKFLOW_OVERVIEW_INSTALLED-} pushed commit count words
    [[ -n $installed ]] || return 0
    pushed=$(git -C "$repo" rev-parse -q --verify refs/remotes/origin/main 2>/dev/null) || return 0
    [[ $installed != "$pushed" ]] || return 0
    words="installed: the claude tools are from"
    if [[ $installed == none ]]; then
        words+=" a tree without a commit, origin/main is at ${pushed:0:7}"
    else
        commit=${installed%-dirty}
        words+=" ${commit:0:7}"
        [[ $installed == "$commit" ]] || words+=" with uncommitted changes"
        words+=", origin/main is at ${pushed:0:7}"
        if git -C "$repo" merge-base --is-ancestor "$commit" "$pushed" 2>/dev/null; then
            count=$(git -C "$repo" rev-list --count "$commit..$pushed")
            ((count == 0)) || words+=", $count commits newer"
        fi
    fi
    echo "$words"
}

# The user's own inputs in the nix repo's lock, tab-separated: name, repo, wanted ref, words for that ref, locked commit.
own_inputs() { # <flake.lock>
    local claude=${WORKFLOW_REPOS_DIR:-$HOME/repos}/claude origin list name type from branch commit
    origin=$(git -C "$claude" remote get-url origin 2>/dev/null) || origin=''
    origin=${origin%.git}
    list=$(jq -r '.nodes as $nodes | $nodes[.root].inputs | to_entries[] | select(.value | type == "string")
        | .key as $name | $nodes[.value] | .original as $from
        | select($from.type == "github" or ($from.type == "git" and ($from.url | startswith("file://"))))
        | [$name, $from.type, (if $from.type == "git" then $from.url[7:] else "\($from.owner)/\($from.repo)" end),
            ($from.ref // "main" | ltrimstr("refs/heads/")), .locked.rev // "-"] | @tsv' "$1") || return 1
    while IFS=$'\t' read -r name type from branch commit; do
        if [[ $type == git ]]; then
            printf '%s\t' "$name" "$from" "refs/heads/$branch" "its $branch"
        elif [[ $origin == *[:/]"$from" ]]; then
            printf '%s\t' "$name" "$claude" "refs/remotes/origin/$branch" "its origin/$branch"
        else
            continue
        fi
        echo "$commit"
    done <<<"$list"
}

# Which commit <input>.service's process says it is; nothing when it doesn't run or doesn't say.
running_commit() { # <input>
    local pid name=${1^^}
    name=${name//[^A-Z0-9]/_}_GIT_COMMIT
    pid=$(systemctl --user show "$1.service" --property=MainPID --value 2>/dev/null) || return 0
    [[ $pid =~ ^[1-9][0-9]*$ ]] || return 0
    { sed -zn "s/^$name=//p" "$proc/$pid/environ" | tr '\0' '\n' | head -1; } 2>/dev/null || true
}

# What a switch would leave behind, and what the last one did; nothing without a lock.
lock_lines() { # <system link>
    local lock=${WORKFLOW_REPOS_DIR:-$HOME/repos}/nix/flake.lock inputs name repo ref words commit wanted
    local written switched running line count
    [[ -e $lock ]] || return 0
    if ! inputs=$(own_inputs "$lock" 2>/dev/null); then
        echo "flake.lock: can't be read"
        return 0
    fi
    if [[ -L $1 ]]; then
        written=$(stat -c %Y "$lock")
        switched=$(stat -c %Y "$1")
        ((written <= switched)) || echo "flake.lock: written $(date -d "@$written" '+%m-%d %H:%M'), after the last switch at $(date -d "@$switched" '+%m-%d %H:%M')"
    fi
    while IFS=$'\t' read -r name repo ref words commit; do
        [[ -n $name ]] || continue
        if ! wanted=$(git -C "$repo" rev-parse -q --verify "$ref" 2>/dev/null) || [[ $commit == - ]]; then
            echo "flake.lock: $name can't be compared with $words"
        elif [[ $commit != "$wanted" ]]; then
            line="flake.lock: $name is at ${commit:0:7}, $words is at ${wanted:0:7}"
            if git -C "$repo" merge-base --is-ancestor "$commit" "$wanted" 2>/dev/null; then
                count=$(git -C "$repo" rev-list --count "$commit..$wanted")
                line+=", $count commits newer"
            fi
            echo "$line"
        fi
        running=$(running_commit "$name")
        [[ -z $running || $running == "$commit" ]] || echo "running: $name is at ${running:0:7}, flake.lock names ${commit:0:7}"
    done <<<"$inputs"
}

part_system() {
    local link=${WORKFLOW_OVERVIEW_SYSTEM:-/run/current-system} words lines target mtime was_target was_mtime at email
    words=$(installed_words)
    lines=$(lock_lines "$link")
    words+=${lines:+${words:+$'\n'}$lines}
    [[ -z $words ]] || echo "$words"
    # For the news of a switch, on one line and without what couldn't be compared.
    words=$(sed "/can't be /d" <<<"$words")
    words=${words//$'\n'/; }
    email=$(git config --global --get user.email) || email=''
    if [[ ${email,,} == *.invalid ]]; then
        echo "git: the global user.email is $email, a test's"
        fact state git-email "$email" "git: the global user.email is $email, a test's" \
            "git: the global user.email is no longer a test's"
    fi
    [[ -L $link ]] || return 0
    target=$(readlink "$link")
    # The link's own: a switch to the same system writes it again.
    mtime=$(stat -c %Y "$link")
    was_target=$(seen_value target)
    was_mtime=$(seen_value mtime)
    fact record target "$target"
    fact record mtime "$mtime"
    [[ -n $was_target ]] || return 0
    at=$(date -d "@$mtime" +%H:%M)
    if [[ $target != "$was_target" ]]; then
        fact alarm switch "$now" "system: switched at $at (${target##*/})${words:+; $words}"
    elif [[ $mtime != "$was_mtime" && -n $words ]]; then
        fact alarm switch "$now" "system: switched at $at to the same system; $words"
    fi
}

part_landings() {
    local list repo state_word lines subjects count any=''
    list=$(workflow-projects)
    echo "landings since $(date -d "@$since" +%H:%M):"
    while read -r state_word repo _; do
        [[ $state_word != gone && -n $repo ]] || continue
        if ! lines=$(git -C "$repo" log -g --since="$(date -d "@$since" '+%F %T')" --date=format:%H:%M \
            --format='%gd %h %<(70,trunc)%s' main -- 2>/dev/null); then
            echo "  ${repo##*/}: main can't be read"
            continue
        fi
        [[ -n $lines ]] || continue
        any=1
        count=$(wc -l <<<"$lines")
        subjects=$(head -2 <<<"$lines" | sed -E 's/^main@\{([^}]*)\}/\1/; s/ +$//' | paste -sd ';' | sed 's/;/; /g')
        echo "  ${repo##*/} $count: $subjects"
    done <<<"$list"
    [[ -n $any ]] || echo "  none"
}

part_services() {
    local scope active args
    for scope in system user; do
        args=()
        [[ $scope == system ]] || args=(--user)
        active=$(systemctl "${args[@]}" is-active syncthing 2>/dev/null) || true
        [[ -n $active ]] || active="can't be read"
        echo "syncthing ($scope): $active"
        fact state "syncthing.$scope" "$active" "syncthing: the $scope service is now $active"
    done
}

part_notes() {
    local ahead remote line oldest uncommitted
    ahead=$(git -C "$notes" rev-list --count origin/main..main)
    uncommitted=$(git --no-optional-locks -C "$notes" status --porcelain | wc -l)
    line="notes: $ahead commits not pushed, $uncommitted files uncommitted"
    if ((ahead > 0)); then
        # In two steps: with `head`, a long list would end git by SIGPIPE.
        oldest=$(git -C "$notes" log --reverse --format='%ct %H' origin/main..main)
        oldest=${oldest%%$'\n'*}
        line+=", the oldest $(ago $((now - ${oldest% *})))"
        ((now - ${oldest% *} < unpushed_minutes * 60)) ||
            fact alarm unpushed "${oldest#* }" "notes: $ahead commits not pushed, the oldest $(ago $((now - ${oldest% *}))) old; run workflow-notes sync"
    fi
    if ! remote=$(GIT_TERMINAL_PROMPT=0 GIT_SSH_COMMAND="ssh -o BatchMode=yes -o ConnectTimeout=5" \
        timeout 8 git -C "$notes" ls-remote origin refs/heads/main 2>/dev/null); then
        line+=", the remote can't be reached"
        fact alarm remote unreachable "notes: the remote can't be reached"
    elif remote=${remote%%$'\t'*} && [[ -n $remote ]] && ! git -C "$notes" merge-base --is-ancestor "$remote" main 2>/dev/null; then
        line+=", the remote has commits that aren't here"
        fact alarm incoming "$remote" "notes: the remote has commits that aren't here; run workflow-notes sync"
    fi
    echo "$line"
}

part_usage() {
    local file=${XDG_STATE_HOME:-$HOME/.local/state}/claude-usage/state.json fetched kind label percent pace resets group band
    local shown=()
    fetched=$(jq -r '.snapshot.fetched_at | sub("\\.[0-9]+"; "") | fromdateiso8601' "$file")
    while IFS=$'\t' read -r kind group label percent pace resets; do
        shown+=("$label $percent%$([[ $pace == - ]] || echo ", $pace% an hour")")
        [[ $group == weekly ]] || continue
        band=0
        for limit in 85 95 100; do ((percent < limit)) || band=$limit; done
        fact state "$kind" "$band" "usage: $label at $percent%"
        [[ $resets == - ]] || fact state "$kind.resets" "$resets" "usage: $label has a new reset time, now at $percent%"
    done < <(jq -r '.forecasts as $f | .snapshot.limits[]
        | (if .model then "\(.kind):\(.model)" else .kind end) as $key
        | [$key, .group // "-", .label, (.percent | floor), ($f[$key].pace_per_hour? // null | if . then . * 10 | round / 10 else "-" end),
           (.resets_at // null | if . then sub("\\.[0-9]+"; "") | sub("\\+00:00$"; "Z") | fromdateiso8601 / 3600 | round else "-" end)] | @tsv' "$file")
    ((${#shown[@]} > 0))
    printf -v line '%s; ' "${shown[@]}"
    line="usage: ${line%; }"
    if ((now - fetched >= 1800)); then
        line+=" (read $(ago $((now - fetched))) ago)"
        fact alarm stale 1 "usage: the daemon's last reading is $(ago $((now - fetched))) old"
    fi
    echo "$line"
}

parts=(machine system slots leads locks landings notes services usage)

# How a part is run: this script again, so that `timeout` can end it with everything it started.
if [[ ${1-} == --part ]]; then
    part=$2 facts=$3 since=$4
    shopt -s inherit_errexit nullglob
    "part_$part"
    exit
fi

mode=all since=''
while (($# > 0)); do
    case $1 in
        --new | --seen)
            [[ $mode == all ]] || bad_usage "--new and --seen are given once, and not together"
            mode=${1#--}
            ;;
        --since)
            [[ ${2-} =~ ^([01]?[0-9]|2[0-3]):[0-5][0-9]$ ]] || bad_usage "--since takes a time, HH:MM"
            since=$(date -d "$(date -d "@$now" +%F) $2" +%s)
            # A time later than now is yesterday's.
            ((since <= now)) || since=$((since - 86400))
            shift
            ;;
        --help | -h)
            usage
            exit 0
            ;;
        *) bad_usage "unknown argument $1" ;;
    esac
    shift
done
[[ $mode != new || -z $since ]] || bad_usage "--new takes no --since"

looked=''
if [[ -f $state/looked ]]; then looked=$(<"$state/looked"); fi
[[ $looked =~ ^[0-9]+$ ]] || looked=''
since=${since:-${looked:-$((now - 3600))}}
# Landings aren't news, so --new has no use for them.
if [[ $mode == new ]]; then parts=(machine system slots leads locks notes services usage); fi

work=$(mktemp -d)
trap 'rm -rf -- "${work:?}"' EXIT
declare -A pid_of=() failed=()
for part in "${parts[@]}"; do
    : >"$work/$part.facts"
    timeout -k 1 "$part_seconds" "$BASH" "${BASH_SOURCE[0]}" --part "$part" "$work/$part.facts" "$since" \
        >"$work/$part.view" 2>"$work/$part.err" </dev/null &
    pid_of[$part]=$!
done
for part in "${parts[@]}"; do
    wait "${pid_of[$part]}" || failed[$part]=1
done

news=()
if [[ -z $looked ]]; then
    news+=("no last look is recorded, so everything counts as new")
else
    ((now - looked < longest_silence * 60)) || news+=("the last look was $(ago $((now - looked))) ago")
    for part in "${parts[@]}"; do
        if [[ -n ${failed[$part]-} ]]; then
            [[ -e $state/$part.failed ]] || news+=("$part: can't be read")
            continue
        fi
        # A part that couldn't be read at the last look and has no older record.
        [[ -e $state/$part ]] || : >"$work/none"
        seen=$state/$part
        [[ -e $seen ]] || seen=$work/none
        mapfile -t -O "${#news[@]}" news < <(awk -F'\t' '
            FILENAME == ARGV[1] { type[$2] = $1; was[$2] = $3; gone[$2] = $5; order[++n] = $2; next }
            { here[$2] = 1 }
            $1 != "record" && !($2 in was && was[$2] == $3) { print $4 }
            END { for (i = 1; i <= n; i++) if (type[order[i]] == "state" && !(order[i] in here) && gone[order[i]] != "-") print gone[order[i]] }
        ' "$seen" "$work/$part.facts")
    done
fi

if [[ $mode == new ]]; then
    ((${#news[@]} == 0)) || printf '%s\n' "${news[@]}"
    exit 0
fi
if [[ $mode == seen ]]; then
    if ((${#news[@]} > 0)); then
        echo "new${looked:+ since $(date -d "@$looked" +%H:%M)}:"
        printf '  %s\n' "${news[@]}"
    else
        echo "nothing new since $(date -d "@$looked" +%H:%M)"
    fi
    echo
fi
for part in "${parts[@]}"; do
    cat -- "$work/$part.view"
    [[ -z ${failed[$part]-} ]] || echo "$part: can't be read: $(tail -n 1 "$work/$part.err" | cut -c1-160)"
done
if [[ $mode == seen ]]; then
    mkdir -p "$state"
    for part in "${parts[@]}"; do
        if [[ -n ${failed[$part]-} ]]; then
            : >"$state/$part.failed"
        else
            rm -f -- "$state/$part.failed"
            cp -- "$work/$part.facts" "$state/.$part.$$"
            mv -f -- "$state/.$part.$$" "$state/$part"
        fi
    done
    echo "$now" >"$state/looked"
fi
