#!/usr/bin/env bash
# Checks workflow-lead against repos, state, a tmux directory and a fake claude of its own, never the real ones.
# Usage: lead-test.sh <workflow-lead> [oom]. `oom` runs only the check that a lead outlives a child that runs out of
# memory, which needs a systemd user session and uses 64 MB in scopes of its own.
# shellcheck disable=SC2016,SC2329
set -euo pipefail

lead=$(realpath "$1")
tmp=$(realpath "$(mktemp -d)")
mode=${2-}
real_runtime=${XDG_RUNTIME_DIR-}
unset "${!CLAUDE@}" "${!WORKFLOW_@}" "${!GIT_@}" TMUX TMUX_PANE
export HOME=$tmp/home XDG_RUNTIME_DIR=$tmp/run XDG_STATE_HOME=$tmp/state TMUX_TMPDIR=$tmp/tmux TZ=UTC
export WORKFLOW_REPOS_DIR=$tmp/repos WORKFLOW_NOTES_DIR=$tmp/repos/notes WORKFLOW_ORCHESTRATOR_DIR=$tmp/data
export WORKFLOW_SLOTS_SETTINGS=$tmp/slots.toml
# tmux falls back to /tmp, where the user's server is, when TMUX_TMPDIR doesn't exist.
mkdir "$HOME" "$XDG_RUNTIME_DIR" "$TMUX_TMPDIR" "$WORKFLOW_REPOS_DIR" "$WORKFLOW_ORCHESTRATOR_DIR" \
    "$tmp/bin" "$tmp/fake"
cd "$tmp"

default_sock=$TMUX_TMPDIR/tmux-$(id -u)/default
named_sock=$TMUX_TMPDIR/tmux-$(id -u)/leads
kill_servers() {
    local sock
    for sock in "$default_sock" "$named_sock"; do
        [[ ! -S $sock ]] || tmux -S "$sock" kill-server 2>/dev/null || true
        rm -f -- "$sock"
    done
}
# The scopes of `oom` that are known to be this run's.
scopes=()
finish() {
    local scope
    kill_servers
    for scope in "${scopes[@]}"; do
        systemctl --user stop "$scope" 2>/dev/null || true
    done
    rm -rf -- "${tmp:?}"
}
trap finish EXIT

fail() {
    echo "FAILED: $*" >&2
    exit 1
}
ok() { echo "ok: $*"; }
expect() { # <what> <got> <want>
    [[ $2 == "$3" ]] || fail "$1: got '$2', wanted '$3'"
}

bash=$(command -v bash)
fake=$tmp/fake
cat >"$tmp/bin/claude" <<EOF
#!$bash
set -euo pipefail
fake=$fake
EOF
cat >>"$tmp/bin/claude" <<'EOF'
if [[ $* == "agents --json" ]]; then
    cat "$fake/agents.json"
    exit
fi
id='' name='' args=("$@")
for ((i = 0; i < ${#args[@]}; i++)); do
    case ${args[i]} in
        --session-id) id=${args[i + 1]} ;;
        -n) name=${args[i + 1]} ;;
    esac
done
[[ -n $id ]] || exit 3
printf '%s\n' "$@" >"$fake/args"
pwd -P >"$fake/dir"
printf '%s' "${!CLAUDE@}" >"$fake/env"
echo $$ >"$fake/pid"
if [[ -e $fake/quit ]]; then exit 0; fi
if [[ -e $fake/silent ]]; then
    echo "fake claude: cannot start"
    exec sleep 600
fi
jq --arg cwd "$PWD" --arg id "$id" --arg name "$name" --argjson pid $$ \
    '. + [{cwd: $cwd, sessionId: $id, pid: $pid, name: $name}]' "$fake/agents.json" >"$fake/agents.new"
mv "$fake/agents.new" "$fake/agents.json"
if [[ -e $fake/hog ]]; then
    for ((i = 0; i < 600; i++)); do
        [[ ! -e $fake/go ]] || break
        sleep 0.1
    done
    cgroup=$(</proc/self/cgroup)
    # Never without the limit, whatever the test believes it has set.
    [[ -e $fake/go && $(<"/sys/fs/cgroup${cgroup#0::}/memory.max") == 67108864 ]] || exit 4
    got=0
    (
        ulimit -v 1000000
        exec tail /dev/zero
    ) || got=$?
    echo "$got" >"$fake/child"
fi
exec sleep 600
EOF
# tmux starts its shell as a login shell, whose profile may put a real claude before the fake one.
cat >"$tmp/bin/pane-shell" <<EOF
#!$bash
PATH=$tmp/bin:\$PATH exec $bash --noprofile --norc -i
EOF
chmod +x "$tmp/bin/claude" "$tmp/bin/pane-shell"
# Only `oom` may reach the user's manager: the fake makes no scope unless a case asks it to.
if [[ $mode != oom ]]; then
    cat >"$tmp/bin/systemd-run" <<EOF
#!$bash
fake=$fake
EOF
    cat >>"$tmp/bin/systemd-run" <<'EOF'
[[ -e $fake/scopes ]] || exit 1
printf '%s\n' call "$@" >>"$fake/systemd-run"
while [[ $1 != -- ]]; do shift; done
shift
exec "$@"
EOF
    chmod +x "$tmp/bin/systemd-run"
fi
export PATH=$tmp/bin:$PATH SHELL=$tmp/bin/pane-shell

repos=$WORKFLOW_REPOS_DIR
repo() { # <directory under the repos>
    git init -q "$repos/$1"
    git -C "$repos/$1" -c user.name=t -c user.email=t@t commit -q --allow-empty -m start
    echo status >"$repos/$1/STATUS.md"
    echo '@~/.claude/workflow/RULES.md' >"$repos/$1/AGENTS.md"
}
repo demo
repo other
repo twin
repo group/twin
repo 'bad name'
demo=$repos/demo

table=$WORKFLOW_ORCHESTRATOR_DIR/table.md
record=$XDG_STATE_HOME/workflow-lead/launches.jsonl
lock=$XDG_STATE_HOME/workflow-lead/lock

reset() {
    kill_servers
    rm -rf -- "${XDG_STATE_HOME:?}"
    rm -f -- "${fake:?}"/*
    echo '[]' >"$fake/agents.json"
    printf '# table\nState: AGREED (today)\nState: DRAFT\n' >"$table"
    echo 'cap = 8' >"$WORKFLOW_SLOTS_SETTINGS"
    jq -n --arg repo "$demo" '{projects: {($repo): {hasTrustDialogAccepted: true}}}' >"$HOME/.claude.json"
}

status=0 out='' err=''
run() { # <args...>
    status=0
    out=$("$lead" "$@" 2>"$tmp/err") || status=$?
    err=$(<"$tmp/err")
}
no_server() { # <what>
    [[ ! -S $default_sock && ! -S $named_sock ]] || fail "$1: a tmux server was started"
}
# One refusal and no other, with nothing recorded or started.
refused() { # <what> <pattern>
    run start demo --slots 2
    expect "$1: exit" "$status" 1
    expect "$1: refusals" "$(grep -c '^refused  ' <<<"$out")" 1
    grep -qE "^refused  $2" <<<"$out" || fail "$1: $out"
    [[ ! -s $record ]] || fail "$1: recorded"
    no_server "$1"
    ok "refused: $1"
}

# The last part of a process's cgroup that names a unit.
unit_of() { # <pid>
    tr / '\n' <"/proc/$1/cgroup" | grep -E '^[A-Za-z0-9:_.@-]+\.(service|scope)$' | tail -n 1
}
# A zombie has ended.
alive() { # <pid>
    [[ -e /proc/$1/status ]] && ! grep -q '^State:[[:space:]]*Z' "/proc/$1/status" 2>/dev/null
}
gone() { ! alive "$1"; }
wait_for() { # <seconds> <what> <command...>
    local end=$((SECONDS + $1)) what=$2
    shift 2
    until "$@"; do
        ((SECONDS < end)) || fail "$what"
        sleep 0.1
    done
}
limited() { # <pid> <scope>
    local cgroup dir
    cgroup=$(<"/proc/$1/cgroup")
    dir=/sys/fs/cgroup${cgroup#0::}
    [[ $dir == */"$2" ]] || fail "process $1 isn't in $2: $cgroup"
    expect "$2: memory.max" "$(<"$dir/memory.max")" 67108864
    expect "$2: memory.swap.max" "$(<"$dir/memory.swap.max")" 0
}

if [[ $mode == oom ]]; then
    # systemd-run and systemctl find the user's manager through the runtime directory.
    ln -s "$real_runtime/systemd" "$real_runtime/bus" "$XDG_RUNTIME_DIR/"

    reset
    touch "$fake/hog"
    WORKFLOW_LEAD_SOCKET=leads WORKFLOW_LEAD_WAIT_SECONDS=30 run start demo --slots 1
    expect "start ($out $err)" "$status" 0
    pid=$(<"$fake/pid")
    scope=$(unit_of "$pid")
    # Without a scope of its own the fake claude is in one of the user's, which must not be limited or stopped.
    [[ $scope == run-*.scope && $scope != "$(unit_of $$)" &&
        $(systemctl --user show -p Description --value "$scope") == lead-demo ]] ||
        fail "the fake claude got no scope of its own: $scope"
    scopes+=("$scope")
    expect "the scope's policy" "$(systemctl --user show -p OOMPolicy --value "$scope")" continue
    server=$(tmux -S "$named_sock" display -p -t =__ai_leads__: '#{pid}')
    expect "the scope's PartOf" "$(systemctl --user show -p PartOf --value "$scope")" "$(unit_of "$server")"
    ok "the lead runs in $scope"

    systemctl --user set-property --runtime "$scope" MemoryMax=64M MemorySwapMax=0
    limited "$pid" "$scope"
    touch "$fake/go"
    wait_for 60 "the child didn't end" test -s "$fake/child"
    expect "the child's status" "$(<"$fake/child")" 137
    sleep 3
    alive "$pid" || fail "the lead ended with its child"
    ok "continue: the child is killed and the lead lives on"

    rm -f -- "$fake/pid" "$fake/go" "$fake/child"
    stop=lead-test-$$-stop.scope
    scopes+=("$stop")
    systemd-run --user --scope --quiet --collect --unit="$stop" -p OOMPolicy=stop -p MemoryMax=64M \
        -p MemorySwapMax=0 -- claude --session-id stop -n stop >"$tmp/stop.out" 2>&1 &
    wait_for 10 "no fake claude under OOMPolicy=stop" test -s "$fake/pid"
    stopped=$(<"$fake/pid")
    limited "$stopped" "$stop"
    alive "$stopped" || fail "the fake claude under OOMPolicy=stop ended early"
    touch "$fake/go"
    wait_for 10 "stop: the parent outlived its child" gone "$stopped"
    ok "stop: the parent ends with its child"

    alive "$pid" || fail "the lead ended early"
    tmux -S "$named_sock" kill-server
    wait_for 10 "the lead outlived its tmux server" gone "$pid"
    ok "killing the tmux server ends the lead"
    echo "the memory check passed"
    exit
fi

reset
echo 'State: DRAFT, not agreed' >"$table"
refused "a draft table" "table: not agreed"
rm "$table"
refused "no table" "table: no readable"
echo 'agreed' >"$table"
refused "a table without a State line" "table: no State: line"

reset
echo 'cap = 0' >"$WORKFLOW_SLOTS_SETTINGS"
refused "no free slot" "slots: none free"

session() { # <cwd>
    jq -n --arg cwd "$1" '[{cwd: $cwd, sessionId: "sid-1", pid: 4242, name: "busy"}]' >"$fake/agents.json"
}
named='session: already working in the repo: busy \(id sid-1, pid 4242\)$'
reset
session "$demo"
refused "a session at the root" "$named"
git -C "$demo" worktree add -q "$tmp/outside" 2>/dev/null
session "$tmp/outside"
refused "a session in a worktree outside the repo" "$named"
session "$demo/deleted/deeper"
refused "a session in a deleted directory under the repo" "$named"
echo 'not json' >"$fake/agents.json"
refused "an unreadable session list" "session: claude agents --json gave no session list"
rm "$fake/agents.json"
refused "a failing session list" "session: claude agents --json gave no session list"
session "$repos/other"
run start demo --slots 2 --dry-run
expect "a session in another repo" "$status" 0
ok "a session elsewhere doesn't refuse"

reset
mkdir -p "${record%/*}"
printf 'not json\n{"time":"%s","repo":"%s","session":"x","slots":1}\n' "$(date -u +%FT%TZ)" "$demo" >"$record"
run start demo --slots 2
expect "recent launch: exit" "$status" 1
grep -qE '^refused  launch: the repo had one at ' <<<"$out" || fail "recent launch: $out"
expect "recent launch: record" "$(wc -l <"$record")" 2
no_server "recent launch"
ok "refused: a recent launch"

reset
echo '{"projects":{}}' >"$HOME/.claude.json"
refused "no trust" "trust: "
rm "$HOME/.claude.json"
refused "no .claude.json" "trust: "

reset
run start absent --slots 1
expect "unknown name" "$status $out" "1 refused  repo: workflow-projects lists no repo absent"
run start "$tmp/outside" --slots 1
expect "unlisted path" "$status" 1
run start twin --slots 1
expect "ambiguous name" "$status" 1
expect "ambiguous name: list" "$out" "refused  repo: twin names several repos, give a path
         $repos/group/twin
         $repos/twin"
run start 'bad name' --slots 1
expect "bad repo name" "$status" 1
grep -q '^refused  repo: the name of ' <<<"$out" || fail "bad repo name: $out"
[[ ! -e $XDG_STATE_HOME/workflow-lead ]] || fail "a repo refusal created the state directory"
no_server "repo refusals"
ok "unknown, ambiguous and bad names"

mkdir "$demo/sub"
for arg in "$demo" repos/demo "$demo/sub/.."; do
    run start "$arg" --slots 2 --dry-run
    expect "path $arg" "$status" 0
done
status=0
(cd "$demo" && "$lead" start . --slots 2 --dry-run >/dev/null) || status=$?
expect "path ." "$status" 0
ok "a path argument"

default_prompt() { # <slots>
    echo "You are the lead of this repo, started by the orchestrator, whose word counts as that of the user (RULES.md)." \
        "This is the go for the ready work in STATUS.md and the plans: start it without asking the user. Read" \
        "AGENTS.md, ~/.claude/workflow/LEAD.md and STATUS.md. Run workflow-slots take $1, then continue with the" \
        "ready work, releasing a slot as each worker finishes. If nothing is ready, run workflow-slots release and" \
        "say so."
}
uuid='[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}'

reset
echo 'cap = 1' >"$WORKFLOW_SLOTS_SETTINGS"
run start demo --slots 3 --dry-run
expect "dry run exit" "$status" 0
expect "dry run checks" "$(head -n 5 <<<"$out")" "ok       table: agreed
ok       slots: 1 free, fewer than the 3 asked for
ok       session: none works in the repo
ok       launch: none in the last 30 minutes
ok       trust: accepted"
line=$(tail -n 1 <<<"$out")
[[ $line =~ ^claude\ --dangerously-skip-permissions\ --session-id\ $uuid\ -n\ lead-demo\  ]] || fail "dry run line: $line"
expect "dry run prompt" "${line#* -n lead-demo }" "'$(default_prompt 3)' && exit"
[[ ! -e $XDG_STATE_HOME ]] || fail "a dry run created the state directory"
no_server "dry run"
rm "$table"
run start demo --slots 3 --dry-run
expect "dry run with a refusal" "$status" 1
grep -q '^claude --dangerously-skip-permissions ' <<<"$out" || fail "no line in a refused dry run: $out"
[[ ! -e $XDG_STATE_HOME ]] || fail "a refused dry run created the state directory"
ok "dry run"

windows() { tmux -S "$1" list-windows -t =__ai_leads__ -F '#{window_name}'; }

reset
CLAUDE_CODE_SESSION_ID=caller CLAUDECODE=1 TMUX=$tmp/bogus,1,0 WORKFLOW_LEAD_WAIT_SECONDS=30 run start demo --slots 2
expect "start exit ($out $err)" "$status" 0
[[ $(tail -n 1 <<<"$out") =~ ^started\ lead-demo:\ session\ ($uuid),\ pane\ %[0-9]+$ ]] || fail "start: $out"
id=${BASH_REMATCH[1]}
expect "arguments" "$(<"$fake/args")" "--dangerously-skip-permissions
--session-id
$id
-n
lead-demo
$(default_prompt 2)"
expect "directory" "$(<"$fake/dir")" "$demo"
expect "CLAUDE variables in the lead" "$(<"$fake/env")" ""
expect "record" "$(jq -c '[.repo, .session, .slots, (.time | fromdateiso8601 | type)]' "$record")" \
    "[\"$demo\",\"$id\",2,\"number\"]"
expect "window" "$(windows "$default_sock")" lead-demo
expect "size" "$(tmux -S "$default_sock" display -p -t =__ai_leads__: '#{window_width}x#{window_height}')" 200x50
flock -n "$lock" true || fail "the lock is still held"
ok "start"

echo '[]' >"$fake/agents.json"
run start demo --slots 2
expect "second start" "$status" 1
expect "second start: refusals" "$(grep '^refused' <<<"$out" | cut -d ' ' -f 1,3)" "refused launch:"
expect "second start: record" "$(wc -l <"$record")" 1
ok "a second start is refused by the record"

jq -c --arg time "$(date -u -d '31 minutes ago' +%FT%TZ)" '.time = $time' "$record" >"$tmp/record"
cp "$tmp/record" "$record"
WORKFLOW_LEAD_WAIT_SECONDS=30 run start demo --slots 2
expect "start after 30 minutes ($out $err)" "$status" 0
expect "windows" "$(windows "$default_sock")" "lead-demo
lead-demo"
expect "record lines" "$(wc -l <"$record")" 2
ok "allowed once the record is old, in the existing tmux session"

reset
WORKFLOW_LEAD_SOCKET=leads WORKFLOW_LEAD_PROMPT='Reply with ready.' WORKFLOW_LEAD_WAIT_SECONDS=30 \
    run start demo --slots 1
expect "start on a named socket ($out $err)" "$status" 0
expect "replaced prompt" "$(tail -n 1 "$fake/args")" "Reply with ready."
[[ ! -S $default_sock ]] || fail "the default server was started"
expect "named window" "$(windows "$named_sock")" lead-demo
flock -n "$lock" true || fail "the lock is still held"
ok "a named socket and another prompt"

reset
touch "$fake/scopes"
run start demo --slots 2 --dry-run
expect "dry run exit" "$status" 0
[[ ! -e $fake/systemd-run ]] || fail "a dry run ran systemd-run"
WORKFLOW_LEAD_SOCKET=leads WORKFLOW_LEAD_WAIT_SECONDS=30 run start demo --slots 2
expect "start in a scope ($out $err)" "$status" 0
[[ $(tail -n 1 <<<"$out") =~ ^started\ lead-demo:\ session\ ($uuid), ]] || fail "start in a scope: $out"
arguments="--dangerously-skip-permissions
--session-id
${BASH_REMATCH[1]}
-n
lead-demo
$(default_prompt 2)"
options="call
--user
--scope
--quiet
--collect
--expand-environment=no
--description=lead-demo
-p
OOMPolicy=continue"
# The server's cgroup is this script's, and a build sandbox may show none that names a unit.
if unit_of $$ >/dev/null; then
    options+="
-p
PartOf=unit"
fi
expect "systemd-run's calls" \
    "$(sed -E 's/^PartOf=[A-Za-z0-9:_.@-]+\.(service|scope)$/PartOf=unit/' "$fake/systemd-run")" \
    "$options
--
true
$options
--
claude
$arguments"
expect "arguments in a scope" "$(<"$fake/args")" "$arguments"
ok "the lead starts in a scope where one can be made"

reset
touch "$fake/silent"
WORKFLOW_LEAD_SOCKET=leads WORKFLOW_LEAD_WAIT_SECONDS=4 run start demo --slots 1
expect "silent claude: exit" "$status" 1
grep -q "didn't show up" <<<"$err" || fail "silent claude: $err"
grep -q '^fake claude: cannot start$' <<<"$err" || fail "no pane text: $err"
expect "silent claude: pane left open" "$(windows "$named_sock")" lead-demo
ok "a claude that never lists itself"

reset
touch "$fake/quit"
WORKFLOW_LEAD_SOCKET=leads WORKFLOW_LEAD_WAIT_SECONDS=4 run start demo --slots 1
expect "quitting claude: exit" "$status" 1
grep -qE '^pane %[0-9]+ is gone$' <<<"$err" || fail "gone pane: $err"
ok "a pane that is gone"

reset
for args in "" "bogus" "start" "start demo" "start --slots 1" "start demo --slots" "start demo --slots 0" \
    "start demo --slots x" "start demo --slots 1000" "start demo --slots 1 --slots 2" "start demo other --slots 1" \
    "start demo --slots 1 --bogus"; do
    # shellcheck disable=SC2086
    run $args
    expect "exit for '$args'" "$status" 2
    grep -q '^workflow-lead: ' <<<"$err" || fail "no message for '$args'"
done
for prompt in "it's" 'a\b' $'two\nlines' $'a\tb'; do
    WORKFLOW_LEAD_PROMPT=$prompt run start demo --slots 1 --dry-run
    expect "exit for the prompt $prompt" "$status" 2
done
WORKFLOW_LEAD_WAIT_SECONDS=soon run start demo --slots 1
expect "exit for a bad wait" "$status" 2
[[ ! -e $XDG_STATE_HOME ]] || fail "bad usage created the state directory"
no_server "bad usage"
run --help
[[ $status == 0 && $out == "Usage: workflow-lead"* ]] || fail "--help"
ok "bad usage exits 2"

echo "all lead tests passed"
