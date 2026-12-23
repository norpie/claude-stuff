#!/usr/bin/env bash
# Checks workflow-projects against repos and a data directory of its own, never the real ones.
# Usage: projects-test.sh <workflow-projects>
set -euo pipefail

projects=$(realpath "$1")
tmp=$(mktemp -d)
export HOME=$tmp/home TZ=UTC
export WORKFLOW_REPOS_DIR=$tmp/repos WORKFLOW_ORCHESTRATOR_DIR=$tmp/data
trap 'rm -rf -- "${tmp:?}"' EXIT

fail() {
    echo "FAILED: $*" >&2
    exit 1
}
ok() { echo "ok: $*"; }
expect() { # <what> <got> <want>
    [[ $2 == "$3" ]] || fail "$1: got '$2', wanted '$3'"
}

repos=$WORKFLOW_REPOS_DIR notes=$WORKFLOW_ORCHESTRATOR_DIR/projects

# <directory under the repos> [no-import]
repo() {
    mkdir -p "$repos/$1/.git"
    echo status >"$repos/$1/STATUS.md"
    touch -d '2026-03-04 10:30:20' "$repos/$1/STATUS.md"
    if [[ ${2-} != no-import ]]; then
        echo '@~/.claude/workflow/RULES.md' >"$repos/$1/AGENTS.md"
    fi
}
note() { # <repo name> <lines...>
    local name=$1
    shift
    printf '%s\n' "# $name" "$@" >"$notes/$name.md"
}
line() { # <state> <repo> <read>
    echo "$1  $repos/$2  status 2026-03-04 10:30  read $3"
}

mkdir -p "$HOME"
expect "--dir" "$("$projects" --dir)" "$WORKFLOW_ORCHESTRATOR_DIR"
expect "--dir default" "$(env -u WORKFLOW_ORCHESTRATOR_DIR "$projects" --dir)" "$HOME/.claude/orchestrator"
ok "data directory"

repo alpha
repo a/b/deep
repo a/b/c/too-deep
repo plain no-import
repo noted no-import
repo alpha/.claude/worktrees/x
repo node_modules/dep
repo target/built
repo .hidden
ln -s alpha "$repos/linked"
# A .git file, as a linked worktree or submodule has.
rmdir "$repos/a/b/deep/.git"
echo 'gitdir: elsewhere' >"$repos/a/b/deep/.git"
# Templates inside a repo: a STATUS.md and an AGENTS.md but no .git.
repo alpha/workflow
rmdir "$repos/alpha/workflow/.git"
mkdir -p "$repos/no-status/.git"
echo '@~/.claude/workflow/RULES.md' >"$repos/no-status/AGENTS.md"

expect "missing data directory" "$("$projects")" "$(line new a/b/deep never)
$(line new alpha never)"
[[ ! -e $WORKFLOW_ORCHESTRATOR_DIR ]] || fail "the data directory was created"
ok "which repos are listed"

expect "default repos directory" "$(env -u WORKFLOW_REPOS_DIR HOME="$tmp" "$projects")" "$("$projects")"
ln -s repos "$tmp/repos-link"
expect "symlinked repos directory" "$(WORKFLOW_REPOS_DIR=$tmp/repos-link/ "$projects" | wc -l)" 2
ok "repos directory"

mkdir -p "$notes"
note alpha 'Read: 2026-03-04 10:31'
note deep 'Read: 2026-03-04 10:30'
note noted 'Read: 2026-03-05 00:00'
note vanished 'Read: 2026-03-05 00:00'
expect "current, changed, a note without the import, gone" "$("$projects")" "$(line changed a/b/deep '2026-03-04 10:30')
$(line current alpha '2026-03-04 10:31')
$(line current noted '2026-03-05 00:00')
gone  $notes/vanished.md"
rm "$notes/vanished.md" "$notes/noted.md"

note deep 'Read: 2026-03-04 09:00'
out=$("$projects")
expect "modified after the note" "$(head -n 1 <<<"$out")" "$(line changed a/b/deep '2026-03-04 09:00')"
ok "states"

for bad in '' 'Read: yesterday' 'Read: 2026-13-40 10:00' 'Read: 2026-03-05' '  Read: 2026-03-05 00:00'; do
    note alpha "$bad"
    expect "note with '$bad'" "$("$projects" | tail -n 1)" "$(line changed alpha never)"
done
ok "missing or invalid Read line"

for args in --nope extra '--dir extra'; do
    status=0
    # shellcheck disable=SC2086
    out=$("$projects" $args 2>"$tmp/err") || status=$?
    expect "exit for $args" "$status" 2
    expect "stdout for $args" "$out" ""
    grep -q 'see --help' "$tmp/err" || fail "message for $args: $(<"$tmp/err")"
done
status=0
WORKFLOW_REPOS_DIR=$tmp/absent "$projects" 2>"$tmp/err" || status=$?
expect "exit without a repos directory" "$status" 2
[[ $("$projects" --help) == "Usage: workflow-projects"* ]] || fail "--help"
ok "bad arguments"
