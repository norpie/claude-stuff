#!/usr/bin/env bash
# Checks workflow-notes against a home, repos and a notes repo of its own, never the real ones.
# Usage: notes-test.sh <workflow-notes> <notes.sh beside its templates>
set -euo pipefail

tool=$(realpath "$1")
script=$(realpath "$2")
tmp=$(realpath "$(mktemp -d)")
trap 'rm -rf -- "${tmp:?}"' EXIT
export HOME=$tmp/home TZ=UTC
export WORKFLOW_REPOS_DIR=$tmp/repos WORKFLOW_NOTES_DIR=$tmp/repos/notes
export GIT_CONFIG_GLOBAL=$tmp/gitconfig GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=test GIT_AUTHOR_EMAIL=test@localhost
export GIT_COMMITTER_NAME=test GIT_COMMITTER_EMAIL=test@localhost
unset XDG_CONFIG_HOME
: >"$GIT_CONFIG_GLOBAL"
repos=$WORKFLOW_REPOS_DIR notes=$WORKFLOW_NOTES_DIR
mkdir -p "$HOME" "$repos"

fail() {
    echo "FAILED: $*" >&2
    exit 1
}
ok() { echo "ok: $*"; }
expect() { # <what> <got> <want>
    [[ $2 == "$3" ]] || fail "$1: got '$2', wanted '$3'"
}
# <wanted exit> <message part> <directory> <arguments...>
refused() {
    local want=$1 part=$2 dir=$3 status=0 out
    shift 3
    out=$(cd "$dir" && "$tool" "$@" 2>"$tmp/err") || status=$?
    expect "exit for $*" "$status" "$want"
    expect "stdout for $*" "$out" ""
    grep -qF -- "$part" "$tmp/err" || fail "message for $*: $(<"$tmp/err")"
}
in_dir() { # <directory> <arguments...>
    local dir=$1
    shift
    (cd "$dir" && "$tool" "$@")
}
repo() { # <path under the repos>
    git init -q -b main "$repos/$1"
    git -C "$repos/$1" commit -q --allow-empty -m start
}
head_of() { git -C "$notes" rev-parse HEAD; }
files_of() { git -C "$notes" show --name-status --format= HEAD; }
staged() { git -C "$notes" diff --cached --name-status; }

# init
repo alpha
mkdir "$repos/alpha/sub"
now=$(date '+%Y-%m-%d %H:%M')
expect "init prints the folder" "$(in_dir "$repos/alpha/sub" init)" "$notes/alpha"
later=$(date '+%Y-%m-%d %H:%M')
status_file=$(<"$notes/alpha/STATUS.md")
[[ $status_file == *"($now)"* || $status_file == *"($later)"* ]] || fail "STATUS.md time: $status_file"
expect "STATUS.md" "${status_file#*$'\n'}" "
## In progress

## Next

## Milestones"
expect "STATUS.md title" "${status_file%% (*}" "# Status"
grep -q '^# Plan$' "$notes/alpha/plans/PLAN.md" || fail "PLAN.md has no title"
! grep -q '^## ' "$notes/alpha/plans/PLAN.md" || fail "PLAN.md has milestones"
expect "branch" "$(git -C "$notes" branch --show-current)" main
expect "ignored types" "$(<"$notes/.gitignore")" \
    "$(printf '%s\n' files/ '*.png' '*.jpg' '*.jpeg' '*.gif' '*.webp' '*.bmp' '*.mp4' '*.webm')"
expect "init's commits" "$(git -C "$notes" log --format=%s)" "docs(alpha): start the notes
docs(notes): start the notes repo"
expect "init's files" "$(files_of)" "A	alpha/STATUS.md
A	alpha/briefs/done/.gitkeep
A	alpha/plans/PLAN.md"
expect "notes repo is clean" "$(git -C "$notes" status --porcelain)" ""
git -C "$repos/alpha" check-ignore -q .claude/worktrees/x || fail "worktrees aren't excluded"
ok "init"

repo ignoring
echo '.claude/' >"$repos/ignoring/.gitignore"
in_dir "$repos/ignoring" init >/dev/null
! grep -qsF .claude/worktrees "$repos/ignoring/.git/info/exclude" || fail "excluded a second time"
repo no-newline
printf '*.o' >"$repos/no-newline/.git/info/exclude"
in_dir "$tmp" init "$repos/no-newline" >/dev/null
expect "exclude without a newline" "$(<"$repos/no-newline/.git/info/exclude")" "*.o
/.claude/worktrees/"
repo half
mkdir -p "$notes/half/plans"
echo kept >"$notes/half/plans/PLAN.md"
in_dir "$repos/half" init >/dev/null
expect "a PLAN.md already there" "$(<"$notes/half/plans/PLAN.md")" kept
ok "init leaves what is there"

refused 2 "already has its notes" "$repos/alpha" init
git init -q -b main "$tmp/outside"
refused 2 "not under" "$tmp/outside" init
refused 2 "not in a git repo" "$tmp" init
refused 2 "is the notes repo" "$notes" init
repo own-status
echo s >"$repos/own-status/STATUS.md"
refused 2 "the migration moves those" "$repos/own-status" init
repo own-plans
mkdir "$repos/own-plans/plans"
refused 2 "the migration moves those" "$repos/own-plans" init
[[ ! -e $notes/own-status && ! -e $notes/own-plans ]] || fail "a refused init wrote a folder"
ok "init refusals"

# The script run by path finds the templates beside it.
repo by-path
expect "init by path" "$(cd "$repos/by-path" && bash "$script" init)" "$notes/by-path"
grep -q '^## In progress$' "$notes/by-path/STATUS.md" || fail "STATUS.md by path"
ok "run by path"

# dir
git -C "$repos/alpha" worktree add -q "$repos/alpha/.claude/worktrees/w" -b w
git -C "$repos/alpha" worktree add -q "$tmp/elsewhere" -b elsewhere
ln -s "$repos/alpha" "$tmp/link"
for at in "$repos/alpha" "$repos/alpha/sub" "$repos/alpha/.claude/worktrees/w" "$tmp/elsewhere" "$tmp/link" \
    "$tmp/link/sub" "$notes/alpha" "$notes/alpha/briefs/done" "$notes/alpha/plans/PLAN.md"; do
    expect "dir of $at" "$("$tool" dir "$at")" "$notes/alpha"
done
expect "dir from inside" "$(in_dir "$repos/alpha/sub" dir)" "$notes/alpha"
expect "default roots" \
    "$(env -u WORKFLOW_REPOS_DIR -u WORKFLOW_NOTES_DIR HOME="$tmp" "$tool" dir "$repos/alpha")" "$notes/alpha"
repo dc/alpha
refused 1 "no notes folder" "$repos/dc/alpha" dir
in_dir "$repos/dc/alpha" init >/dev/null
expect "same basename" "$("$tool" dir "$repos/dc/alpha") $("$tool" dir "$repos/alpha")" \
    "$notes/dc/alpha $notes/alpha"
refused 1 "no notes folder" "$notes/dc" dir
refused 1 "no notes folder" "$notes" dir
repo old
echo s >"$repos/old/STATUS.md"
refused 1 "no notes folder" "$repos/old" dir
echo '@~/.claude/workflow/RULES.md' >"$repos/old/AGENTS.md"
git -C "$repos/old" worktree add -q "$tmp/old-worktree" -b w
expect "unmoved" "$("$tool" dir "$tmp/old-worktree")" "$repos/old"
# Without a STATUS.md, a folder in the notes repo doesn't move a repo.
mkdir -p "$notes/old/plans"
expect "half-made folder" "$("$tool" dir "$repos/old")" "$repos/old"
rm -r "$notes/old"
refused 1 "no notes folder" "$tmp" dir
refused 1 "no such path" "$tmp" dir "$tmp/absent"
ok "dir"

# commit
brief=$notes/alpha/briefs
echo one >"$brief/a.md"
echo other >"$brief/other.md"
git -C "$notes" add alpha/briefs/other.md
out=$(in_dir "$repos/alpha/sub" commit -m "docs(alpha): a" briefs/a.md)
expect "commit's output" "$out" "$(git -C "$notes" rev-parse --short HEAD) docs(alpha): a"
expect "commit's files" "$(files_of)" "A	alpha/briefs/a.md"
expect "another's staged file" "$(staged)" "A	alpha/briefs/other.md"
in_dir "$tmp/elsewhere" commit -m other briefs/other.md >/dev/null
echo two >"$brief/a.md"
echo new >"$notes/dc/alpha/STATUS.md"
in_dir "$repos/alpha" commit -m two "$brief/a.md" "$notes/dc/alpha/STATUS.md" >/dev/null
expect "full paths, another project" "$(files_of)" "M	alpha/briefs/a.md
M	dc/alpha/STATUS.md"
echo three >"$brief/a.md"
in_dir "$tmp" commit -m three "$brief/a.md" >/dev/null
echo x >"$brief/star*.md"
echo y >"$brief/starry.md"
in_dir "$repos/alpha" commit -m literal 'briefs/star*.md' >/dev/null
expect "a path is literal" "$(files_of)" "A	alpha/briefs/star*.md"
rm "$brief/starry.md"
rm "$brief/a.md"
in_dir "$repos/alpha" commit -m gone briefs/a.md >/dev/null
expect "a deleted file" "$(files_of)" "D	alpha/briefs/a.md"
git -C "$notes" rm -q alpha/briefs/other.md
in_dir "$repos/alpha" commit -m staged-gone briefs/other.md >/dev/null
expect "a staged removal" "$(files_of)" "D	alpha/briefs/other.md"
echo far >"$brief/far.md"
in_dir "$tmp/old-worktree" commit -m far "$brief/far.md" >/dev/null
expect "a full path from an unmoved repo" "$(files_of)" "A	alpha/briefs/far.md"
ok "commit"

echo pending >"$brief/pending.md"
mkdir -p "$notes/alpha/files/b"
echo dump >"$notes/alpha/files/b/dump.txt"
echo png >"$brief/shot.png"
ln -s "$tmp" "$notes/alpha/out"
before=$(head_of)
a=$repos/alpha
refused 2 "needs -m" "$a" commit briefs/pending.md
refused 2 "needs -m" "$a" commit -m '' briefs/pending.md
refused 2 "needs a message" "$a" commit briefs/pending.md -m
refused 2 "files to commit" "$a" commit -m x
refused 2 "unknown option" "$a" commit -a -m x
refused 2 "still in it" "$repos/old" commit -m x briefs/pending.md
refused 2 "give its full path" "$tmp" commit -m x briefs/pending.md
refused 2 "outside the notes repo" "$a" commit -m x briefs/pending.md "$tmp/gitconfig"
refused 2 "outside the notes repo" "$a" commit -m x ../../../gitconfig
refused 2 "outside the notes repo" "$a" commit -m x "$notes/.."
refused 2 "outside the notes repo" "$a" commit -m x out/gitconfig
refused 2 "is a directory" "$a" commit -m x briefs
refused 2 "is a directory" "$a" commit -m x briefs/
refused 2 "no such file" "$a" commit -m x briefs/pending.md briefs/absent.md
git -C "$notes" rm -q -r alpha/plans
refused 2 "no such file" "$a" commit -m x plans
git -C "$notes" reset -q HEAD -- alpha/plans
git -C "$notes" checkout -q -- alpha/plans
refused 2 "stay outside git" "$a" commit -m x briefs/pending.md files/b/dump.txt
refused 2 "stay outside git" "$a" commit -m x briefs/shot.png
refused 1 "nothing changed" "$a" commit -m x STATUS.md
expect "commits after refusals" "$(head_of)" "$before"
expect "staged after refusals" "$(staged)" ""
ok "commit refusals"

before=$(head_of)
GIT_AUTHOR_EMAIL=t@example.invalid refused 1 \
    "the author's email is t@example.invalid, a test's; it comes from the environment variable GIT_AUTHOR_EMAIL" \
    "$a" commit -m x briefs/pending.md
GIT_COMMITTER_EMAIL=t@example.invalid refused 1 \
    "the committer's email is t@example.invalid, a test's; it comes from the environment variable GIT_COMMITTER_EMAIL" \
    "$a" commit -m x briefs/pending.md
GIT_AUTHOR_EMAIL=T@EXAMPLE.INVALID refused 1 "the author's email is T@EXAMPLE.INVALID" "$a" commit -m x briefs/pending.md
(
    unset GIT_AUTHOR_EMAIL GIT_COMMITTER_EMAIL
    printf '[user]\n\temail = t@example.invalid\n' >"$GIT_CONFIG_GLOBAL"
    refused 1 "the author's email is t@example.invalid, a test's; it comes from user.email in $GIT_CONFIG_GLOBAL" \
        "$a" commit -m x briefs/pending.md
    printf '[user]\n\temail = t@localhost\n[committer]\n\temail = c@example.invalid\n' >"$GIT_CONFIG_GLOBAL"
    refused 1 "it comes from committer.email in $GIT_CONFIG_GLOBAL" "$a" commit -m x briefs/pending.md
)
: >"$GIT_CONFIG_GLOBAL"
expect "commits under a test's email" "$(head_of)" "$before"
expect "staged under a test's email" "$(staged)" ""
echo near >"$brief/near.md"
GIT_AUTHOR_EMAIL=x@invalid.example.org GIT_COMMITTER_EMAIL=x@invalid.example.org \
    in_dir "$a" commit -m near briefs/near.md >/dev/null
expect "an address that only holds the word" "$(files_of)" "A	alpha/briefs/near.md"
ok "a test's email"

exec 8>"$notes/.git/workflow-notes.lock"
flock 8
WORKFLOW_NOTES_WAIT_SECONDS=1 refused 1 "held the notes repo" "$a" commit -m x briefs/pending.md
expect "staged while locked" "$(staged)" ""
exec 8>&-
ok "lock held"

before=$(head_of)
pids=()
for i in {1..20}; do
    echo "$i" >"$brief/p$i.md"
done
for i in {1..20}; do
    in_dir "$a" commit -m "p$i" "briefs/p$i.md" >"$tmp/out$i" 2>&1 &
    pids+=("$!")
done
for i in {1..20}; do
    wait "${pids[i - 1]}" || fail "commit $i of 20: $(<"$tmp/out$i")"
done
expect "20 commits" "$(git -C "$notes" rev-list --count "$before..HEAD")" 20
for i in {1..20}; do
    sha=$(git -C "$notes" log --format=%H --grep "^p$i\$" "$before..HEAD")
    expect "commit p$i" "$(git -C "$notes" show --name-only --format= "$sha")" "alpha/briefs/p$i.md"
done
ok "20 commits at once"

# hook
hook() { # <event> <cwd>
    jq -n --arg event "$1" --arg cwd "$2" '{hook_event_name: $event, cwd: $cwd}' | "$tool" hook
}
base="This project's notes are in $notes/alpha, outside the code repo. STATUS.md, plans/, briefs/ and LEAD.md in \
the rules, the agent definitions, briefs and messages mean the ones there. Write them by full path, and commit each \
change with workflow-notes commit -m \"docs(alpha): ...\" <paths relative to that folder>. Images, recordings and \
dumps go in its files/<brief>/, which git ignores."
no_agents=" The code repo has no AGENTS.md: take its commands from the build files and your brief; the lead writes \
one before starting a worker."
for event in SessionStart SubagentStart; do
    out=$(hook "$event" "$tmp/elsewhere")
    expect "$event name" "$(jq -r .hookSpecificOutput.hookEventName <<<"$out")" "$event"
    expect "$event text" "$(jq -r .hookSpecificOutput.additionalContext <<<"$out")" "$base$no_agents"
done
text() { hook SessionStart "$a" | jq -r .hookSpecificOutput.additionalContext; }
echo agents >"$a/CLAUDE.md"
expect "with CLAUDE.md" "$(text)" "$base"
mv "$a/CLAUDE.md" "$a/AGENTS.md"
expect "with AGENTS.md" "$(text)" "$base"
echo lead >"$notes/alpha/LEAD.md"
echo private >"$notes/alpha/PRIVATE.md"
expect "with LEAD.md and PRIVATE.md" "$(text)" "$base It has a LEAD.md, which the lead reads after the shared one. \
Read its PRIVATE.md before starting: details that must not go into the code repo."
expect "by path" "$(jq -n --arg cwd "$a" '{hook_event_name: "SessionStart", cwd: $cwd}' | bash "$script" hook)" \
    "$(hook SessionStart "$a")"
ok "hook in a moved repo"

for at in "$repos/old" "$tmp" "$notes/alpha" "$tmp/absent"; do
    expect "hook in $at" "$(hook SessionStart "$at")" ""
done
expect "another event" "$(hook Stop "$a")" ""
for input in '' 'not json' '[1]' '{}' '{"hook_event_name":"SessionStart"}' \
    '{"hook_event_name":"SessionStart","cwd":"."}'; do
    status=0
    out=$(cd "$a" && "$tool" hook <<<"$input" 2>&1) || status=$?
    expect "hook on '$input'" "$status:$out" "0:"
done
ok "hook says nothing"

for args in '' nope 'dir a b' 'init a b'; do
    # shellcheck disable=SC2086
    refused 2 "see --help" "$a" $args
done
[[ $("$tool" --help) == "Usage: workflow-notes"* ]] || fail "--help"
ok "bad arguments"

# sync
s=$tmp/sync
here=$s/here there=$s/there
change() { # <repo> <file> <content>
    mkdir -p "$(dirname -- "$1/$2")"
    echo "$3" >"$1/$2"
    git -C "$1" add -f -- "$2"
    git -C "$1" commit -q -m "$2: $3"
}
publish() { # <file> <content>
    change "$there" "$1" "$2"
    git -C "$there" push -q origin main
}
setup() {
    rm -rf -- "${tmp:?}/sync"
    mkdir -p "$s/tmp"
    git init -q --bare -b main "$s/origin.git"
    git init -q -b main "$there"
    git -C "$there" remote add origin "$s/origin.git"
    echo '*.ignored' >"$there/.gitignore"
    echo a >"$there/a"
    echo b >"$there/b"
    git -C "$there" add .
    git -C "$there" commit -q -m start
    git -C "$there" push -q origin main
    git clone -q "$s/origin.git" "$here"
}
run_sync() { (cd "$tmp" && TMPDIR=$s/tmp WORKFLOW_NOTES_DIR=$here "$tool" sync); }
here_state() {
    git -C "$here" rev-parse HEAD
    git -C "$here" rev-parse --abbrev-ref HEAD
    git -C "$here" status --porcelain -uall --ignored
    git -C "$here" diff HEAD
    git -C "$here" diff --cached
    git -C "$here" worktree list
    ls -A "$s/tmp"
}
state() {
    here_state
    git -C "$s/origin.git" rev-parse main
}
sync_refused() { # <message part>
    local before
    before=$(state)
    TMPDIR=$s/tmp WORKFLOW_NOTES_DIR=$here refused 1 "$1" "$tmp" sync
    expect "state after '$1'" "$(state)" "$before"
}
here_head() { git -C "$here" rev-parse HEAD; }
origin_head() { git -C "$s/origin.git" rev-parse main; }
pre_push() { # the hook's body on stdin
    {
        printf '#!%s\n' "$(command -v bash)"
        # shellcheck disable=SC2016
        echo 'unset $(git rev-parse --local-env-vars)'
        cat
    } >"$here/.git/hooks/pre-push"
    chmod +x "$here/.git/hooks/pre-push"
}

setup
expect "nothing to do" "$(run_sync)" "up to date"
change "$here" c one
change "$here" c two
echo staged >"$here/b"
git -C "$here" add b
expect "ahead" "$(run_sync)" "pushed 2"
expect "origin after a push" "$(origin_head)" "$(here_head)"
expect "staged after a push" "$(git -C "$here" diff --cached --name-status)" "M	b"
ok "sync: up to date and ahead"

setup
publish a theirs
echo edited >"$here/b"
echo loose >"$here/u"
echo fresh >"$here/n"
git -C "$here" add n
expect "behind" "$(run_sync)" "took 1 from origin"
expect "HEAD when behind" "$(here_head)" "$(origin_head)"
expect "files kept" "$(cat "$here/a" "$here/b" "$here/u" "$here/n")" "theirs
edited
loose
fresh"
expect "nothing staged" "$(git -C "$here" diff --cached --name-status)" ""
git -C "$there" rm -q a
git -C "$there" commit -q -m gone
git -C "$there" push -q origin main
expect "behind a removal" "$(run_sync)" "took 1 from origin"
[[ ! -e $here/a ]] || fail "a file removed on origin stayed"
ok "sync: behind"

setup
publish a theirs
change "$here" c one
change "$here" c two
echo edited >"$here/b"
expect "diverged" "$(run_sync)" "took 1, pushed 2"
expect "merges" "$(git -C "$here" rev-list --merges --count HEAD)" 0
expect "HEAD when diverged" "$(here_head)" "$(origin_head)"
expect "files when diverged" "$(cat "$here/a" "$here/b" "$here/c")" "theirs
edited
two"
expect "one worktree" "$(git -C "$here" worktree list | wc -l)" 1
expect "temp directory" "$(ls -A "$s/tmp")" ""
ok "sync: diverged"

setup
change "$here" c one
publish d other
git -C "$there" fetch -q "$here" main
git -C "$there" cherry-pick FETCH_HEAD >/dev/null
git -C "$there" push -q origin main
before=$(origin_head)
expect "picked on origin" "$(run_sync)" "took 2 from origin"
expect "nothing pushed" "$(origin_head)" "$before"
expect "HEAD after a pick" "$(here_head)" "$before"
ok "sync: our commit is on origin"

setup
publish a theirs
change "$here" a ours
sync_refused "conflict with origin's in: a"
ok "sync: conflict"

blocked="uncommitted changes here:"
setup
publish a theirs
echo edited >"$here/a"
sync_refused "$blocked a"
change "$here" c ours
sync_refused "$blocked a"
setup
publish a theirs
echo edited >"$here/a"
git -C "$here" add a
sync_refused "$blocked a"
setup
publish n theirs
echo loose >"$here/n"
sync_refused "$blocked n"
setup
publish z.ignored theirs
echo mine >"$here/z.ignored"
sync_refused "$blocked z.ignored"
expect "ignored file" "$(<"$here/z.ignored")" mine
setup
publish x/y theirs
echo loose >"$here/x"
sync_refused "can't follow origin"
grep -qF "'x" "$tmp/err" || fail "x isn't named: $(<"$tmp/err")"
ok "sync: files in the way"

setup
change "$here" c ours
pre_push <<EOF
git -C "$there" commit -q --allow-empty -m race
git -C "$there" push -q origin main
EOF
before=$(here_state)
TMPDIR=$s/tmp WORKFLOW_NOTES_DIR=$here refused 1 "the push to origin failed" "$tmp" sync
expect "here after a rejected push" "$(here_state)" "$before"
expect "origin after a rejected push" "$(origin_head)" "$(git -C "$there" rev-parse HEAD)"
rm "$here/.git/hooks/pre-push"
expect "the next sync" "$(run_sync)" "took 1, pushed 1"
ok "sync: rejected push"

setup
change "$here" c ours
pre_push <<EOF
cd "$here" || exit 1
echo mid >mid
status=0
WORKFLOW_NOTES_WAIT_SECONDS=1 "$tool" commit -m mid "$here/mid" >"$s/mid" 2>&1 || status=\$?
echo "\$status" >>"$s/mid"
EOF
expect "sync around a commit" "$(run_sync)" "pushed 1"
expect "exit of a commit mid-sync" "$(tail -n 1 "$s/mid")" 1
grep -qF "held the notes repo" "$s/mid" || fail "a commit mid-sync: $(<"$s/mid")"
ok "sync: holds the lock"

setup
publish a theirs
git -C "$here" checkout -q -b other
sync_refused "not on main"
git -C "$here" checkout -q --detach
sync_refused "not on main"
setup
git -C "$here" branch other
change "$here" a ours
git -C "$here" checkout -q other
change "$here" a side
git -C "$here" checkout -q main
! git -C "$here" merge -q other >/dev/null 2>&1 || fail "the merge didn't conflict"
sync_refused "unfinished merge"
setup
git -C "$here" remote remove origin
sync_refused "no remote origin"
setup
git -C "$here" remote set-url origin "$s/absent"
sync_refused "the fetch from origin failed"
setup
publish a theirs
before=$(state)
WORKFLOW_NOTES_DIR=$here refused 2 "see --help" "$tmp" sync x
expect "state after an argument" "$(state)" "$before"
exec 8>"$here/.git/workflow-notes.lock"
flock 8
WORKFLOW_NOTES_WAIT_SECONDS=1 sync_refused "held the notes repo"
exec 8>&-
ok "sync refusals"
