#!/usr/bin/env bash
# The lead's check-in: prints a few lines about what needs a look, and nothing when all is well.
#
#   workflow-checkin    (from anywhere in the repo or one of its worktrees; elsewhere, only the machine-wide checks)
#
# Checks: files two worktrees both changed; low free disk; agents started from this repo's sessions in the last
# day that may be stuck (working with no transcript write for 20 minutes), waiting on their own background work
# past 45 minutes, or stopped 10 minutes with their branch not in main; `workflow-lock` holds, in any repo, past
# 10 minutes (15 for `--build`), runs waiting for a lock 10 minutes or more (30 for a `--quiet` or `--load` run
# waiting for the machine), and machine or `--first` holds whose
# processes have used no CPU for 10 minutes (its CPU readings are kept in $XDG_RUNTIME_DIR/workflow-checkin);
# `workflow-slots` held by this repo while none of its agents run, and the machine at its slot cap; in a repo whose
# notes are in the notes repo, files there left uncommitted and not written for 30 minutes (deleted ones at once); and,
# only when something can be cleared, which worktrees and `worktree-*` branches are already in main. Branches named
# in .claude/parked-branches.txt (one per line, `#` comments) are skipped. It only reports; the one file it writes
# is that CPU state.
set -euo pipefail
# Outside a repo (the orchestrator's data directory) the folder stands in for it, so the machine-wide checks still run.
if common=$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null); then
    main=$(dirname -- "$common")
else
    main=$PWD
fi
out=()
say() { out+=("$*"); }

projects="$HOME/.claude/projects/${main//[^a-zA-Z0-9]/-}"
tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT
wts=()
# A coder builds its worker's steps on a branch the worker fast-forwards to, so the two share files by design. Both
# count as the worker's: a file is flagged when worktrees of two different families changed it.
for wt in "$main"/.claude/worktrees/*/; do
    [[ -d $wt ]] || continue
    wt=${wt%/}
    wts+=("$wt")
    name=$(basename -- "$wt")
    family=$name
    for meta in "$projects"/*/subagents/"$name".meta.json; do
        parent=$(jq -r '.parentAgentId // empty' "$meta" 2>/dev/null || true)
        [[ -z $parent ]] || family=agent-$parent
    done
    {
        git -C "$wt" diff --name-only main...HEAD 2>/dev/null || true
        git -C "$wt" diff --name-only HEAD 2>/dev/null || true
        git -C "$wt" ls-files -o --exclude-standard 2>/dev/null || true
    } | sort -u | sed "s|\$|\t$name\t$family|" >>"$tmp"
done
shared=$(awk -F'\t' '{ w[$1] = w[$1] " " $2; if (!seen[$1, $3]++) n[$1]++ } END { for (f in n) if (n[f] > 1) print f ":" w[f] }' "$tmp" | sort)
if [[ -n $shared ]]; then
    while IFS= read -r l; do say "shared file: $l"; done <<<"$shared"
fi

in_main() {
    git -C "$main" merge-base --is-ancestor "$1" main 2>/dev/null && return 0
    [[ -z $(git -C "$main" cherry main "$1" 2>/dev/null | grep '^+' || true) ]]
}
declare -A parked=()
while IFS= read -r br; do
    br=${br%%#*}
    br=${br//[[:space:]]/}
    [[ -n $br ]] && parked[$br]=1
done < <(cat -- "$main/.claude/parked-branches.txt" 2>/dev/null || true)

pending_in() { # <transcript>; prints the tasks it started that have no final status
    # A notice written while the disk was full can lose its origin to a line cut short; the copy of it the agent was sent
    # (an api-request-blob) or the raw text of the damaged line still shows the task ended. A damaged line can run on
    # into the next entry, so only its text before any tool call or result counts.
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
        | $started - $stopped - $ended | unique | join(" ")' "$1" 2>/dev/null || true
}

# As `agent_children` in land.sh.
agent_children() { # <transcript>
    jq -nRr '
        def text: if type == "array" then .[] | .text? else . end | strings;
        def notices(start): scan(start + "([a-z0-9]+)</task-id>(?:(?!<task-id>)[\\s\\S]){0,600}?<status>(completed|failed|killed|stopped)")
            | {id: .[0], to: .[1]};
        def sent: notices("<task-notification>(?:\\s|\\\\n)*<task-id>");
        [inputs as $line | [$line | fromjson?]
            | if . == [] then $line | split("\"type\":\"tool_(?:use|result)\""; null)[0] | sent
              else .[0] | objects
                | (select(.type == "user") | .toolUseResult | objects
                        | (select(.isAsync == true) | .agentId | strings | {id: ., to: "started"}),
                            (.revivedAgentId | strings | {id: ., to: "revived"}),
                            (.task_id | strings | {id: ., to: "TaskStop"})),
                    (., (.attachment | objects) | select(.origin.kind? == "task-notification")
                        | (.message.content?, .prompt?) | text | notices("<task-id>")),
                    (select(.type == "api-request-blob" and .message.role? == "user") | .message.content | text | sent)
              end] as $events
        | (reduce $events[] as $e ({}; .[$e.id] = $e.to)) as $last
        | [$events[] | select(.to == "started") | .id] | unique[]
        | select($last[.] | IN("TaskStop", "failed", "killed", "stopped") | not)' "$1" 2>/dev/null || true
}

# The agents it started that work or wait by their own transcripts, as `agent_busy` in land.sh judges them.
busy_children() { # <transcript> [ids already looked at]
    local child log state busy='' seen=" ${2-} "
    for child in $(agent_children "$1"); do
        [[ $seen != *" $child "* ]] || continue
        seen+="$child "
        log=$(find "$projects" -path "*/subagents/agent-$child.jsonl" -printf '%T@ %p\n' 2>/dev/null |
            sort -rn | sed -n '1s/^[^ ]* //p')
        [[ -n $log ]] || continue
        state=$(jq -nRr '
            [inputs] | (first(reverse[] | (fromjson? | objects) // null
                    | select(.type != "attachment" or .attachment.type != "prompt_snapshot")) // null)
            | if (.type == "assistant" and .message.stop_reason == "end_turn")
                    or (.type == "user" and ([.message.content | if type == "array" then .[] | .text? else . end
                        | strings | select(startswith("[Request interrupted by user"))] != []))
              then "ended" else "working" end' "$log" 2>/dev/null) || continue
        if [[ $state == working || -n $(pending_in "$log") || -n $(busy_children "$log" "$seen") ]]; then
            busy+="${busy:+ }$child"
        fi
    done
    echo "$busy"
}

# Claude Code keeps a session's subagents in ~/.claude/projects/<path, non-alphanumerics as ->/<session>/subagents/
# agent-<id>.jsonl. An agent that has ended its turn is waiting when a task it started (a background run, a Monitor or
# an agent) has no task notification with a final status yet. The tasks are read from the fields Claude Code records,
# as `agent_busy` in land.sh does, since a transcript can quote another one's text. A task stopped with TaskStop and a
# Monitor past its timeout get no final status, so they count as ended.
now=$(date +%s)
# An agent stopped with TaskStop mid-tool-call leaves no end_turn line and no `finished` in its meta; the stop shows
# only as a TaskStop result in the transcript of whoever stopped it. A message resumes a stopped agent, so the stop
# counts only when it came after the agent's last write.
agents_busy=0
declare -A stopped_at=()
while read -r id at; do
    ((at <= ${stopped_at[$id]:-0})) || stopped_at[$id]=$at
done < <(find "$projects" -name '*.jsonl' -mmin -1440 -exec grep -h '"task_type":"local_agent"' {} + 2>/dev/null |
    jq -r 'select(.type == "user") | (.timestamp // "" | sub("\\.[0-9]+Z$"; "Z") | fromdateiso8601?) as $at
        | .toolUseResult | objects | .task_id | strings | "\(.) \($at)"' 2>/dev/null || true)
while IFS= read -r log; do
    id=$(basename -- "$log" .jsonl)
    (($(stat -c %Y "$log") > ${stopped_at[${id#agent-}]:-0} + 5)) || continue
    idle=$(((now - $(stat -c %Y "$log")) / 60))
    meta=${log%.jsonl}.meta.json
    what="$(jq -r '"\(.agentType // "agent") \"\(.description // "")\""' "$meta" 2>/dev/null || echo agent) ($(basename -- "$log" .jsonl))"
    pending=$(pending_in "$log")
    # As in `agent_busy`, a prompt_snapshot after the last message is passed over.
    if jq -nRe '[inputs] | first(reverse[] | (fromjson? | objects) // null
            | select(.type != "attachment" or .attachment.type != "prompt_snapshot"))
        | .type == "assistant" and .message.stop_reason == "end_turn"' "$log" >/dev/null 2>&1; then
        [[ -n $pending ]] || pending=$(busy_children "$log" "${id#agent-}")
        if [[ -n $pending ]]; then
            agents_busy=1
            ((idle < 45)) || say "agent: $what has waited on its own background work ($pending) for ${idle} min"
            continue
        fi
        # A stopped agent the lead started is either a report to land or a worker that ended its turn believing a
        # coder still runs.
        ((idle >= 10)) || continue
        wt=$(jq -r 'select(.spawnDepth == 1) | .worktreePath // empty' "$meta" 2>/dev/null || true)
        [[ -n $wt && -d $wt ]] || continue
        br=$(git -C "$wt" symbolic-ref -q --short HEAD 2>/dev/null || true)
        [[ -n $br && -z ${parked[$br]-} ]] || continue
        in_main "$br" && continue
        say "agent: $what stopped ${idle} min ago with $br not in main: land its report, or message it if it waits"
    elif ! jq -e '.finished == true' "$meta" >/dev/null 2>&1; then
        agents_busy=1
        ((idle < 20)) || say "agent: $what working, no transcript write for ${idle} min"
    fi
done < <(find "$projects" -path '*/subagents/*.jsonl' -mmin -1440 2>/dev/null)

# Slots this repo's lead took for workers that no longer run are held for nothing, and other repos wait for them. A
# failure of workflow-slots is silent.
if command -v workflow-slots >/dev/null; then
    slots_json=$(workflow-slots status --json 2>/dev/null) || slots_json=''
    held_here=$(jq -r --arg repo "$main" '[.holders[] | select(.repo == $repo) | .count] | add // 0' <<<"$slots_json" 2>/dev/null) || held_here=0
    if [[ $held_here =~ ^[0-9]+$ ]] && ((held_here > 0 && !agents_busy)); then
        say "slots: $(basename -- "$main") holds $held_here slots and none of its agents run; release them with workflow-slots release"
    fi
    read -r slots_cap slots_taken slots_free < <(jq -r '"\(.cap) \(.taken) \(.free)"' <<<"$slots_json" 2>/dev/null) || slots_cap=0
    if [[ ${slots_cap:-0} =~ ^[0-9]+$ ]] && ((slots_cap > 0 && ${slots_free:-1} == 0)); then
        say "slots: the machine is at its cap ($slots_taken of $slots_cap taken)"
    fi
fi

# workflow-lock's holder records (pid, start ticks, repo, session, start time, options and command). A run that hangs
# while its agent waits on it writes nothing, so only the length of the hold shows it; every repo's holds are listed,
# since one hang blocks all the others. The hold starts at the file's mtime: the start time inside is the wrapper's,
# taken before any wait in the queue.
start_ticks() {
    local stat
    { stat=$(<"/proc/$1/stat"); } 2>/dev/null || return 1
    stat=${stat##*) }
    # shellcheck disable=SC2086
    set -- $stat
    echo "${20}"
}
# The options at the start of a record's options line: its words up to the first that doesn't start with `--`, so a
# command's own `--limit=5` isn't one.
leading_options() {
    local w
    for w in $1; do
        [[ $w == --* ]] || break
        printf '%s\n' "$w"
    done
}
# The minutes lock.sh stops a hold after, from its options line; nothing for a hold with no limit.
hold_limit_of() {
    local opts w
    opts=$(leading_options "$1")
    for w in $opts; do
        if [[ $w == --limit=* ]]; then
            echo "${w#--limit=}"
            return
        fi
    done
    [[ $opts != *--first* || $opts != *--need=* ]] || return 0
    [[ $opts == *--build* ]] && echo 20 || echo 60
}
# A run that holds one lock while it waits for another has a waiter record and isn't flagged. Once it stops
# waiting, the hold counts from its newest holder record, written when its last lock was taken.
locks=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/workflow-locks
declare -A hold_mtime=() hold_line=() hold_limit=() hold_waits=() waiter_pid=() waiter_desc=() waiter_limit=()
declare -A hold_who=() hold_what=() hold_machine=() hold_first=()
for file in "$locks"/*.waiter; do
    { mapfile -t f <"$file"; } 2>/dev/null || continue
    ((${#f[@]} >= 6)) && [[ $(start_ticks "${f[0]}") == "${f[1]}" ]] || continue
    hold_waits[${f[0]}]=1
    waiter_pid[$file]=${f[0]}
    waiter_limit[$file]=10
    # lock.sh lets builds go before these for up to 20 minutes, and then the running ones end first.
    if [[ ${file##*/} == machine.lock.* && ${f[5]} =~ ^--(quiet|load)\  ]]; then waiter_limit[$file]=30; fi
    waiter_desc[$file]="${f[2]}, session \"${f[3]}\", pid ${f[0]}: ${f[5]:0:160}"
done
for file in "$locks"/*.lock.*.holder; do
    { mapfile -t f <"$file"; } 2>/dev/null || continue
    ((${#f[@]} >= 6)) || continue
    [[ $(start_ticks "${f[0]}") == "${f[1]}" ]] || continue
    mtime=$(stat -c %Y "$file" 2>/dev/null) || continue
    if [[ -z ${hold_mtime[${f[0]}]-} ]] || ((mtime > hold_mtime[${f[0]}])); then hold_mtime[${f[0]}]=$mtime; fi
    limit=10
    [[ ${f[5]} != --build\ * ]] || limit=15
    hold_limit[${f[0]}]=$limit
    hold_line[${f[0]}]="by ${f[2]}, session \"${f[3]}\", pid ${f[0]}: ${f[5]:0:160}"
    hold_who[${f[0]}]="${f[2]}, session \"${f[3]}\": ${f[5]:0:160}"
    base=${file##*/}
    base=${base%.lock.*}
    if [[ $base == machine ]]; then
        hold_machine[${f[0]}]=1
        [[ ${hold_what[${f[0]}]-} == *"the machine"* ]] || hold_what[${f[0]}]="the machine${hold_what[${f[0]}]:+, ${hold_what[${f[0]}]}}"
    elif [[ ${hold_what[${f[0]}]-} != *"${base#need-}"* ]]; then
        hold_what[${f[0]}]="${hold_what[${f[0]}]:+${hold_what[${f[0]}]}, }${base#need-}"
    fi
    [[ $(leading_options "${f[5]}") != *--first* ]] || hold_first[${f[0]}]=1
done
for pid in "${!hold_mtime[@]}"; do
    [[ -z ${hold_waits[$pid]-} ]] || continue
    held=$(((now - hold_mtime[$pid]) / 60))
    ((held < hold_limit[$pid])) || say "lock: held ${held} min ${hold_line[$pid]}"
done

# A hold of the machine or with `--first` whose processes have used no CPU for 10 minutes is flagged; a plain `--need`
# hold is left alone, since a device can sit idle while a person uses it. The CPU time of the pid's process tree is
# kept in $XDG_RUNTIME_DIR/workflow-checkin/cpu.<pid>.<start ticks> with the time it was first seen at that value.
# A tree with a nix client counts the nix daemon's processes too, as builds run under those.
state=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/workflow-checkin
checked=()
for pid in "${!hold_mtime[@]}"; do
    [[ -z ${hold_waits[$pid]-} && ( -n ${hold_machine[$pid]-} || -n ${hold_first[$pid]-} ) ]] && checked+=("$pid")
done
if ((${#checked[@]} > 0)); then
    declare -A cpu_of=() kids=() nix_client=()
    daemons=()
    for stat_file in /proc/[0-9]*/stat; do
        { stat=$(<"$stat_file"); } 2>/dev/null || continue
        p=${stat_file#/proc/}
        p=${p%/stat}
        case $stat in
            *'(nix) '*) nix_client[$p]=1 ;;
            *'(nix-daemon) '*) daemons+=("$p") ;;
            *) ;;
        esac
        stat=${stat##*) }
        # shellcheck disable=SC2086
        set -- $stat
        cpu_of[$p]=$((${12} + ${13} + ${14} + ${15}))
        kids[$2]+="$p "
    done
    mkdir -p "$state"
    for pid in "${checked[@]}"; do
        total=0
        queue=("$pid")
        declare -A counted=()
        while ((${#queue[@]} > 0)); do
            p=${queue[0]}
            queue=("${queue[@]:1}")
            [[ -z ${counted[$p]-} ]] || continue
            counted[$p]=1
            total=$((total + ${cpu_of[$p]-0}))
            [[ -z ${nix_client[$p]-} ]] || queue+=("${daemons[@]}")
            # shellcheck disable=SC2206
            queue+=(${kids[$p]-})
        done
        # The hold can have ended since its record was read.
        ticks=$(start_ticks "$pid") || continue
        sfile=$state/cpu.$pid.$ticks
        read -r seen_cpu seen_at 2>/dev/null <"$sfile" || { seen_cpu=''; seen_at=''; }
        if [[ $seen_cpu != "$total" ]]; then
            echo "$total $now" >"$sfile"
        elif ((now - seen_at >= 600)); then
            say "lock: hung? pid $pid holds ${hold_what[$pid]} and its processes have used no CPU for $(((now - seen_at) / 60)) min: ${hold_who[$pid]}; stop it with kill $pid"
        fi
    done
fi
for sfile in "$state"/cpu.*; do
    [[ -e $sfile ]] || continue
    name=${sfile##*/cpu.}
    [[ $(start_ticks "${name%%.*}") == "${name#*.}" ]] || rm -f -- "$sfile"
done

# A run that has waited too long for a lock is reported with the live holders of that lock. The limit shown is the one
# lock.sh sets from the holder's options.
for file in "${!waiter_pid[@]}"; do
    waited=$(((now - $(stat -c %Y "$file" 2>/dev/null || echo "$now")) / 60))
    ((waited >= waiter_limit[$file])) || continue
    want=${file##*/}
    want=${want%."${waiter_pid[$file]}".waiter}
    what=${want%.lock}
    if [[ $what == machine ]]; then what="the machine"; else what=${what#need-}; fi
    line="lock: waited ${waited} min for ${what}: ${waiter_desc[$file]}"
    found=0
    for hfile in "$locks/$want".*.holder; do
        { mapfile -t f <"$hfile"; } 2>/dev/null || continue
        ((${#f[@]} >= 6)) && [[ $(start_ticks "${f[0]}") == "${f[1]}" ]] || continue
        found=1
        held=$(((now - $(stat -c %Y "$hfile" 2>/dev/null || echo "$now")) / 60))
        lim=$(hold_limit_of "${f[5]}")
        lim=${lim:+limit $lim min}
        itself=""
        [[ -z ${hold_waits[${f[0]}]-} ]] || itself=", itself waiting"
        line+="; held by ${f[2]}, session \"${f[3]}\", pid ${f[0]}${itself}, held ${held} min, ${lim:-no limit}: ${f[5]:0:160}"
    done
    ((found)) || line+="; holder not recorded"
    say "$line"
done

# Notes are written straight into the notes repo, so one its writer didn't commit stays unnoticed. A recent write is
# left alone, since its writer may still be at it.
if command -v workflow-notes >/dev/null; then
    folder=$(workflow-notes dir "$main" 2>/dev/null) || folder=''
    if [[ -n $folder && $folder != "$(realpath -- "$main")" ]]; then
        prefix=$(git -C "$folder" rev-parse --show-prefix 2>/dev/null) || prefix=''
        left=()
        while IFS= read -r -d '' entry; do
            file=${entry:3}
            file=${file#"$prefix"}
            written=$(stat -c %Y "$folder/$file" 2>/dev/null) || written=0
            ((now - written < 1800)) || left+=("$file")
        done < <(git --no-optional-locks -C "$folder" status --porcelain -z --no-renames --untracked-files=all -- . 2>/dev/null)
        if ((${#left[@]} > 0)); then
            list=$(printf '%s, ' "${left[@]:0:5}")
            list=${list%, }
            ((${#left[@]} <= 5)) || list+=" and $((${#left[@]} - 5)) more"
            say "notes: uncommitted in $folder: $list; commit them with workflow-notes commit"
        fi
    fi
fi

free_gb=$(df -BG --output=avail "$main" | tail -1 | tr -dc '0-9')
((free_gb >= 30)) || say "disk: ${free_gb} GB free"

house=()
flagged=0
declare -A has_wt=()
for wt in "${wts[@]}"; do
    br=$(git -C "$wt" symbolic-ref -q --short HEAD 2>/dev/null || true)
    [[ -n $br ]] && has_wt[$br]=1
    [[ -n $br && -n ${parked[$br]-} ]] && continue
    if in_main "$(git -C "$wt" rev-parse HEAD)"; then
        s="in main"
        flagged=1
    else
        s="not in main"
    fi
    house+=("worktree $(basename -- "$wt") (${br:-detached}): $s")
done
while IFS= read -r br; do
    [[ -n $br && -z ${has_wt[$br]-} && -z ${parked[$br]-} ]] || continue
    if in_main "$br"; then s="in main, no worktree"; else s="not in main, no worktree"; fi
    flagged=1
    house+=("branch $br: $s")
done < <(git -C "$main" for-each-ref --format='%(refname:short)' 'refs/heads/worktree-*' 2>/dev/null)
if ((flagged)); then
    for l in "${house[@]}"; do say "housekeeping: $l"; done
fi

if ((${#out[@]} > 0)); then printf '%s\n' "${out[@]}"; fi
