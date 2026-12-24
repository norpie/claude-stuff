#!/usr/bin/env bash
# Checks workflow-slots against a runtime directory, state directory and settings file of its own, never the real ones.
# Usage: slots-test.sh <workflow-slots>
# shellcheck disable=SC2016,SC2329
set -euo pipefail

slots=$(realpath "$1")
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR=$tmp/run XDG_STATE_HOME=$tmp/state HOME=$tmp/home WORKFLOW_SLOTS_SETTINGS=$tmp/slots.toml
unset CLAUDE_PID CLAUDE_CODE_SESSION_ID WORKFLOW_SLOTS_WAIT_SECONDS WORKFLOW_NOTES_DIR WORKFLOW_REPOS_DIR
mkdir "$tmp/run" "$tmp/state" "$tmp/home" "$tmp/plain"
cd "$tmp"

sleeps=()
finish() {
    local pid
    for pid in "${sleeps[@]}"; do kill -KILL "$pid" 2>/dev/null || true; done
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

owner_pid=0
new_owner() {
    sleep 600 &
    owner_pid=$!
    sleeps+=("$owner_pid")
}

# <owner pid> <session> <directory> <args...>
run() {
    local owner=$1 session=$2 where=$3
    shift 3
    (cd "$where" && CLAUDE_PID=$owner CLAUDE_CODE_SESSION_ID=$session "$slots" "$@")
}

cap() { printf 'cap = %s\n' "$1" >"$WORKFLOW_SLOTS_SETTINGS"; }

repo_a=$tmp/repo-a repo_b=$tmp/repo-b
git init -q "$repo_a"
git init -q "$repo_b"
mkdir "$repo_a/sub"

cap 5
new_owner
o1=$owner_pid
new_owner
o2=$owner_pid

expect "take 2" "$(run "$o1" s1 "$repo_a" take 2)" "took 2 of 2; now holds 2"
text=$(run "$o1" s1 "$repo_a" status)
expect "status text" "$(head -n 1 <<<"$text")" "cap 5, taken 2, free 3"
grep -qE "^  repo-a, session s1, 2 since [0-9T:Z-]+ \(pid $o1\)$" <<<"$text" || fail "status holder line: $text"
expect "take 1 more from a subdirectory" "$(run "$o1" s1 "$repo_a/sub" take 1)" "took 1 of 1; now holds 3"
expect "release 1" "$(run "$o1" s1 "$repo_a" release 1)" 2
expect "release all" "$(run "$o1" s1 "$repo_a" release)" 0
expect "taken after release" "$(run "$o1" s1 "$repo_a" status --json | jq .taken)" 0
expect "release with nothing held" "$(run "$o1" s1 "$repo_a" release)" 0
ok "take and release"

[[ ! -e $XDG_STATE_HOME/workflow-hooks/slots.jsonl ]] || fail "a full take was logged"
cap 3
expect "take under the cap" "$(run "$o1" s1 "$repo_a" take 2)" "took 2 of 2; now holds 2"
expect "take over the cap gets the rest" "$(run "$o2" s2 "$repo_a" take 5)" "took 1 of 5; now holds 1"
expect "take at the cap gets 0, still holding" "$(run "$o2" s2 "$repo_a" take 1)" "took 0 of 1; now holds 1"
log=$XDG_STATE_HOME/workflow-hooks/slots.jsonl
expect "warn lines" "$(wc -l <"$log")" 2
expect "first warn line" "$(sed -n 1p "$log" | jq -c '[.asked, .got, .session, .repo]')" "[5,1,\"s2\",\"$repo_a\"]"
expect "second warn line" "$(sed -n 2p "$log" | jq -c '[.asked, .got]')" "[1,0]"
sed -n 1p "$log" | jq -e '.time | test("^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z$")' >/dev/null || fail "warn time format"
expect "free never below 0 after a lower cap" "$(cap 1 && run "$o1" s1 "$repo_a" status --json | jq -c '[.taken, .free]')" "[3,0]"
run "$o1" s1 "$repo_a" release >/dev/null
run "$o2" s2 "$repo_a" release >/dev/null
ok "take over the cap"

cap 3
expect "take 3" "$(run "$o1" s1 "$repo_a" take 3)" "took 3 of 3; now holds 3"
(
    sleep 2
    run "$o1" s1 "$repo_a" release >/dev/null
) &
releaser=$!
sleeps+=("$releaser")
start=$SECONDS
got=$(WORKFLOW_SLOTS_WAIT_SECONDS=20 run "$o2" s2 "$repo_b" take 2 --wait 2>"$tmp/wait.err")
expect "wait gets all" "$got" "took 2 of 2; now holds 2"
((SECONDS - start < 15)) || fail "wait took $((SECONDS - start)) s"
grep -q "waiting for 2 slots (0 free)" "$tmp/wait.err" || fail "no waiting message: $(<"$tmp/wait.err")"
wait "$releaser" || true
run "$o2" s2 "$repo_b" release >/dev/null
ok "--wait ends when another holder releases"

expect "take 2 again" "$(run "$o1" s1 "$repo_a" take 2)" "took 2 of 2; now holds 2"
start=$SECONDS
got=$(WORKFLOW_SLOTS_WAIT_SECONDS=2 run "$o2" s2 "$repo_b" take 3 --wait 2>/dev/null)
expect "wait times out with what was free" "$got" "took 1 of 3; now holds 1"
((SECONDS - start >= 2 && SECONDS - start < 15)) || fail "wait timeout took $((SECONDS - start)) s"
run "$o1" s1 "$repo_a" release >/dev/null
run "$o2" s2 "$repo_b" release >/dev/null
ok "--wait times out"

cap 4
new_owner
dead=$owner_pid
expect "dead holder takes" "$(run "$dead" sd "$repo_a" take 3)" "took 3 of 3; now holds 3"
expect "taken with the owner alive" "$(run "$o1" s1 "$repo_a" status --json | jq .taken)" 3
kill -KILL "$dead"
wait "$dead" 2>/dev/null || true
expect "dead holder dropped" "$(run "$o1" s1 "$repo_a" status --json | jq -c '[.taken, .free, (.holders | length)]')" "[0,4,0]"
expect "its slots are free" "$(run "$o1" s1 "$repo_a" take 4)" "took 4 of 4; now holds 4"
run "$o1" s1 "$repo_a" release >/dev/null
ok "a dead holder is dropped"

cap 8
expect "take in repo a" "$(run "$o1" s1 "$repo_a" take 2)" "took 2 of 2; now holds 2"
expect "take in repo b" "$(run "$o2" s2 "$repo_b" take 3)" "took 3 of 3; now holds 3"
expect "two holders" "$(run "$o1" s1 "$repo_a" status --json | jq -c '[.taken, (.holders | map([.repo, .count]) | sort)]')" \
    "[5,[[\"$repo_a\",2],[\"$repo_b\",3]]]"
expect "release in b leaves a" "$(run "$o2" s2 "$repo_b" release)" 0
expect "a still holds" "$(run "$o1" s1 "$repo_a" status --json | jq -c '[.taken, .holders[0].repo]')" "[2,\"$repo_a\"]"
expect "same repo, two sessions are two holders" "$(run "$o2" s3 "$repo_a" take 1)" "took 1 of 1; now holds 1"
expect "holders in repo a" "$(run "$o1" s1 "$repo_a" status --json | jq '.holders | length')" 2
run "$o1" s1 "$repo_a" release >/dev/null
run "$o2" s3 "$repo_a" release >/dev/null
ok "two repos"

code=$HOME/repos/group/app notes=$HOME/repos/notes
git init -q "$code"
git init -q "$notes"
mkdir -p "$notes/group/app/plans" "$notes/other"
touch "$notes/group/app/STATUS.md"
holders() { run "$o1" s1 "$code" status --json | jq -c '[.holders[] | [.repo, .count]] | sort'; }
expect "take in the code repo" "$(run "$o1" s1 "$code" take 2)" "took 2 of 2; now holds 2"
expect "take in its notes folder" "$(run "$o1" s1 "$notes/group/app/plans" take 1)" "took 1 of 1; now holds 3"
expect "one holder, under the code repo" "$(holders)" "[[\"$code\",3]]"
expect "release from the notes folder" "$(run "$o1" s1 "$notes/group/app" release 2)" 1
expect "release from the code repo" "$(run "$o1" s1 "$code" release)" 0
expect "take outside any project's notes" "$(run "$o1" s1 "$notes/other" take 1)" "took 1 of 1; now holds 1"
expect "that one is the notes repo's" "$(holders)" "[[\"$notes\",1]]"
run "$o1" s1 "$notes/other" release >/dev/null
ok "a notes folder counts as its code repo"

old_holder() { # <session> <count>: as written when a notes folder counted as the notes repo
    printf '%s\n' "$o1" "$(sed 's/.*) //' "/proc/$o1/stat" | cut -d' ' -f20)" "$notes" "$1" "$2" 2026-01-01T00:00:00Z \
        >"$XDG_RUNTIME_DIR/workflow-slots/$(printf '%s\n%s' "$notes" "$1" | sha256sum | cut -c1-16).holder"
}
old_holder s1 2
old_holder s4 1
expect "part of an old holder released" "$(run "$o1" s1 "$notes/group/app" release 1)" 1
expect "it moved to the code repo" "$(holders)" "[[\"$code\",1],[\"$notes\",1]]"
run "$o1" s1 "$code" release >/dev/null
old_holder s1 2
expect "take beside an old holder" "$(run "$o1" s1 "$code" take 1)" "took 1 of 1; now holds 3"
expect "the two are one" "$(holders)" "[[\"$code\",3],[\"$notes\",1]]"
expect "the older time is kept" "$(run "$o1" s1 "$code" status --json | jq -r '.holders[] | select(.count == 3).since')" 2026-01-01T00:00:00Z
old_holder s1 2
expect "release of both" "$(run "$o1" s1 "$code" release)" 0
expect "another session's is left" "$(holders)" "[[\"$notes\",1]]"
run "$o1" s4 "$code" release >/dev/null
expect "none left" "$(holders)" "[]"
ok "holders from before are still releasable"

run "$o1" s1 "$repo_a" take 2 >/dev/null
json=$(run "$o1" s1 "$repo_a" status --json)
expect "json shape" "$(jq -c '[.cap, .taken, .free, (.holders[0] | keys)]' <<<"$json")" \
    '[8,2,6,["count","pid","repo","session","since"]]'
expect "json pid" "$(jq .holders[0].pid <<<"$json")" "$o1"
expect "json since is a time" "$(jq -r '.holders[0].since | test("^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z$")' <<<"$json")" true
run "$o1" s1 "$repo_a" release >/dev/null
ok "status --json"

rm -f "$WORKFLOW_SLOTS_SETTINGS"
run "$o1" s1 "$repo_a" status >"$tmp/out" 2>"$tmp/err"
expect "missing settings" "$(<"$tmp/out")" "cap 8, taken 0, free 8"
[[ ! -s $tmp/err ]] || fail "missing settings wrote to stderr: $(<"$tmp/err")"
printf 'something = 1\ncap = lots\n' >"$WORKFLOW_SLOTS_SETTINGS"
run "$o1" s1 "$repo_a" status >"$tmp/out" 2>"$tmp/err"
expect "bad settings" "$(<"$tmp/out")" "cap 8, taken 0, free 8"
expect "bad settings warning" "$(<"$tmp/err")" "workflow-slots: $WORKFLOW_SLOTS_SETTINGS has no valid \"cap = N\"; using 8"
printf '# a comment\n  cap=3  # three\n' >"$WORKFLOW_SLOTS_SETTINGS"
expect "cap = 3 respected" "$(run "$o1" s1 "$repo_a" take 5)" "took 3 of 5; now holds 3"
run "$o1" s1 "$repo_a" release >/dev/null
printf 'cap = 0\n' >"$WORKFLOW_SLOTS_SETTINGS"
expect "cap 0 gives nothing" "$(run "$o1" s1 "$repo_a" take 1)" "took 0 of 1; now holds 0"
ok "settings"

cap 5
for args in "" "bogus" "take" "take 0" "take x" "take 1000" "take 1 2" "take 1 --bogus" "release 0" "release x" "release 1 2" \
    "status --bogus" "status --json x"; do
    got=0
    # shellcheck disable=SC2086
    run "$o1" s1 "$repo_a" $args >/dev/null 2>"$tmp/err" || got=$?
    expect "exit for '$args'" "$got" 2
    grep -q '^workflow-slots: ' "$tmp/err" || fail "no message for '$args'"
done
help=$(run "$o1" s1 "$repo_a" --help)
grep -q '^Usage: workflow-slots' <<<"$help" || fail "--help"
ok "bad arguments exit 2"

new_owner
gone=$owner_pid
kill -KILL "$gone"
wait "$gone" 2>/dev/null || true
inside=$(cd "$tmp/plain" && CLAUDE_PID=$gone CLAUDE_CODE_SESSION_ID='' "$slots" take 1 && "$slots" status --json | jq -c '[.holders[0].repo, (.holders[0].session | startswith("pid-"))]')
expect "dead CLAUDE_PID falls back to the shell" "$inside" "took 1 of 1; now holds 1
[\"$tmp/plain\",true]"
ok "a dead CLAUDE_PID falls back to PPID"

echo "all slots tests passed"
