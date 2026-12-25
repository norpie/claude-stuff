#!/usr/bin/env bash
# Checks workflow-overview against stand-ins for everything it reads, never the real machine.
# Usage: overview-test.sh <workflow-overview>
# shellcheck disable=SC2016
set -euo pipefail

overview=$(realpath "$1")
tmp=$(mktemp -d)
trap 'rm -rf -- "${tmp:?}"' EXIT
export HOME=$tmp/home XDG_RUNTIME_DIR=$tmp/run XDG_STATE_HOME=$tmp/state TZ=UTC
export WORKFLOW_REPOS_DIR=$tmp/repos WORKFLOW_NOTES_DIR=$tmp/repos/notes WORKFLOW_ORCHESTRATOR_DIR=$tmp/data
export WORKFLOW_OVERVIEW_BIN=$tmp/bin WORKFLOW_OVERVIEW_PROC=$tmp/proc WORKFLOW_OVERVIEW_SHM=$tmp/shm
# So that a busy machine fails no part.
export WORKFLOW_OVERVIEW_PART_SECONDS=120
export GIT_CONFIG_GLOBAL=$tmp/gitconfig GIT_CONFIG_NOSYSTEM=1
export WORKFLOW_OVERVIEW_SYSTEM=$tmp/system
unset WORKFLOW_OVERVIEW_INSTALLED XDG_CONFIG_HOME
start=$(date -d '2026-03-04 12:00' +%s)
clock() { export WORKFLOW_OVERVIEW_NOW=$((start + $1 * 60)); } # <minutes>

fail() {
    echo "FAILED: $*" >&2
    exit 1
}
ok() { echo "ok: $*"; }
has() { # <what> <text> <pattern>
    grep -qE -- "$3" <<<"$2" || fail "$1: no '$3' in:
$2"
}
hasnt() {
    ! grep -qE -- "$3" <<<"$2" || fail "$1: '$3' in:
$2"
}
silent() { # <what>
    local got
    got=$("$overview" --new 2>&1) || fail "$1: --new failed: $got"
    [[ -z $got ]] || fail "$1: --new printed: $got"
}
# Exactly one line is new, and it matches; it stays new until --seen has shown it.
one_new() { # <what> <pattern>
    local got
    got=$("$overview" --new 2>&1)
    [[ $(wc -l <<<"$got") == 1 ]] || fail "$1: wanted one new line, got: $got"
    has "$1" "$got" "$2"
    [[ $("$overview" --new) == "$got" ]] || fail "$1: a second --new differs"
    got=$("$overview" --seen)
    has "$1, --seen" "$got" "^new since"
    has "$1, --seen" "$got" "^  $2"
    silent "$1, once seen"
    ok "$1"
}

mkdir -p "$HOME/.claude/sessions" "$tmp"/{run/workflow-locks,state/claude-usage,repos,data,bin,proc/pressure,panes,answers,shm}
git_email() { # [<email>]
    printf '[user]\nname=t\n%s\n[init]\ndefaultBranch=main\n' "${1:+email=$1}" >"$GIT_CONFIG_GLOBAL"
}
git_email t@example.org

# Each stand-in prints its file in answers/, or fails when there is none.
stand_in() { # <command> <answer file, a shell word>
    printf '#!%s\ncat "%s/answers/"%s 2>/dev/null\n' "$BASH" "$tmp" "$2" >"$tmp/bin/$1"
    chmod +x "$tmp/bin/$1"
}
stand_in workflow-slots slots
stand_in workflow-checkin checkin
stand_in workflow-projects projects
stand_in nproc nproc
stand_in df '"df$([[ ${!#} != "$WORKFLOW_OVERVIEW_SHM" ]] || echo .shm)"'
stand_in systemctl '"$(if [[ $2 == show ]]; then echo "pid.$3"; elif [[ $1 == --user ]]; then echo syncthing.user; else echo syncthing.system; fi)"'
printf '#!%s\nfor id; do :; done\ncat "%s/panes/$id"\n' "$BASH" "$tmp" >"$tmp/bin/tmux"
chmod +x "$tmp/bin/tmux"

slots() { # <cap> <coexist's> <media's>
    jq -n --argjson cap "$1" --argjson c "$2" --argjson m "$3" '{cap: $cap, taken: ($c + $m), free: ($cap - $c - $m), holders:
        [{repo: "/r/coexist", session: "s1", count: $c}, {repo: "/r/media", session: "s2", count: $m}]
        | map(select(.count > 0) + {since: "2026-03-04T10:00:00Z", pid: 1})}' >"$tmp/answers/slots"
}
process() { # <pid> <start ticks> <comm> [<child>] ; its command line is read from stdin
    mkdir -p "$tmp/proc/$1/task/$1"
    echo "$1 ($3) S 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 $2 0 0" >"$tmp/proc/$1/stat"
    echo "$3" >"$tmp/proc/$1/comm"
    printf '%s' "${4-}" >"$tmp/proc/$1/task/$1/children"
    tr '\n' '\0' >"$tmp/proc/$1/cmdline"
}
session() { # <pid> <repo> <status> <minute it changed> [<agent>]
    [[ -e $tmp/proc/$1 ]] || process "$1" 500 claude </dev/null
    jq -ncj --argjson pid "$1" --arg cwd "/r/$2" --arg status "$3" --argjson at "$(((start + $4 * 60) * 1000 + 123))" --arg agent "${5-}" \
        '{pid: $pid, procStart: "500", name: "\($cwd) work", cwd: $cwd, status: $status, statusUpdatedAt: $at,
          tmux: "__ai_leads__:@\($pid).%\($pid)"}
         + if $agent == "" then {} else {agent: $agent} end + if $status == "waiting" then {waitingFor: "dialog open"} else {} end' \
        >"$HOME/.claude/sessions/$1.json"
}
rule=────────────────────
pane() { # <pid> <lines above the input box...>
    local pid=$1
    shift
    printf '%s\n' "$@" "$rule" '❯ is that all?' "$rule" '  -- INSERT -- ⏵⏵ bypass permissions on' '  ● main' >"$tmp/panes/%$pid"
}
# jupiter's.
mem_total=65563104
machine() { # <load> <cpu pressure> <memory GB> <disk GB> [<I/O pressure>]
    echo "$1.50 $1.20 $1.10 3/900 77" >"$tmp/proc/loadavg"
    printf 'some avg10=5.00 avg60=9.00 avg300=%s.00 total=1\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n' "$2" \
        >"$tmp/proc/pressure/cpu"
    printf 'some avg10=7.00 avg60=9.00 avg300=%s.00 total=1\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n' "${5:-20}" \
        >"$tmp/proc/pressure/io"
    printf 'MemTotal: %s kB\nMemAvailable: %s kB\n' "$mem_total" $(($3 * 1048576 + 1000)) >"$tmp/proc/meminfo"
    printf 'Avail\n %sG\n' "$4" >"$tmp/answers/df"
}
shm() { # <GB used>
    printf 'Used\n %sK\n' $(($1 * 1048576 + 1000)) >"$tmp/answers/df.shm"
}
shm 0
usage() { # <weekly percent> <its reset> [<fetched>]
    jq -n --argjson percent "$1" --arg resets "$2" --arg fetched "${3:-2026-03-04T12:00:00.123Z}" '{snapshot: {fetched_at: $fetched,
        limits: [{kind: "session", group: "session", label: "Session", percent: 99, resets_at: null},
            {kind: "weekly_all", group: "weekly", label: "Weekly", model: null, percent: $percent, resets_at: $resets}]},
        forecasts: {weekly_all: {pace_per_hour: 5.26}}}' >"$XDG_STATE_HOME/claude-usage/state.json"
}
memory() { # <pid> <parent> <VmRSS GB> <RssAnon GB> <RssShmem GB>
    sed -i "s/) S [0-9]*/) S $2/" "$tmp/proc/$1/stat"
    printf 'Name:\tx\nVmRSS:\t%s kB\nRssAnon:\t%s kB\nRssFile:\t0 kB\nRssShmem:\t%s kB\n' \
        $(($3 * 1048576)) $(($4 * 1048576)) $(($5 * 1048576)) >"$tmp/proc/$1/status"
}
lock_record() { # <file> <pid> <options and command> <minutes ago>
    printf '%s\n' "$2" "$(awk '{ print $22 }' "$tmp/proc/$2/stat")" "media (worktree agent-abc)" "media work" "2026-03-04 11:00:00" "$3" \
        >"$XDG_RUNTIME_DIR/workflow-locks/$1"
    touch -d "@$((WORKFLOW_OVERVIEW_NOW - $4 * 60))" "$XDG_RUNTIME_DIR/workflow-locks/$1"
}

git init -q "$tmp/remote" --bare
git init -q "$WORKFLOW_NOTES_DIR"
notes() { git -C "$WORKFLOW_NOTES_DIR" "$@"; }
commit() { # <repo directory> <minute> <subject>
    GIT_AUTHOR_DATE="@$((start + $2 * 60)) +0000" GIT_COMMITTER_DATE="@$((start + $2 * 60)) +0000" \
        git -C "$1" commit -q --allow-empty -m "$3"
}
commit "$WORKFLOW_NOTES_DIR" -300 "docs: first"
notes remote add origin "$tmp/remote"
notes push -q -u origin main
git init -q "$tmp/repos/coexist"
commit "$tmp/repos/coexist" -180 "feat: old one"
commit "$tmp/repos/coexist" -20 "feat: landed lately"

clock 0
echo "1000000.00 1.00" >"$tmp/proc/uptime"
slots 14 2 1
: >"$tmp/answers/checkin"
printf '%s\n' "current  $tmp/repos/coexist  status x  read y" "gone  $tmp/data/projects/x.md" >"$tmp/answers/projects"
echo 24 >"$tmp/answers/nproc"
echo inactive >"$tmp/answers/syncthing.system"
echo inactive >"$tmp/answers/syncthing.user"
session 11 orchestrator busy 0 orchestrator
session 12 media busy 0
session 13 coexist shell -5
pane 12 '● Shall I land it?' '  More text.' '✻ Thinking… (4s · 1k tokens)'
pane 13 '● It landed.' '✻ Baked for 3s · done 11:55 AM'
machine 50 30 40 300
usage 30 2026-03-09T23:00:00Z

# Before any look.
[[ $("$overview" --new) == "no last look is recorded"* ]] || fail "--new without a record is silent"
got=$("$overview")
[[ ! -e $XDG_RUNTIME_DIR/workflow-overview ]] || fail "the plain view recorded a look"
has "slots" "$got" '^slots: 3 of 14 taken, 11 free$'
has "slots" "$got" '^  coexist 2 since 10:00, media 1 since 10:00$'
has "sessions" "$got" '^  media \(/r/media work\): working 0m$'
has "sessions" "$got" '^  coexist \(/r/coexist work\): only background work 5m$'
hasnt "the orchestrator itself" "$got" 'orchestrator'
has "machine" "$got" 'load 50.50 50.20 50.10 on 24 cores, CPU pressure 5% now, 30% over 5 min, I/O pressure 7% now, 20% over 5 min, 40 GB memory available, 300 GB disk free'
has "landings" "$got" '^landings since 11:00:$'
has "landings" "$got" '^  coexist 1: 11:40 [0-9a-f]+ feat: landed lately$'
has "landings since" "$("$overview" --since 08:00)" '^  coexist 2: '
has "a time still to come is yesterday's" "$("$overview" --since 13:00)" '^  coexist 2: '
has "notes" "$got" '^notes: 0 commits not pushed, 0 files uncommitted$'
has "syncthing" "$got" '^syncthing \(user\): inactive$'
has "usage" "$got" '^usage: Session 99%; Weekly 30%, 5.3% an hour$'
hasnt "all parts read" "$got" "can't"
"$overview" --seen >/dev/null
silent "right after a look"
has "nothing new" "$("$overview" --seen)" '^nothing new since 12:00$'
ok "the whole view, and no news after a look"

# What moves without being news.
clock 2
machine 143 79 13 290
usage 84 2026-03-09T22:59:59.700Z
commit "$tmp/repos/coexist" 1 "feat: another"
commit "$WORKFLOW_NOTES_DIR" 1 "docs: second"
session 12 media shell 1
: >"$HOME/.claude/sessions/99.json"
process 20 100 workflow-lock </dev/null
lock_record machine.lock.20.holder 20 '--build nix develop -c cargo\ test' 17
silent "ordinary changes"
got=$("$overview")
has "locks" "$got" '^locks: 1 builds and 0 quiet or load runs hold the machine, 0 waiting$'
has "locks" "$got" '^  17m build: media \(abc\): cargo test$'
lock_record machine.lock.20.holder 20 '--quiet bench' 3
lock_record need-gpu.lock.20.waiter 20 '--quiet --need=gpu bench' 2
got=$("$overview")
has "a quiet run" "$got" '0 builds and 1 quiet or load runs hold the machine, 1 waiting'
has "a quiet run" "$got" '^  waiting 2m gpu: '
rm "$XDG_RUNTIME_DIR"/workflow-locks/*
lock_record machine.lock.20.holder 20 '--build x' 1
sed -i '2s/.*/7/' "$XDG_RUNTIME_DIR/workflow-locks/machine.lock.20.holder"
has "a dead holder" "$("$overview")" '^locks: 0 builds'
rm "$XDG_RUNTIME_DIR"/workflow-locks/*
ok "load, landings, commits and builds alone aren't news"

slots 14 3 1
one_new "a lead took a slot" 'slots: coexist holds 3, 10 free'
slots 14 3 0
one_new "a lead gave its slots back" 'slots: media gave its slots back'
slots 20 3 0
one_new "the cap changed" 'slots: the cap is now 20'

session 14 hearth busy 1
pane 14 '● Working on it.'
one_new "a session started" 'session started: hearth \(/r/hearth work\)'
rm -r "$tmp/proc/14"
one_new "a session ended" 'session ended: hearth'

pane 13 '● Two ways to go.' '  Shall I land it now, or wait for the test?' '✻ Baked for 3s · done 11:55 AM' \
    '● Agent "x" is waiting on its own background work · 2m' ''
one_new "a question" 'question: coexist .* asks: Shall I land it now, or wait for the test\?'
has "a question in the view" "$("$overview")" 'coexist .*ASKS: Shall I land it now'
pane 13 '● Asking on the phone.' '● hub - ask (MCP)(question: "May I delete it?")' '✻ Baked for 3s · done 11:55 AM'
one_new "a question by tool" 'question: coexist .* asks: hub - ask .*May I delete it\?'
pane 13 '● Is it done?' '❯ yes' '✻ Baked for 3s · done 11:55 AM'
silent "a question already answered"

session 12 media waiting 2
printf '%s\n' '● Bash(rm x)' "$rule" ' Bash command' '   rm x' ' Do you want to proceed?' ' ❯ 1. Yes' '   2. No' ' Esc to cancel' >"$tmp/panes/%12"
one_new "a permission prompt" 'prompt: media .* shows: Do you want to proceed\?'
rm "$tmp/panes/%12"
one_new "a pane that can't be read, in a waiting session" 'prompt: media .* shows: dialog open'
session 12 media busy 2
one_new "a pane that can't be read" "session: the pane of media .* can't be read"
pane 12 '● Fine.'
silent "a pane that can be read again"

session 12 media idle 2
clock 21
silent "19 minutes idle"
clock 22
one_new "20 minutes idle" 'idle: media .* for 20m'
clock 25
silent "the same idle stretch"

machine 144 79 13 290
one_new "load over the limit" 'load: 144.20 over 5 min, past the limit of 144'
machine 100 79 13 290
silent "load just under the limit again"
machine 95 79 13 290
one_new "load back to calm" 'load: 95.20 over 5 min, back from'
machine 95 80 13 290
one_new "CPU pressure" 'load: CPU pressure 80%'
# A shell under session 12's process runs hog. The files process maps count in its VmRSS only.
process 41 500 bash </dev/null
process 40 500 hog </dev/null
process 42 500 files </dev/null
process 43 500 gone </dev/null
memory 41 12 0 0 0
memory 40 41 6 5 1
memory 42 1 20 2 0
ln -s "$tmp/nowhere" "$tmp/proc/43/status"
ln -s "$HOME/work" "$tmp/proc/40/cwd"
# A record that another process with this pid left.
echo '{"pid": 41, "procStart": "999", "name": "stale"}' >"$HOME/.claude/sessions/41.json"
hog='hog \(pid 40\) with 6 GB, in ~/work, session "/r/media work"'
machine 95 80 10 290
silent "10 GB available"
hasnt "10 GB available, the view" "$("$overview")" 'largest process'
machine 95 80 9 290
has "the largest process in the view" "$("$overview")" "^  largest process: $hog\$"
one_new "memory" "memory: 9 GB available, past the limit of 10; the largest process is $hog\$"
machine 95 80 13 290
silent "13 GB after 9"
hasnt "13 GB, the view" "$("$overview")" 'largest process'
machine 95 80 14 290
one_new "memory back" 'memory: 14 GB available, back from past the limit of 10$'
# A machine with 15 GB has limits of 2 and 3.
mem_total=15728640
machine 95 80 2 290
silent "2 GB available of 15"
machine 95 80 1 290
one_new "memory of 15 GB" "memory: 1 GB available, past the limit of 2; the largest process is $hog\$"
machine 95 80 2 290
silent "2 GB after 1, of 15"
machine 95 80 3 290
one_new "memory of 15 GB back" 'memory: 3 GB available, back from past the limit of 2$'
mem_total=65563104
machine 95 80 14 290
machine 95 80 7 290
rm "$tmp/proc/40/cwd"
has "a folder that can't be read" "$("$overview")" '^  largest process: hog \(pid 40\) with 6 GB, session "/r/media work"$'
rm "$HOME/.claude/sessions/41.json" "$tmp"/proc/4[012]/status
got=$("$overview")
has "no process to name" "$got" '^machine: .* 7 GB memory available'
hasnt "no process to name" "$got" "largest process|can't be read: "
one_new "memory with no process to name" 'memory: 7 GB available, past the limit of 10$'
machine 95 80 7 279
one_new "a fast fall of the disk" 'disk: 279 GB free, 11 less than at the last look'
machine 95 80 7 269
silent "10 GB less"
"$overview" --seen >/dev/null
machine 95 80 7 269 59
silent "I/O pressure under its limit"
machine 95 80 7 269 60
one_new "I/O pressure" 'load: I/O pressure 60% over 5 min, past the limit of 60'
machine 95 80 7 269 45
silent "I/O pressure in the calm band"
machine 95 80 7 269 44
one_new "I/O pressure back" 'load: I/O pressure 44% over 5 min, back from past the limit of 60'
machine 95 80 7 259
"$overview" --seen >/dev/null
# As a record from before these limits is.
forget() { sed -i '/^[a-z]*\t\(disk-early\|io\)\t/d' "$XDG_RUNTIME_DIR/workflow-overview/machine"; }
forget
silent "a record without the new keys, all fine"
"$overview" --seen >/dev/null
silent "the new keys, once recorded"
forget
machine 95 80 7 259 60
one_new "a record without the I/O key, over" 'load: I/O pressure 60% over 5 min, past'
machine 95 80 7 259
"$overview" --seen >/dev/null
machine 95 80 7 250
silent "disk at its first limit"
forget
machine 95 80 7 249
one_new "a record without the disk key, under" 'disk: 249 GB free, past the limit of 250'
machine 95 80 7 269
silent "disk in the first calm band"
machine 95 80 7 270
one_new "disk back over its first limit" 'disk: 270 GB free, back from past the limit of 250'
machine 95 80 7 255
"$overview" --seen >/dev/null
machine 95 80 7 249
one_new "the first disk limit" 'disk: 249 GB free, past the limit of 250'
machine 95 80 7 152
"$overview" --seen >/dev/null
machine 95 80 7 149
one_new "disk under its second limit" 'disk: 149 GB free, past the limit of 150'
machine 95 80 7 170
silent "disk just over its limit"
machine 95 80 7 179
silent "disk in the second calm band"
machine 95 80 7 180
one_new "disk back" 'disk: 180 GB free, back from past the limit of 150'
machine 95 80 7 80
"$overview" --seen >/dev/null
machine 95 80 7 75
silent "disk at its third limit"
machine 95 80 7 74
one_new "disk under its third limit" 'disk: 74 GB free, past the limit of 75'
machine 95 80 7 89
silent "disk in the third calm band"
machine 95 80 7 90
one_new "disk back over its third limit" 'disk: 90 GB free, back from past the limit of 75'

echo active >"$tmp/answers/syncthing.system"
one_new "syncthing started" 'syncthing: the system service is now active'

usage 85 2026-03-09T23:00:00Z
one_new "a weekly limit at 85%" 'usage: Weekly at 85%'
usage 94 2026-03-09T23:00:00Z
silent "94%"
usage 100 2026-03-09T23:00:00Z
one_new "a weekly limit at 100%" 'usage: Weekly at 100%'
usage 100 2026-03-16T23:00:00Z
one_new "a new week" 'usage: Weekly has a new reset time'
clock 30
usage 100 2026-03-16T23:00:00Z 2026-03-04T12:00:00Z
one_new "an old usage reading" "usage: the daemon's last reading is 30m old"

echo 'lock: held 16 min by media, session "m", pid 5: --build x' >"$tmp/answers/checkin"
echo 'housekeeping: worktree x (y): in main' >>"$tmp/answers/checkin"
silent "a long hold nobody waits for"
echo 'lock: waited 12 min for the machine: media, session "m", pid 5: --build x' >"$tmp/answers/checkin"
one_new "a long wait" 'lock: waited 12 min for the machine'
echo 'lock: waited 14 min for the machine: hearth, session "h", pid 6: --build x' >"$tmp/answers/checkin"
silent "another long wait for the same lock"
echo 'lock: hung? pid 5 holds the machine and its processes have used no CPU for 11 min: x' >"$tmp/answers/checkin"
one_new "a hung holder" 'lock: hung. pid 5 holds the machine'
echo 'agent: general-purpose "reflect" (agent-a1b2) working, no transcript write for 21 min' >"$tmp/answers/checkin"
one_new "an agent of the orchestrator's" 'agent: general-purpose "reflect" .agent-a1b2. working'
rm "$tmp/answers/checkin"
one_new "workflow-checkin fails" "locks: long waits and hung runs can't be read"
: >"$tmp/answers/checkin"

# Started 45, 44 and 60 minutes before the machine's 1,000,000 seconds.
process 31 $(((1000000 - 3600) * 100)) flock "32 " <<<$'flock\n-o\n/tmp/q.lock\nsleep\n9'
process 33 $(((1000000 - 2640) * 100)) flock <<<$'flock\n-o\n/tmp/q.lock\nsleep\n9'
process 34 $(((1000000 - 9000) * 100)) flock <<<$'flock\n-n\n9'
silent "44 minutes in a queue"
has "a hand-made queue" "$("$overview")" '^  flock /tmp/q.lock: 1 waiting, the longest 44m, held by a run started 1h00 ago$'
process 33 $(((1000000 - 2700) * 100)) flock <<<$'flock\n-o\n/tmp/q.lock\nsleep\n9'
one_new "45 minutes in a queue" 'queue: flock /tmp/q.lock: 1 waiting'

printf '%s\n' 20 100 media "media work" "2026-03-04 11:46:00" "workflow-land b" "2026-03-04 11:46:00" worktree-b checking \
    >"$XDG_RUNTIME_DIR/workflow-locks/land.20.run"
silent "a landing of 44 minutes"
clock 31
one_new "a landing of 45 minutes" 'landing: media worktree-b has run for 45m'
has "the landing in the view" "$("$overview")" '^  landing 45m: media: worktree-b checking$'

clock 45
silent "a commit 44 minutes unpushed"
clock 46
one_new "a commit 45 minutes unpushed" 'notes: 1 commits not pushed, the oldest 45m old; run workflow-notes sync'
notes push -q origin main
git clone -q "$tmp/remote" "$tmp/other"
commit "$tmp/other" 46 "docs: from elsewhere"
git -C "$tmp/other" push -q origin main
one_new "a commit from another machine" "notes: the remote has commits that aren't here"
mv "$tmp/remote" "$tmp/away"
one_new "the remote is gone" "notes: the remote can't be reached"
mv "$tmp/away" "$tmp/remote"
"$overview" --seen >/dev/null

# A quiet or load run that holds builds back.
process 21 100 workflow-lock </dev/null
process 22 100 workflow-lock </dev/null
locks=$XDG_RUNTIME_DIR/workflow-locks
waiting() { lock_record machine.lock.21.waiter 21 '--build nix develop -c cargo build' "$1"; } # <minutes>
quiet() { # <minutes>
    lock_record machine.gate.20.holder 20 '--quiet bench' "$1"
    lock_record machine.lock.20.holder 20 '--quiet bench' "$1"
}
machine 20 80 7 90
waiting 4
quiet 3
silent "a quiet run of 3 minutes"
quiet 4
waiting 1
silent "a build held back for 1 minute"
waiting 3
silent "a build held back for 3 minutes"
rm "$locks/machine.lock.21.waiter"
silent "a quiet run that no build waits for"
waiting 4
got=$("$overview")
has "a run with both records" "$got" '^locks: 0 builds and 1 quiet or load runs hold the machine, 1 waiting$'
[[ $(grep -c ' quiet: ' <<<"$got") == 1 ]] || fail "the gate record is listed: $got"
one_new "a quiet run holds builds back" 'builds: media \(abc\): bench has held 1 waiting builds back for 4m$'
rm "$locks/machine.lock.20.holder" "$locks/machine.gate.20.holder"
silent "the quiet run ended"
lock_record machine.gate.22.holder 22 '--load stress' 10
has "a drain isn't a holder" "$("$overview")" '^locks: 0 builds and 0 quiet or load runs hold the machine, 1 waiting$'
one_new "a drain holds builds back" 'builds: media \(abc\): stress has held 1 waiting builds back for 4m$'
rm "$locks/machine.gate.22.holder"
lock_record machine.gate.20.holder 20 '--quiet other' 4
lock_record machine.lock.20.holder 20 '--quiet other' 1
one_new "the older of a run's two records" 'builds: media \(abc\): other has held 1 waiting builds back for 4m$'
rm "$locks"/machine.*
silent "no runs and no builds"
ok "builds held back"

# Builds waiting beside idle cores.
machine 24 80 7 90
waiting 6
silent "a build waiting with the cores busy"
machine 20 80 7 90
waiting 5
silent "a build waiting 5 minutes"
rm "$locks/machine.lock.21.waiter"
lock_record need-gpu.lock.21.waiter 21 '--build --need=gpu x' 6
lock_record machine.lock.22.waiter 22 '--quiet bench' 6
silent "waits that aren't a build's for the machine"
rm "$locks"/*.waiter
waiting 6
one_new "builds waiting beside idle cores" 'builds: 1 waiting, the longest 6m, with a load of 20.50 on 24 cores$'
machine 29 80 7 90
waiting 4
silent "still waiting, in the calm band"
"$overview" --seen >/dev/null
silent "still waiting, at a second look"
waiting 3
one_new "the wait is down" 'builds: none waits long beside idle cores any more$'
waiting 4
silent "4 minutes after that"
machine 20 80 7 90
waiting 6
one_new "waiting long again" 'builds: 1 waiting, the longest 6m'
machine 30 80 7 90
one_new "the load is up" 'builds: none waits long beside idle cores any more$'
rm "$locks/machine.lock.21.waiter"
ok "builds waiting beside idle cores"

# /dev/shm.
mkdir "$tmp/shm/sub" "$tmp/shm/closed"
head -c 2097152 /dev/zero >"$tmp/shm/sub/a big one"
head -c 4096 /dev/zero >"$tmp/shm/small"
truncate -s 10G "$tmp/shm/sparse"
chmod 000 "$tmp/shm/closed"
shm 3
silent "3 GB in /dev/shm"
hasnt "3 GB in /dev/shm, the view" "$("$overview")" '/dev/shm'
shm 4
got=$("$overview")
has "a full /dev/shm in the view" "$got" '^  /dev/shm: 4 GB used, the largest file sub/a big one with 0 GB$'
hasnt "a folder in /dev/shm that can't be read" "$got" "can't be read"
one_new "a full /dev/shm" '/dev/shm: 4 GB used, past the limit of 4; the largest file is sub/a big one with 0 GB$'
shm 3
silent "3 GB after 4 in /dev/shm"
shm 2
one_new "/dev/shm back" '/dev/shm: 2 GB used, back from past the limit of 4$'
head -c 4194304 /dev/zero >"$tmp/shm/two"$'\n'"lines"
shm 4
has "a newline in the name" "$("$overview")" '^  /dev/shm: 4 GB used, the largest file two lines with 0 GB$'
chmod 700 "$tmp/shm/closed"
rm -r "${tmp:?}/shm"
mkdir "$tmp/shm"
shm 5
has "no file to name, the view" "$("$overview")" '^  /dev/shm: 5 GB used$'
one_new "no file to name in /dev/shm" '/dev/shm: 5 GB used, past the limit of 4$'
shm 2
"$overview" --seen >/dev/null
rmdir "$tmp/shm"
shm 9
silent "no /dev/shm"
got=$("$overview")
hasnt "no /dev/shm, the view" "$got" "/dev/shm|can't be read"
shm 0
ok "/dev/shm"

# A part that can't be read says so, and the others still print.
mv "$tmp/answers/slots" "$tmp/slots-away"
one_new "slots can't be read" "slots: can't be read"
got=$("$overview")
has "the view without slots" "$got" "^slots: can't be read"
has "the view without slots" "$got" '^usage: '
mv "$tmp/slots-away" "$tmp/answers/slots"
silent "slots can be read again, unchanged"
printf '#!%s\nsleep 30\n' "$BASH" >"$tmp/bin/systemctl"
got=$(WORKFLOW_OVERVIEW_PART_SECONDS=2 "$overview" --new)
has "a part that hangs" "$got" "^services: can't be read$"
stand_in systemctl '"$(if [[ $2 == show ]]; then echo "pid.$3"; elif [[ $1 == --user ]]; then echo syncthing.user; else echo syncthing.system; fi)"'
ok "a part that hangs is ended"

looked=$(<"$XDG_RUNTIME_DIR/workflow-overview/looked")
export WORKFLOW_OVERVIEW_NOW=$((looked + 44 * 60 + 59))
hasnt "44 minutes without a look" "$("$overview" --new)" 'last look'
export WORKFLOW_OVERVIEW_NOW=$((looked + 45 * 60))
has "45 minutes without a look" "$("$overview" --new)" '^the last look was 45m ago$'
ok "the longest silence"

# The switch and the installed commit.
claude=$tmp/repos/claude
git init -q "$claude"
for n in 1 2 3; do commit "$claude" "$n" "feat: $n"; done
first=$(git -C "$claude" rev-parse HEAD~2)
third=$(git -C "$claude" rev-parse HEAD)
pushed() { git -C "$claude" update-ref refs/remotes/origin/main "$1"; }
pushed "$third"
minute=200
tick() { clock $((++minute)); }
switch() { # <system> ; at the clock's time
    ln -sfn "$tmp/systems/$1" "$tmp/system"
    touch -h -d "@$WORKFLOW_OVERVIEW_NOW" "$tmp/system"
}
installed() { export WORKFLOW_OVERVIEW_INSTALLED=$1; }
tick
"$overview" --seen >/dev/null
silent "no system link"
hasnt "no system link, the view" "$("$overview")" 'installed:|system:'
installed "$third"
switch a
"$overview" --seen >/dev/null
silent "the first sight of the link"
tick
switch b
one_new "a switch" 'system: switched at 15:22 \(b\)$'
hasnt "installed as pushed, the view" "$("$overview")" 'installed:'
behind="installed: the claude tools are from ${first:0:7}, origin/main is at ${third:0:7}, 2 commits newer"
installed "$first"
silent "behind, with no switch"
has "behind, the view" "$("$overview")" "^$behind\$"
tick
switch a
one_new "a switch while behind" "system: switched at 15:23 \(a\); $behind\$"
tick
switch a
one_new "a switch to the same system while behind" "system: switched at 15:24 to the same system; $behind\$"
installed "$third"
tick
switch a
silent "a switch to the same system, installed as pushed"
"$overview" --seen >/dev/null
commit "$claude" 4 "feat: 4"
fourth=$(git -C "$claude" rev-parse HEAD)
pushed "$fourth"
silent "a push without a switch"
has "a push, the view" "$("$overview")" "^installed: .* from ${third:0:7}, origin/main is at ${fourth:0:7}, 1 commits newer\$"
installed "$fourth-dirty"
has "a dirty build" "$("$overview")" "^installed: .* from ${fourth:0:7} with uncommitted changes, origin/main is at ${fourth:0:7}\$"
installed none
has "a build without a commit" "$("$overview")" "^installed: the claude tools are from a tree without a commit, origin/main is at ${fourth:0:7}\$"
installed 0123456789012345678901234567890123456789
has "an installed commit the repo doesn't have" "$("$overview")" "^installed: .* from 0123456, origin/main is at ${fourth:0:7}\$"
installed ''
hasnt "no installed commit" "$("$overview")" "installed:|can't be read"
installed "$first"
git -C "$claude" update-ref -d refs/remotes/origin/main
hasnt "nothing pushed to compare with" "$("$overview")" "installed:|can't be read"
unset WORKFLOW_OVERVIEW_INSTALLED
ok "the switch and the installed commit"

# The nix repo's lock against each input's main, and what runs against the lock.
lock=$tmp/repos/nix/flake.lock
media=$tmp/repos/media
mkdir -p "$tmp/repos/nix"
git init -q "$media"
for n in 1 2 3; do commit "$media" "$n" "feat: $n"; done
media_first=$(git -C "$media" rev-parse HEAD~2)
media_third=$(git -C "$media" rev-parse HEAD)
git -C "$claude" remote add origin git@github.com:someone/tools.git
pushed "$fourth"
write_lock() { # <the tools' commit> <media's>; at the clock's time
    jq -n --arg tools "$1" --arg media "$2" --arg url "file://$media" '{root: "root", nodes: {
        root: {inputs: {tools: "tools_2", media: "media", fork: "fork", shared: ["tools", "shared"]}},
        tools_2: {original: {type: "github", owner: "someone", repo: "tools"}, locked: {rev: $tools}},
        fork: {original: {type: "github", owner: "someone", repo: "fork"}, locked: {rev: $tools}},
        media: {original: {type: "git", url: $url}, locked: {rev: $media}}}}' >"$lock"
    touch -d "@$WORKFLOW_OVERVIEW_NOW" "$lock"
}
runs() { # <media's commit>
    echo 4321 >"$tmp/answers/pid.media.service"
    mkdir -p "$tmp/proc/4321"
    printf 'A=1\0MEDIA_GIT_COMMIT=%s\0B=2\0' "$1" >"$tmp/proc/4321/environ"
}
lagging='flake\.lock:|running:'
tick
write_lock "$fourth" "$media_third"
runs "$media_third"
tick
switch c
"$overview" --seen >/dev/null
hasnt "nothing lags" "$("$overview")" "$lagging"
tick
write_lock "$first" "$media_first"
got=$("$overview")
has "a lagging github input" "$got" "^flake.lock: tools is at ${first:0:7}, its origin/main is at ${fourth:0:7}, 3 commits newer\$"
has "a lagging git+file input" "$got" "^flake.lock: media is at ${media_first:0:7}, its main is at ${media_third:0:7}, 2 commits newer\$"
has "a lock written after the switch" "$got" '^flake.lock: written 03-04 [0-9:]+, after the last switch at 03-04 [0-9:]+$'
has "a program not at the lock" "$got" "^running: media is at ${media_third:0:7}, flake.lock names ${media_first:0:7}\$"
hasnt "another repo's input" "$got" 'fork|shared'
silent "a lag without a switch"
tick
write_lock "$fourth" "$media_first"
runs "$media_first"
tick
switch d
one_new "a switch that left an input behind" "system: switched at [0-9:]+ \(d\); flake.lock: media is at ${media_first:0:7}, its main is at ${media_third:0:7}, 2 commits newer\$"
write_lock "$fourth" "$media_third"
tick
switch e
one_new "a switch that didn't restart a program" "system: switched at [0-9:]+ \(e\); running: media is at ${media_first:0:7}, flake.lock names ${media_third:0:7}\$"
rm "$tmp/answers/pid.media.service"
hasnt "a program that doesn't run" "$("$overview")" "$lagging"
echo 4322 >"$tmp/answers/pid.media.service"
hasnt "a program whose environment can't be read" "$("$overview")" "$lagging|can't be read"
git -C "$media" branch -q -m other
tick
switch f
has "an input without its main" "$("$overview")" "^flake.lock: media can't be compared with its main\$"
one_new "a switch with an input that can't be compared" 'system: switched at [0-9:]+ \(f\)$'
echo '{' >"$lock"
touch -d "@$WORKFLOW_OVERVIEW_NOW" "$lock"
has "a damaged lock" "$("$overview")" "^flake.lock: can't be read\$"
rm "$lock"
hasnt "no lock" "$("$overview")" "$lagging|can't be read"
ok "the lock's lag"

# The global git identity.
git_email t@example.invalid
has "a test's git identity in the view" "$("$overview")" "^git: the global user.email is t@example.invalid, a test's\$"
one_new "a test's git identity" "git: the global user.email is t@example.invalid, a test's\$"
git_email T@EXAMPLE.INVALID
one_new "another one, in capitals" "git: the global user.email is T@EXAMPLE.INVALID, a test's\$"
git_email x@invalid.example.org
hasnt "an address that only holds the word" "$("$overview")" '^git:'
one_new "the git identity is back" "git: the global user.email is no longer a test's\$"
git_email
silent "no git identity"
hasnt "no git identity, the view" "$("$overview")" "^git:|can't be read"

for args in "--nope" "--since" "--since 25:00" "--new --seen" "--new --since 10:00"; do
    code=0
    # shellcheck disable=SC2086
    "$overview" $args >/dev/null 2>&1 || code=$?
    [[ $code == 2 ]] || fail "bad usage '$args' exits $code"
done
has "--help" "$("$overview" --help)" '^Usage: workflow-overview'
ok "usage"
echo "all passed"
