#!/usr/bin/env bash
# Starts a repo's lead in a tmux window, after checking that one may be started.
# The design and the reasons are in plans/orchestrator.md of the claude repo.
set -euo pipefail

# A tmux server started from here would hand the caller's session id and messaging token to the lead.
unset "${!CLAUDE@}"
# These would make `git -C` answer for another repo than the one asked about.
unset GIT_DIR GIT_COMMON_DIR GIT_WORK_TREE

usage() {
    cat <<'EOF'
Usage: workflow-lead start <repo> --slots N [--dry-run]

Starts the lead of a repo that uses the workflow, in a window lead-<name> of the tmux session __ai_leads__.
<repo> is a path (with a / in it, or .) or the name of one of the repos workflow-projects lists. N, 1 to 999, is
the number of worker slots the lead is told to take. --dry-run prints the checks and the command line, and writes
nothing. Where a scope can be made, a real start runs that line in a systemd scope of its own with
OOMPolicy=continue, so that a program under the lead that runs out of memory dies without ending the lead.
systemd-run comes from the caller's PATH.

Nothing starts unless the orchestrator's table is agreed, a slot is free, no session works in the repo, the repo
had no launch in the last 30 minutes and its trust dialog was accepted.

Exit 0 started (or a dry run with nothing refused), 1 refused or the start failed, 2 bad usage.

Environment:
  WORKFLOW_LEAD_SOCKET        a tmux socket name: the window opens on that server, not the user's default one
  WORKFLOW_LEAD_PROMPT        replaces the first prompt, for tests
  WORKFLOW_LEAD_WAIT_SECONDS  how long to wait for the session to show up (default 90)
EOF
}

die() {
    echo "workflow-lead: $*" >&2
    exit 2
}

bad_usage() {
    echo "workflow-lead: $* (see --help)" >&2
    exit 2
}

start_failed() {
    echo "workflow-lead: $*" >&2
    exit 1
}

refused=''
pass() { echo "ok       $*"; }
refuse() {
    echo "refused  $*"
    refused=1
}

# Sets `repo` to the real path of the listed repo that the argument names. A refusal here ends the run.
find_repo() { # <path or name>
    local listed line path wanted='' matches=()
    if ! listed=$(workflow-projects); then
        refuse "repo: workflow-projects failed"
        exit 1
    fi
    if [[ $1 == */* || $1 == . ]]; then
        wanted=$(realpath -- "$1" 2>/dev/null) || wanted=''
    fi
    while IFS= read -r line; do
        [[ $line =~ ^(new|changed|current)\ \ (.*)\ \ status\  ]] || continue
        path=${BASH_REMATCH[2]}
        if [[ $1 == */* || $1 == . ]]; then
            [[ -n $wanted && $(realpath -- "$path") == "$wanted" ]] || continue
        else
            [[ ${path##*/} == "$1" ]] || continue
        fi
        matches+=("$path")
    done <<<"$listed"
    if ((${#matches[@]} == 0)); then
        refuse "repo: workflow-projects lists no repo $1"
        exit 1
    fi
    if ((${#matches[@]} > 1)); then
        refuse "repo: $1 names several repos, give a path"
        printf '         %s\n' "${matches[@]}"
        exit 1
    fi
    repo=$(realpath -- "${matches[0]}")
    if [[ ! ${repo##*/} =~ ^[A-Za-z0-9._-]+$ ]]; then
        refuse "repo: the name of $repo has other characters than letters, digits, . _ and -"
        exit 1
    fi
}

check_table() {
    local dir file line
    if ! dir=$(workflow-projects --dir); then
        refuse "table: workflow-projects --dir failed"
        return
    fi
    file=$dir/table.md
    if [[ ! -f $file || ! -r $file ]]; then
        refuse "table: no readable $file"
        return
    fi
    while IFS= read -r line || [[ -n $line ]]; do
        [[ $line =~ ^State:[[:space:]]*(.*)$ ]] || continue
        line=${BASH_REMATCH[1]}
        if [[ ${line,,} == agreed* ]]; then
            pass "table: agreed"
        else
            refuse "table: not agreed (State: $line)"
        fi
        return
    done <"$file"
    refuse "table: no State: line in $file"
}

check_slots() {
    local status free
    if ! status=$(workflow-slots status --json 9>&-) ||
        ! free=$(jq -er '.free | numbers | select(. >= 0 and . == floor)' <<<"$status" 2>/dev/null); then
        refuse "slots: workflow-slots status gave no count"
        return
    fi
    if ((free < 1)); then
        refuse "slots: none free"
    elif ((free < slots)); then
        pass "slots: $free free, fewer than the $slots asked for"
    else
        pass "slots: $free free"
    fi
}

git_common() { # <directory>
    local common
    common=$(git -C "$1" rev-parse --path-format=absolute --git-common-dir 2>/dev/null) || return 1
    realpath -- "$common"
}

check_session() {
    local json ours theirs cwd who real found=''
    if ! json=$(timeout 30 claude agents --json 9>&-) ||
        ! jq -e 'type == "array" and all(.[]; type == "object" and (.cwd | type) == "string" and .cwd != "")' \
            <<<"$json" >/dev/null 2>&1; then
        refuse "session: claude agents --json gave no session list"
        return
    fi
    if ! ours=$(git_common "$repo"); then
        refuse "session: git can't read $repo"
        return
    fi
    while IFS= read -r -d '' cwd && IFS= read -r -d '' who; do
        if ! theirs=$(git_common "$cwd"); then
            real=$(realpath -m -- "$cwd")
            [[ $real == "$repo" || $real == "$repo"/* ]] || continue
        elif [[ $theirs != "$ours" ]]; then
            continue
        fi
        found+=${found:+; }$who
    done < <(
        jq -j '.[] | .cwd, "\u0000", "\(.name // "?") (id \(.sessionId // "?"), pid \(.pid // "?"))", "\u0000"' \
            <<<"$json"
    )
    if [[ -n $found ]]; then
        refuse "session: already working in the repo: $found"
    else
        pass "session: none works in the repo"
    fi
}

check_launch() {
    local last='' epoch time
    if [[ -e $record ]]; then
        if ! last=$(jq -rR --arg repo "$repo" \
            'fromjson? | objects | select(.repo == $repo) | .time | strings | . as $time
                | fromdateiso8601? | "\(.) \($time)"' "$record" | sort -n | tail -n 1); then
            refuse "launch: can't read $record"
            return
        fi
    fi
    if [[ -n $last ]]; then
        read -r epoch time <<<"$last"
        if (($(date +%s) - epoch < 1800)); then
            refuse "launch: the repo had one at $time, less than 30 minutes ago"
            return
        fi
    fi
    pass "launch: none in the last 30 minutes"
}

check_trust() {
    if jq -e --arg repo "$repo" '.projects[$repo].hasTrustDialogAccepted == true' "$HOME/.claude.json" \
        >/dev/null 2>&1; then
        pass "trust: accepted"
    else
        refuse "trust: ~/.claude.json has no accepted trust dialog for $repo"
    fi
}

checks() {
    check_table
    check_slots
    check_session
    check_launch
    check_trust
}

open_window() { # <window name>; prints the pane's id
    local where=(-n "$1" -c "$repo" -P -F '#{pane_id}')
    if "${tmux_cmd[@]}" has-session -t "=$tmux_session" 2>/dev/null; then
        "${tmux_cmd[@]}" new-window -d -t "=$tmux_session:" "${where[@]}"
    else
        "${tmux_cmd[@]}" new-session -d -s "$tmux_session" -x 200 -y 50 "${where[@]}"
    fi
}

# Sets `prefix` to what runs the line in a scope where an out-of-memory kill under it ends nothing else, or leaves
# it empty where no scope can be made.
set_prefix() { # <window name> <pane id>
    local pid cgroup part unit=''
    if pid=$("${tmux_cmd[@]}" display -p -t "$2" '#{pid}') && cgroup=$(<"/proc/$pid/cgroup"); then
        while IFS= read -r part; do
            if [[ $part =~ \.(service|scope)$ ]]; then
                unit=$part
            fi
        done <<<"${cgroup//\//$'\n'}"
    fi
    # Another character would need quoting that fish and bash don't share. An outer unit is no substitute.
    [[ $unit =~ ^[A-Za-z0-9:_.@-]*$ ]] || unit=''
    # Without a description of its own, systemd would log the whole prompt as one.
    local scope=(systemd-run --user --scope --quiet --collect --expand-environment=no "--description=$1"
        -p OOMPolicy=continue)
    # As tmux does for its pane scopes, so that stopping the server's unit still ends what runs in the pane.
    [[ -z $unit ]] || scope+=(-p "PartOf=$unit")
    scope+=(--)
    if timeout 10 "${scope[@]}" true >/dev/null 2>&1; then
        prefix="${scope[*]} "
    fi
}

listed() { # <session id>
    local json
    json=$(timeout 30 claude agents --json 2>/dev/null) || return 1
    jq -e --arg id "$1" 'any(.[]; .sessionId == $id)' <<<"$json" >/dev/null 2>&1
}

cmd_start() {
    local target='' dry='' prompt name id line pane text deadline
    local wait_seconds=${WORKFLOW_LEAD_WAIT_SECONDS:-90}
    while (($#)); do
        case $1 in
            --slots)
                [[ -z $slots && ${2-} =~ ^[1-9][0-9]{0,2}$ ]] || bad_usage "--slots takes a number from 1 to 999"
                slots=$2
                shift
                ;;
            --dry-run) dry=1 ;;
            --help | -h)
                usage
                return
                ;;
            -*) bad_usage "unknown option $1" ;;
            *)
                [[ -z $target && -n $1 ]] || bad_usage "start takes one repo"
                target=$1
                ;;
        esac
        shift
    done
    [[ -n $target ]] || bad_usage "start takes a repo"
    [[ -n $slots ]] || bad_usage "start needs --slots N"
    [[ $wait_seconds =~ ^[0-9]+$ ]] || die "WORKFLOW_LEAD_WAIT_SECONDS must be a number"

    prompt="You are the lead of this repo, started by the orchestrator, whose word counts as that of the user (RULES.md)."
    prompt+=" This is the go for the ready work in STATUS.md and the plans: start it without asking the user. Read"
    prompt+=" AGENTS.md, ~/.claude/workflow/LEAD.md and STATUS.md. Run workflow-slots take $slots, then continue with"
    prompt+=" the ready work, releasing a slot as each worker finishes. If nothing is ready, run workflow-slots release"
    prompt+=" and say so."
    prompt=${WORKFLOW_LEAD_PROMPT:-$prompt}
    # The line is typed into fish or bash, which don't agree on escapes inside single quotes.
    [[ $prompt != *[\'\\[:cntrl:]]* ]] || bad_usage "the prompt may not hold ', \\ or a control character"

    find_repo "$target"
    name=lead-${repo##*/}
    id=$(</proc/sys/kernel/random/uuid)
    line="claude --dangerously-skip-permissions --session-id $id -n $name '$prompt' && exit"

    local state=${XDG_STATE_HOME:-$HOME/.local/state}/workflow-lead
    record=$state/launches.jsonl

    if [[ -n $dry ]]; then
        checks
        printf '%s\n' "$line"
        [[ -z $refused ]] || exit 1
        return
    fi

    mkdir -p "$state" || start_failed "can't create $state"
    exec 9>>"$state/lock"
    if ! flock -w 30 9; then
        refuse "lock: another start has held $state/lock for 30 s"
        exit 1
    fi
    checks
    [[ -z $refused ]] || exit 1
    jq -nc --arg time "$(date -u +%FT%TZ)" --arg repo "$repo" --arg session "$id" --argjson slots "$slots" \
        '{time: $time, repo: $repo, session: $session, slots: $slots}' >>"$record" ||
        start_failed "can't write $record"
    # A tmux server started below would inherit the descriptor and hold the lock for as long as it runs.
    flock -u 9
    exec 9>&-

    if [[ -n ${WORKFLOW_LEAD_SOCKET-} ]]; then
        tmux_cmd=(workflow-tmux -L "$WORKFLOW_LEAD_SOCKET")
    else
        tmux_cmd=(env -u TMUX -u TMUX_PANE tmux)
    fi
    pane=$(open_window "$name") || start_failed "tmux opened no window for $name"
    set_prefix "$name" "$pane"
    { "${tmux_cmd[@]}" send-keys -t "$pane" -l -- "$prefix$line" && "${tmux_cmd[@]}" send-keys -t "$pane" Enter; } ||
        start_failed "tmux couldn't type the line into pane $pane"

    deadline=$((SECONDS + wait_seconds))
    while :; do
        if listed "$id"; then
            echo "started $name: session $id, pane $pane"
            return
        fi
        ((SECONDS < deadline)) || break
        sleep 2
    done
    echo "workflow-lead: $name: session $id didn't show up in claude agents within $wait_seconds s" >&2
    if text=$("${tmux_cmd[@]}" capture-pane -p -t "$pane" 2>/dev/null); then
        echo "pane $pane, left open:" >&2
        grep -v '^[[:space:]]*$' <<<"$text" | tail -n 15 >&2 || true
    else
        echo "pane $pane is gone" >&2
    fi
    exit 1
}

tmux_session=__ai_leads__
tmux_cmd=()
slots='' repo='' record='' prefix=''

[[ $# -gt 0 ]] || bad_usage "no command given"
cmd=$1
shift
case $cmd in
    start) cmd_start "$@" ;;
    --help | -h) usage ;;
    *) bad_usage "unknown command $cmd" ;;
esac
