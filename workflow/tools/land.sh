#!/usr/bin/env bash
# Lands a branch on main: rebase, the repo's scripts/check, fast-forward, cleanup.
# The design and the reasons are in plans/land.md of the claude repo.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: workflow-land <branch>    land a branch; run by the lead, from the main checkout
       workflow-land --no-wait <branch>    the same, without waiting for an agent that is still working
       workflow-land --check     check this worktree's commit; run by a worker before it reports

Landing rebases the branch onto main in its own worktree, runs scripts/check there, fast-forwards main to the
tested commit, and removes the worktree and the branch. --check runs scripts/check on the commit and records
that it passed, and a landing then checks only what has changed since.

A check that starts while another in this repo is checking the same changes (rebased or not), more of them or
a part of them says who is running it, on stderr, and then runs as usual.

Neither runs the check when a commit not yet in main has an author or committer email ending in .invalid, as a
test's does. A landing looks after its rebase, which writes the committer anew on the commits it rewrites.

A landing keeps its place in workflow-lock's queue: the builds of its check go before builds that queued after
it started. The --build runs of a check, a landing's or --check's, may hold the lock for 45 minutes instead of 20.

An agent that sent its report is often still ending its turn. When the agent of the worktree is still working,
the landing waits for it to end, polling every WORKFLOW_LAND_POLL_SECONDS (default 5) for up to
WORKFLOW_LAND_WAIT_SECONDS (a whole number, default 300; 0 waits not at all), and refuses with exit 4 if it hasn't.
An agent waiting on its own background work, or a process left in the worktree, is refused at once.

scripts/check gets the newest commit known to be good and checks what differs from it. It prints a line
"== <step>" before each step; when it fails, what follows the last such line is shown.

Exit codes:
  0         landed, or the check passed
  1         something unexpected, such as git failing
  2         usage, or something is missing: the branch, its worktree, scripts/check
  3         not clean: uncommitted files in the worktree, or the main checkout isn't as main has it
  4         an agent is still working after the wait, or waits on its own background work, or another process is
            still in the worktree
  5         the rebase conflicts
  6         scripts/check failed
  7         main moved twice during the check
  8         a commit to land or check has a .invalid email
  130, 143  stopped by SIGINT or SIGTERM

main changes only with exit code 0. A rebase whose check didn't pass is undone, so the branch is as it was. When
the check passed and the landing stopped later (3 or 7), the branch stays rebased, and the next try uses that pass.

The last line printed, on stderr, is a verdict, so `workflow-land x | tail -n 1` shows how it went:
  workflow-land: LANDED <branch> at <sha>              exit 0
  workflow-land: CHECK PASSED <sha>                    exit 0 with --check
  workflow-land: NOT LANDED <branch> (exit N): <why>   any other exit, a signal included
  workflow-land: CHECK FAILED (exit N): <why>          any other exit with --check

Logs and records are under ${XDG_STATE_HOME:-~/.local/state}/workflow-land/ for 30 days.
EOF
}

say() { echo "workflow-land: $*" >&2; }

# Only the landing that drew a place may use it, and only this run's check counts as part of it.
unset WORKFLOW_LAND_PLACE WORKFLOW_LAND_RUN

command_line=$(printf '%q ' workflow-land "$@")
log='' finished='' record='' record_head='' running='' mode='' branch='' nowait=''
# The last line of stderr: how it went, in a form a grep or `tail -n 1` finds.
verdict() { # <status> <reason> [commit]
    if [[ $1 == 0 ]]; then
        if [[ $mode == check ]]; then say "CHECK PASSED $(short "$3")"; else say "LANDED $branch at $(short "$3")"; fi
    elif [[ $mode == check ]]; then
        say "CHECK FAILED (exit $1): $2"
    else
        say "NOT LANDED${branch:+ $branch} (exit $1): $2"
    fi
}
finish() { # <status> <result> [commit, for exit 0]
    finished=1
    [[ $1 != 0 ]] || say "$2"
    [[ -z $log ]] || echo "log: $log" >&2
    verdict "$1" "$2" "${3-}"
    exit "$1"
}

signalled='' check='' waiter=''
stop_check() {
    # The group exists once setsid has run.
    kill -TERM -- "-$check" 2>/dev/null || kill -TERM "$check" 2>/dev/null || true
}
# shellcheck disable=SC2329
on_signal() {
    signalled=$1
    [[ -z $waiter ]] || kill -KILL "$waiter" 2>/dev/null || true
    [[ -z $check ]] || stop_check
}
# shellcheck disable=SC2329
on_exit() {
    local status=$?
    [[ -z $record ]] || rm -f -- "$record"
    end_run
    if [[ -z $finished ]]; then
        say "stopped by an unexpected error (exit $status)"
        verdict "$status" "stopped by an unexpected error"
    fi
}
trap on_exit EXIT
trap 'on_signal TERM' TERM
trap 'on_signal TERM' HUP
trap 'on_signal INT' INT
stop_if_signalled() {
    case $signalled in
        TERM) finish 143 "stopped; main is untouched" ;;
        INT) finish 130 "stopped; main is untouched" ;;
    esac
}

# In a session of its own, so that a signal sent to this command's group can't cut a git command short. Fd 9 is
# the landing lock, which a background process left by git or by the check would otherwise keep.
git() { setsid --wait git "$@" 9>&-; }

start_ticks() {
    local stat
    { stat=$(<"/proc/$1/stat"); } 2>/dev/null || return 1
    stat=${stat##*) }
    # shellcheck disable=SC2086
    set -- $stat
    echo "${20}"
}

# The record of this landing for the hub's locks view; a reader tells a stale one by the start ticks. It is written
# only when the runtime directory exists, which the nix sandbox has not.
init_record() {
    local runtime=${XDG_RUNTIME_DIR:-/run/user/$(id -u)} session
    [[ -d $runtime ]] || return 0
    mkdir -p -- "$runtime/workflow-locks" || return 0
    session=$(jq -r '.name // empty' "$HOME/.claude/sessions/${CLAUDE_PID:-none}.json" 2>/dev/null) || session=''
    session=${session:-${CLAUDE_CODE_SESSION_ID:-none}}
    printf -v record_head '%s\n' "$$" "$(start_ticks $$)" "$(basename -- "$main")" "$session" \
        "$(printf '%(%F %T)T' -1)" "$command_line"
    record_head+=$(printf '%(%F %T)T' -1)$'\n'$branch$'\n'
    record=$runtime/workflow-locks/land.$$.run
}
# Draws a number from workflow-lock's queue for the machine, under which the builds of this landing's check then
# wait (lock.sh, landing_place). Best effort: without it the landing's builds queue like any other.
draw_place() {
    local dir fd seq='' started
    [[ -n $record ]] || return 0
    dir=${record%/*}
    started=$(start_ticks $$) || return 0
    { exec {fd}>>"$dir/machine.seq"; } 2>/dev/null || return 0
    if flock -w 10 "$fd"; then
        { read -r seq <"$dir/machine.seq"; } 2>/dev/null || true
        if [[ ${seq:=0} =~ ^[0-9]{1,12}$ ]]; then
            seq=$((10#$seq + 1))
            if { printf '%s\n' "$seq" >"$dir/machine.seq"; } 2>/dev/null; then
                export WORKFLOW_LAND_PLACE=$$:$started:$seq:$dir
            fi
        fi
    fi
    exec {fd}>&-
}
step() { # <name>
    [[ -n $record ]] || return 0
    { printf '%s%s\n' "$record_head" "$1" >"${record%/*}/.land.$$" &&
        mv -f -- "${record%/*}/.land.$$" "$record"; } 2>/dev/null || true
}

short() { echo "${1:0:9}"; }

# Records that this run is checking <commit>, then says which other live runs check the same changes. The record is
# written before the others are read, so that of two runs starting together at least one sees the other. Changes are
# compared by patch id, since a rebase gives the same work new hashes; a merge has no patch and counts by its hash.
announce_run() { # <worktree> <commit> <branch>
    local ids ticks kind=--check file fields theirs ours_only theirs_only who
    ids=$({
        git -C "$1" rev-list --no-merges "main..$2" |
            git -C "$1" diff-tree --stdin -r -p --full-index --no-ext-diff --no-textconv |
            git -C "$1" patch-id --verbatim | cut -d ' ' -f 1 &&
            git -C "$1" rev-list --merges "main..$2"
    } 2>/dev/null | sort -u) || return 0
    [[ -n $ids ]] || return 0
    ticks=$(start_ticks $$) || return 0
    [[ $mode == check ]] || kind=landing
    running=$state/running/$$
    { printf '%s\n' "$$" "$ticks" "$kind" "$3" "$1" "$2" "$(printf '%(%F %T)T' -1)" "$ids" >"$state/running/.$$" &&
        mv -f -- "$state/running/.$$" "$running"; } 2>/dev/null || true
    for file in "$state"/running/*; do
        [[ -f $file ]] || continue
        { mapfile -t fields <"$file"; } 2>/dev/null || continue
        ((${#fields[@]} > 7)) || continue
        [[ ${fields[0]} =~ ^[1-9][0-9]*$ && ${fields[0]} != "$$" && ${fields[2]} =~ ^(--check|landing)$ &&
            ${fields[5]} =~ ^[0-9a-f]+$ ]] || continue
        ticks=$(start_ticks "${fields[0]}") || continue
        [[ $ticks == "${fields[1]}" ]] || continue
        theirs=$(printf '%s\n' "${fields[@]:7}")
        ours_only=$(comm -23 <(echo "$ids") <(echo "$theirs") 2>/dev/null) || continue
        theirs_only=$(comm -13 <(echo "$ids") <(echo "$theirs") 2>/dev/null) || continue
        who="a ${fields[2]} of ${fields[3]} at $(short "${fields[5]}")"
        who+=" (pid ${fields[0]}, since ${fields[6]}, in ${fields[4]})"
        if [[ -z $ours_only && -z $theirs_only ]]; then
            say "these commits are already being checked by $who"
        elif [[ -z $ours_only ]]; then
            say "these commits and more are already being checked by $who"
        elif [[ -z $theirs_only ]]; then
            say "this check also covers the commits being checked by $who"
        fi
    done
}

end_run() {
    [[ -z $running ]] || rm -f -- "$running" 2>/dev/null || true
    running=''
}

passed() { [[ -e $state/passed/$1 ]]; }

record_pass() { # <commit>
    printf '%s\n' "$log" >"$state/passed/.$1.$$"
    mv -f -- "$state/passed/.$1.$$" "$state/passed/$1"
}

uncommitted() { # <worktree>
    git -C "$1" status --porcelain --untracked-files=normal --ignore-submodules=none
}

known_good() { # <commit>
    local commit
    for commit in $(git -C "$main" rev-list --topo-order "main..$1"); do
        if passed "$commit"; then
            echo "$commit"
            return
        fi
    done
    git -C "$main" merge-base main "$1"
}

# Sets `tainted` to why the commits can't go to main, or to nothing. It has the subject too, since the branch no longer
# has a rebased commit's sha once the rebase is undone.
find_test_identity() { # <worktree> <range>
    local list sha author committer subject count=0 first=''
    tainted=''
    list=$(git -C "$1" log --reverse --topo-order --format='%H%x1f%ae%x1f%ce%x1f%s' "$2" --)
    while IFS=$'\x1f' read -r sha author committer subject; do
        if [[ ${author,,} == *.invalid ]]; then
            : "${first:=$(short "$sha") (${subject:0:60}), whose author is $author}"
        elif [[ ${committer,,} == *.invalid ]]; then
            : "${first:=$(short "$sha") (${subject:0:60}), whose committer is $committer}"
        else
            continue
        fi
        count=$((count + 1))
    done <<<"$list"
    ((count == 0)) || tainted="commits with a test's email: $count, the first $first"
}

# Runs scripts/check in <worktree> on <commit>, which is checked out there. Returns 1 if it failed or was stopped.
run_check() { # <worktree> <commit> <known good commit> <name for the log>
    local status=0 failing
    log=''
    if [[ $(git -C "$main" rev-parse "$3^{tree}") == "$(git -C "$main" rev-parse "$2^{tree}")" ]]; then
        if passed "$3"; then log=$(<"$state/passed/$3"); fi
        [[ -f $log ]] || log=''
        say "nothing differs from $(short "$3"), which is good; not checking again"
        return 0
    fi
    log=$state/logs/$(date +%Y%m%d-%H%M%S)-${4//[^a-zA-Z0-9._-]/-}-$(short "$2").log
    say "checking $(short "$2"), from $(short "$3") on (log: $log)"
    announce_run "$1" "$2" "$4"
    # `tools` is the PATH prefix the package adds; the check gets the caller's PATH, as with workflow-lock.
    (
        cd "$1"
        export PATH=${PATH#"${tools-}:"}
        # workflow-lock gives the builds of a live run more time by it.
        WORKFLOW_LAND_RUN=$$:$(start_ticks $$) && export WORKFLOW_LAND_RUN
        exec "$env_bin" --default-signal=INT,QUIT "$setsid_bin" scripts/check "$3"
    ) </dev/null >"$log" 2>&1 9>&- &
    check=$!
    [[ -z $signalled ]] || stop_check
    wait "$check" || status=$?
    if [[ -n $signalled ]]; then
        for _ in {1..100}; do
            kill -0 -- "-$check" 2>/dev/null || break
            sleep 0.1
        done
        kill -KILL -- "-$check" 2>/dev/null || true
        check=''
        end_run
        return 1
    fi
    check=''
    end_run
    if [[ $status != 0 ]]; then
        failing=$(awk '/^== / { text = "" } { text = text $0 "\n" } END { printf "%s", text }' "$log")
        tail -n 60 <<<"$failing" | cut -c 1-400 >&2
        return 1
    fi
}

state_for() { # <main checkout>
    local sum
    sum=$(printf '%s' "$1" | sha256sum)
    state=${XDG_STATE_HOME:-$HOME/.local/state}/workflow-land/$(basename -- "$1")-${sum:0:8}
    mkdir -p -- "$state/logs" "$state/passed"
    find "${state:?}/logs" "${state:?}/passed" -type f -mtime +30 -delete || true
    mkdir -p -- "$state/running" 2>/dev/null || true
    find "${state:?}/running" -type f -mtime +30 -delete 2>/dev/null || true
}

check_here() {
    local worktree commit name left good
    worktree=$(git rev-parse --show-toplevel)
    [[ -x $worktree/scripts/check ]] || finish 2 "this repo has no executable scripts/check"
    left=$(uncommitted "$worktree")
    if [[ -n $left ]]; then
        head -n 20 <<<"$left" >&2
        finish 3 "uncommitted or untracked files; the pass is recorded for a commit, so commit them first"
    fi
    commit=$(git rev-parse HEAD)
    name=$(git symbolic-ref -q --short HEAD) || name=detached
    if git merge-base --is-ancestor "$commit" main; then
        finish 0 "nothing to check: $(short "$commit") is in main" "$commit"
    fi
    find_test_identity "$worktree" "main..$commit"
    [[ -z $tainted ]] || finish 8 "$tainted"
    good=$(known_good "$commit")
    run_check "$worktree" "$commit" "$good" "$name" || {
        stop_if_signalled
        finish 6 "scripts/check failed on $(short "$commit")"
    }
    if [[ $(git rev-parse HEAD) != "$commit" || -n $(uncommitted "$worktree") ]]; then
        finish 3 "the worktree changed during the check, so the pass isn't recorded"
    fi
    record_pass "$commit"
    finish 0 "$(short "$commit") passed" "$commit"
}

find_worktree() { # <branch>; sets worktree, lock_reason and locked
    local field path=''
    worktree='' lock_reason='' locked=''
    while IFS= read -r -d '' field; do
        case $field in
            "worktree "*)
                [[ -z $worktree ]] || return 0
                path=${field#worktree } locked='' lock_reason=''
                ;;
            "branch refs/heads/$1") worktree=$path ;;
            locked*) locked=1 lock_reason=${field#locked} ;;
        esac
    done < <(git -C "$main" worktree list --porcelain -z)
    wait "$!"
}

agent_transcript() { # <agent id>
    find "$HOME/.claude/projects" -path "*/subagents/agent-$1.jsonl" -printf '%T@ %p\n' 2>/dev/null |
        sort -rn | sed -n '1s/^[^ ]* //p'
}

# The agents an agent started, without those whose last start, resume, TaskStop or notice in its transcript says they
# were stopped or failed. A resume of any other agent doesn't count: a coder's message to its worker is one too.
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

# Says what an agent is doing, or returns 1 when its transcript shows that it has ended. The tasks it started and
# stopped are read from the fields Claude Code records, since a transcript can quote another one's text. A task
# stopped with TaskStop and a Monitor that reached its timeout get no notification with a final status. An agent
# the lead stopped ends on the harness's "[Request interrupted by user...]" row instead of an end_turn. Claude Code can
# write a prompt_snapshot after the last message; any other row there counts as work.
agent_busy() { # <agent id> [ids already looked at]
    local transcript state child answer busy='' seen=" ${2-} $1 "
    transcript=$(agent_transcript "$1")
    if [[ -z $transcript ]]; then
        echo "agent $1 counts as running: it has no transcript under ~/.claude/projects"
        return
    fi
    # A notice written while the disk was full can lose its origin to a line cut short; the copy of it the agent was sent
    # (an api-request-blob) or the raw text of the damaged line still shows the task ended. A damaged line can run on
    # into the next entry, so only its text before any tool call or result counts.
    state=$(jq -nRr '
        [inputs] | (first(reverse[] | (fromjson? | objects) // null
                | select(.type != "attachment" or .attachment.type != "prompt_snapshot")) // null) as $last
        | map(fromjson?) as $entries | map(select([fromjson?] == [])) as $damaged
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
        | ($last.type == "user" and ([$last.message.content | if type == "array" then .[] | .text? else . end
                | strings | select(startswith("[Request interrupted by user"))] != [])) as $interrupted
        | if ($last.type != "assistant" or $last.message.stop_reason != "end_turn") and ($interrupted | not)
          then "working"
          else "waiting " + ($started - $stopped - $ended | unique | join(", ")) end' "$transcript" 2>/dev/null) || state=''
    case $state in
        "waiting ")
            # A child's "completed" notice ends one turn of it: it can be resumed, or go on when its own run ends.
            # Its own transcript says which.
            for child in $(agent_children "$transcript"); do
                [[ $seen != *" $child "* ]] || continue
                seen+="$child "
                [[ -n $(agent_transcript "$child") ]] || continue
                answer=$(agent_busy "$child" "$seen") || continue
                [[ $answer != "agent $child counts as running"* ]] || continue
                busy+="${busy:+, }$child"
            done
            [[ -n $busy ]] || return 1
            echo "agent $1 is waiting on its own background work ($busy)"
            ;;
        "waiting "*) echo "agent $1 is waiting on its own background work (${state#waiting })" ;;
        working) echo "agent $1 is still working" ;;
        *) echo "agent $1 counts as running: its transcript can't be read ($transcript)" ;;
    esac
}

# Says who is in the worktree, or returns 1.
occupant() {
    local pattern='\(pid ([0-9]+) start ([0-9]+)\)' agent='^ claude agent agent-([a-z0-9]+) \(pid ' dir pid
    find_worktree "$branch"
    if [[ -z $worktree ]]; then
        echo "its worktree no longer has $branch checked out"
        return
    fi
    if [[ -n $locked ]]; then
        # The harness's lock names the session's process. It stays when the agent ends, and when the session does.
        if [[ $lock_reason =~ $pattern && $(start_ticks "${BASH_REMATCH[1]}") != "${BASH_REMATCH[2]}" ]]; then
            :
        elif [[ $lock_reason =~ $agent ]]; then
            if agent_busy "${BASH_REMATCH[1]}"; then return; fi
        else
            echo "the worktree is locked:${lock_reason:- no reason given}"
            return
        fi
    fi
    while read -r -d '' pid dir; do
        if [[ $dir == "$worktree" || $dir == "$worktree"/* ]]; then
            pid=${pid#/proc/}
            pid=${pid%/cwd}
            echo "process $pid has its directory there: $(tr '\0' ' ' <"/proc/$pid/cmdline" 2>/dev/null | cut -c 1-200)"
            return
        fi
    done < <(find /proc/[0-9]*/cwd -maxdepth 0 -printf '%p %l\0' 2>/dev/null)
    return 1
}

# Waits while the agent of the worktree is still working, which is how it looks in the seconds between its report
# and the end of its turn. Anything else is left for land() to refuse at once. Runs before the landing lock, so a
# wait doesn't hold up other landings.
wait_for_agent() {
    local limit=${WORKFLOW_LAND_WAIT_SECONDS:-300} poll=${WORKFLOW_LAND_POLL_SECONDS:-5} reason id start now
    [[ $limit =~ ^[0-9]+$ ]] || finish 2 "WORKFLOW_LAND_WAIT_SECONDS must be a whole number of seconds, not '$limit'"
    [[ $limit != 0 && -z $nowait ]] || return 0
    reason=$(occupant) || return 0
    [[ $reason =~ ^agent\ ([a-z0-9]+)\ is\ still\ working$ ]] || return 0
    id=${BASH_REMATCH[1]}
    step 'waiting for the agent'
    say "$reason; waiting up to ${limit}s for it to end its turn"
    start=${EPOCHREALTIME/./}
    while :; do
        now=${EPOCHREALTIME/./}
        if ((now - start >= limit * 1000000)); then
            finish 4 "agent $id is still working after waiting ${limit}s"
        fi
        sleep "$poll" &
        waiter=$!
        [[ -z $signalled ]] || kill -KILL "$waiter" 2>/dev/null || true
        wait "$waiter" || true
        waiter=''
        stop_if_signalled
        if ! reason=$(occupant); then
            say "agent $id ended after $(((${EPOCHREALTIME/./} - start) / 1000000))s"
            return 0
        fi
        if [[ $reason != "agent $id is still working" ]]; then
            say "stopped waiting after $(((${EPOCHREALTIME/./} - start) / 1000000))s: $reason"
            return 0
        fi
    done
}

main_not_ready() { # says why the main checkout can't be fast-forwarded, or returns 1
    if [[ $(git -C "$main" symbolic-ref -q HEAD) != refs/heads/main ]]; then
        echo "the main checkout ($main) isn't on main"
    elif ! git -C "$main" diff --cached --quiet; then
        echo "the main checkout's index differs from HEAD: staged changes, or an old index put back by a sync"
    else
        return 1
    fi
}

# Puts the branch back, unless something else has touched the worktree meanwhile.
undo_rebase() { # <commit before the rebase> <rebased commit>
    [[ $1 != "$2" ]] || return 0
    if [[ $(git -C "$worktree" rev-parse HEAD) != "$2" ]] || ! git -C "$worktree" reset -q --keep "$1"; then
        say "the worktree changed meanwhile, so the branch is left as it is now"
    fi
}

take_landing_lock() {
    local holder status
    exec 9>>"$state/landing.lock"
    if ! flock -n 9; then
        holder=$(cat -- "$state/landing" 2>/dev/null) || holder='?'
        step waiting
        say "waiting for another landing in this repo ($holder)"
        flock 9 &
        waiter=$!
        [[ -z $signalled ]] || kill -KILL "$waiter" 2>/dev/null || true
        status=0
        wait "$waiter" || status=$?
        waiter=''
        stop_if_signalled
        [[ $status == 0 ]] || finish 1 "couldn't take the landing lock"
    fi
    echo "$branch, pid $$" >"$state/landing"
    # After the landing lock, so that landings queued in one repo don't collect early numbers.
    draw_place
    step rebasing
}

# The branch is in main by now, so what goes wrong here is reported and nothing more.
clean_up() { # <commit in main>
    local kept='' reason
    step 'cleaning up'
    if reason=$(occupant); then
        kept=$reason
    elif [[ $(git -C "$main" rev-parse "refs/heads/$branch") != "$1" ]]; then
        kept="$branch has new commits"
    else
        [[ -z $locked ]] || git -C "$main" worktree unlock "$worktree" || true
        if ! reason=$(git -C "$main" worktree remove "$worktree" 2>&1); then
            kept=$reason
        elif ! reason=$(git -C "$main" branch -d "$branch" 2>&1); then
            kept=$reason
        fi
    fi
    [[ -z $kept ]] || say "not cleaned up: $kept"
}

land() {
    local reason left good before base tested old_main attempt conflicts

    find_worktree "$branch"
    git -C "$main" show-ref --verify --quiet "refs/heads/$branch" || finish 2 "no branch $branch"
    [[ -n $worktree ]] || finish 2 "no worktree has $branch checked out"
    [[ $worktree != "$main" ]] || finish 2 "$branch is checked out in the main checkout"
    [[ -d $worktree ]] || finish 2 "the worktree of $branch is gone: $worktree"
    if ! git -C "$main" cat-file -e main:scripts/check 2>/dev/null &&
        ! git -C "$main" cat-file -e "$branch:scripts/check" 2>/dev/null; then
        finish 2 "this repo has no scripts/check, which a landing runs"
    fi
    if reason=$(main_not_ready); then finish 3 "$reason"; fi
    if reason=$(occupant); then finish 4 "$reason"; fi
    left=$(uncommitted "$worktree")
    if [[ -n $left ]]; then
        head -n 20 <<<"$left" >&2
        finish 3 "uncommitted or untracked files in $worktree"
    fi

    before=$(git -C "$worktree" rev-parse HEAD)
    if git -C "$main" merge-base --is-ancestor "$before" main; then
        clean_up "$before"
        finish 0 "nothing to land: $branch is in main already" "$before"
    fi

    for attempt in 1 2; do
        step rebasing
        before=$(git -C "$worktree" rev-parse HEAD)
        good=$(known_good "$before")
        base=$(git -C "$main" rev-parse main)
        stop_if_signalled
        # A background gc would be taken for someone in the worktree.
        if ! reason=$(git -C "$worktree" -c gc.auto=0 -c maintenance.auto=false rebase --no-fork-point --no-autosquash --no-rebase-merges \
            --no-update-refs "$base" 2>&1); then
            conflicts=$(git -C "$worktree" diff --name-only --diff-filter=U)
            git -C "$worktree" rebase --abort 2>/dev/null || true
            tail -n 20 <<<"$reason" | cut -c 1-400 >&2
            [[ $(git -C "$worktree" symbolic-ref -q HEAD) == "refs/heads/$branch" &&
                $(git -C "$worktree" rev-parse HEAD) == "$before" ]] ||
                finish 1 "the rebase failed and couldn't be undone; look at $worktree"
            [[ -n $conflicts ]] || finish 1 "git couldn't rebase $branch"
            finish 5 "$branch conflicts with main in: ${conflicts//$'\n'/, }"
        fi
        tested=$(git -C "$worktree" rev-parse HEAD)
        if [[ -n $signalled ]]; then
            undo_rebase "$before" "$tested"
            stop_if_signalled
        fi
        find_test_identity "$worktree" "$base..$tested"
        if [[ -n $tainted ]]; then
            undo_rebase "$before" "$tested"
            finish 8 "$tainted"
        fi
        if [[ ! -x $worktree/scripts/check ]]; then
            undo_rebase "$before" "$tested"
            finish 2 "scripts/check isn't an executable file on $branch"
        fi

        step checking
        if ! run_check "$worktree" "$tested" "$good" "$branch"; then
            undo_rebase "$before" "$tested"
            stop_if_signalled
            finish 6 "scripts/check failed on $branch rebased onto main ($(short "$tested"))"
        fi
        if [[ $(git -C "$worktree" rev-parse HEAD) != "$tested" || -n $(uncommitted "$worktree") ]]; then
            finish 3 "the worktree changed during the check; look at $worktree"
        fi
        record_pass "$tested"
        stop_if_signalled

        old_main=$(git -C "$main" rev-parse main)
        if [[ $old_main == "$base" ]]; then
            if reason=$(main_not_ready); then finish 3 "$reason; $branch is rebased and passed"; fi
            step fast-forwarding
            if reason=$(git -C "$main" merge --ff-only --quiet --no-stat "$tested" 2>&1); then break; fi
            old_main=$(git -C "$main" rev-parse main)
            if [[ $old_main == "$base" ]]; then
                tail -n 20 <<<"$reason" >&2
                finish 3 "the main checkout refused the fast-forward; $branch is rebased and passed"
            fi
        fi
        [[ $attempt == 1 ]] || finish 7 "main moved twice; $branch is rebased and passed, but isn't landed"
        say "main moved during the check; rebasing again"
    done

    clean_up "$tested"
    finish 0 "landed $branch: main is at $(short "$tested"), from $(short "$base")" "$tested"
}

setsid_bin=$(command -v setsid) env_bin=$(command -v env)
case $#:${1-} in
    1:--help | 1:-h)
        usage
        finished=1
        exit 0
        ;;
    1:--check) mode=check ;;
    1:-* | 1:) finish 2 "unknown option '$1' (see --help)" ;;
    1:*) mode=land branch=${1#refs/heads/} ;;
    2:--no-wait)
        case $2 in
            --check | -* | '') finish 2 "--no-wait goes before a branch (see --help)" ;;
        esac
        mode=land branch=${2#refs/heads/} nowait=1
        ;;
    *) finish 2 "give one branch, or --check (see --help)" ;;
esac

common=$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null) || finish 2 "not in a git repository"
main=$(dirname -- "$common")
[[ $(git -C "$main" rev-parse --show-toplevel 2>/dev/null) == "$main" ]] || finish 2 "no main checkout beside $common"
git -C "$main" show-ref --verify --quiet refs/heads/main || finish 2 "this repo has no branch main"
state_for "$main"

if [[ $mode == check ]]; then
    check_here
else
    [[ $branch != main ]] || finish 2 "main is what branches land on"
    cd "$main"
    init_record
    wait_for_agent
    take_landing_lock
    land
fi
