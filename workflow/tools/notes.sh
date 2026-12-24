#!/usr/bin/env bash
# Finds, starts and commits a project's notes folder in the notes repo, syncs that repo with its origin, and tells
# an agent about the folder as a hook.
# The design and the reasons are in plans/notes.md of the claude repo.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: workflow-notes dir [<path>]
       workflow-notes commit -m <message> <path>...
       workflow-notes init [<path>]
       workflow-notes sync
       workflow-notes hook

  dir [<path>]   print the notes folder of the repo holding <path> (default: here): in the notes repo once the
                 repo has moved there, its main checkout while its notes are in it; exit 1 when it has neither
  commit         commit exactly these files in the notes repo. Relative paths are taken from this project's
                 folder; absolute ones may be anywhere in the notes repo. It refuses when the author's or
                 committer's email ends in .invalid, as a test's does
  init [<path>]  start the notes folder of a repo that has none, and print it
  sync           pull and push the notes repo's main without touching uncommitted files. It stops, changing
                 nothing, on a conflict or when an incoming file has uncommitted changes. When it takes commits
                 in, staged files become unstaged, and their content in the checkout stays
  hook           read a SessionStart or SubagentStart hook's JSON on stdin and, in a moved repo, print the
                 context about its notes folder

The notes repo is ~/repos/notes (WORKFLOW_NOTES_DIR). A project's folder has the same path in it as its main
checkout has under ~/repos (WORKFLOW_REPOS_DIR), and counts once it holds a STATUS.md.
EOF
}

die() {
    echo "workflow-notes: $*" >&2
    exit 2
}

fail() {
    echo "workflow-notes: $*" >&2
    exit 1
}

bad_usage() {
    echo "workflow-notes: $* (see --help)" >&2
    exit 2
}

# A git hook's environment would point every git command here at its own repo.
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars)

notes=$(realpath -m -- "${WORKFLOW_NOTES_DIR:-$HOME/repos/notes}")
repos=$(realpath -m -- "${WORKFLOW_REPOS_DIR:-$HOME/repos}")

# Sets `checkout` to the main checkout of the repo holding the directory.
main_checkout() {
    local common top
    common=$(git -C "$1" rev-parse --path-format=absolute --git-common-dir 2>/dev/null) || return 1
    if [[ $common == */.git ]]; then
        top=${common%/.git}
    else
        top=$(git -C "$1" rev-parse --show-toplevel 2>/dev/null) || return 1
    fi
    checkout=$(realpath -- "$top")
}

# Sets `state` (moved, unmoved or none), `folder` and `checkout` for an existing path.
locate() {
    local at
    state=none folder='' checkout=''
    at=$(realpath -- "$1") || return 0
    [[ -d $at ]] || at=${at%/*}
    if [[ $at == "$notes" || $at == "$notes"/* ]]; then
        while [[ $at == "$notes"/* ]]; do
            if [[ -f $at/STATUS.md ]]; then
                state=moved folder=$at
                return 0
            fi
            at=${at%/*}
        done
        return 0
    fi
    main_checkout "${at:-/}" || return 0
    if [[ $checkout == "$repos"/* && -f $notes/${checkout#"$repos"/}/STATUS.md ]]; then
        state=moved folder=$notes/${checkout#"$repos"/}
    elif [[ -f $checkout/STATUS.md ]] && grep -qsF workflow/RULES.md "$checkout/AGENTS.md"; then
        state=unmoved folder=$checkout
    fi
}

lock_notes() {
    local fd wait=${WORKFLOW_NOTES_WAIT_SECONDS:-30}
    exec {fd}>"$notes/.git/workflow-notes.lock"
    flock -w "$wait" "$fd" || fail "another commit or sync has held the notes repo for $wait seconds"
}

notes_git() {
    GIT_LITERAL_PATHSPECS=1 git -C "$notes" "$@"
}

in_index() {
    local -a entries
    mapfile -d '' -t entries < <(notes_git ls-files -z -- "$1")
    [[ ${#entries[@]} == 1 && ${entries[0]} == "$1" ]]
}

# <message> <path in the notes repo>...; the lock is held. Returns 1 when the paths hold no change.
commit_paths() {
    local message=$1 path
    local -a add=()
    shift
    for path in "$@"; do
        # `git add` fails on a removal that is already staged.
        if [[ -e $notes/$path || -L $notes/$path ]] || in_index "$path"; then
            add+=("$path")
        fi
    done
    # With no paths, `add -A` would take everything.
    ((${#add[@]} == 0)) || notes_git add -A -- "${add[@]}"
    ! notes_git diff --cached --quiet -- "$@" || return 1
    notes_git commit -q -m "$message" -- "$@"
}

print_dir() {
    local path=${1-.}
    [[ -e $path ]] || fail "no such path: $path"
    locate "$path"
    [[ $state != none ]] || fail "no notes folder for $(realpath -- "$path")"
    echo "$folder"
}

# A test that wrote a real setting or left its variable behind.
check_identity() {
    local role ident email variable key setting
    for role in author committer; do
        # When git can't tell, the commit says why.
        ident=$(git -C "$notes" var "GIT_${role^^}_IDENT" 2>/dev/null) || continue
        email=${ident##*<}
        email=${email%%>*}
        [[ ${email,,} == *.invalid ]] || continue
        variable=GIT_${role^^}_EMAIL
        if [[ -n ${!variable+set} ]]; then
            setting="the environment variable $variable"
        else
            key=$role.email
            if ! setting=$(git -C "$notes" config --show-origin --get "$key"); then
                key=user.email
                setting=$(git -C "$notes" config --show-origin --get "$key") || key=''
            fi
            setting=${setting%%$'\t'*}
            if [[ -n $key ]]; then
                setting="$key in ${setting#file:}"
            else
                setting="the environment variable EMAIL"
            fi
        fi
        fail "the $role's email is $email, a test's; it comes from $setting"
    done
}

commit() {
    local message='' path full base abs rel
    local -a paths=() rels=()
    while (($#)); do
        case $1 in
            -m)
                (($# > 1)) || bad_usage "-m needs a message"
                message=$2
                shift 2
                ;;
            --)
                shift
                paths+=("$@")
                break
                ;;
            -*) bad_usage "unknown option $1" ;;
            *)
                paths+=("$1")
                shift
                ;;
        esac
    done
    [[ -n $message ]] || bad_usage "commit needs -m <message>"
    ((${#paths[@]})) || bad_usage "commit needs the files to commit"
    locate .
    [[ -e $notes/.git ]] || die "no notes repo ($notes)"
    for path in "${paths[@]}"; do
        [[ -n $path ]] || die "empty path"
        full=$path
        if [[ $path != /* ]]; then
            [[ $state != unmoved ]] ||
                die "this repo's notes are still in it: commit them with git commit on your branch"
            [[ $state == moved ]] || die "no notes folder here to take $path from; give its full path"
            full=$folder/$path
        fi
        while [[ $full == */ && $full != / ]]; do full=${full%/}; done
        base=${full##*/}
        # The file itself isn't resolved, so that a symlink is committed as one.
        if [[ $base == . || $base == .. || -z $base ]]; then
            abs=$(realpath -m -- "$full")
        else
            abs=$(realpath -m -- "${full%/*}/")
            abs=${abs%/}/$base
        fi
        [[ $abs == "$notes"/* ]] || die "$path is outside the notes repo ($notes)"
        rel=${abs#"$notes"/}
        if [[ -d $abs && ! -L $abs ]]; then
            die "$path is a directory; name the files"
        elif [[ -e $abs || -L $abs ]]; then
            ! git -C "$notes" check-ignore -q -- "$abs" ||
                die "git ignores $path: files/ and images stay outside git"
        elif ! in_index "$rel" && [[ $(git -C "$notes" cat-file -t "HEAD:$rel" 2>/dev/null) != blob ]]; then
            die "no such file: $path"
        fi
        rels+=("$rel")
    done
    check_identity
    lock_notes
    commit_paths "$message" "${rels[@]}" || fail "nothing changed in: ${paths[*]}"
    echo "$(git -C "$notes" rev-parse --short HEAD) $message"
}

init() {
    local path=${1-.} at rel dir here status_template plan_template common
    [[ -e $path ]] || die "no such path: $path"
    at=$(realpath -- "$path")
    [[ -d $at ]] || at=${at%/*}
    main_checkout "$at" || die "not in a git repo: $at"
    [[ $checkout == "$repos"/* ]] || die "$checkout is not under $repos"
    [[ $checkout != "$notes" && $checkout != "$notes"/* ]] || die "$checkout is the notes repo"
    rel=${checkout#"$repos"/}
    dir=$notes/$rel
    [[ ! -f $dir/STATUS.md ]] || die "$checkout already has its notes in $dir"
    [[ ! -e $checkout/STATUS.md && ! -e $checkout/plans ]] ||
        die "$checkout holds its own notes (STATUS.md or plans/): the migration moves those"
    here=$(dirname -- "${BASH_SOURCE[0]}")
    status_template=${workflow_status_template:-$here/../STATUS.md}
    plan_template=${workflow_plan_template:-$here/../plans/PLAN.md}
    [[ -f $status_template && -f $plan_template ]] || die "the templates are missing ($status_template)"

    mkdir -p -- "$notes"
    [[ -e $notes/.git ]] || git -C "$notes" init -q -b main
    lock_notes
    if ! git -C "$notes" cat-file -e HEAD:.gitignore 2>/dev/null; then
        [[ -e $notes/.gitignore ]] ||
            printf '%s\n' files/ '*.png' '*.jpg' '*.jpeg' '*.gif' '*.webp' '*.bmp' '*.mp4' '*.webm' >"$notes/.gitignore"
        commit_paths "docs(notes): start the notes repo" .gitignore || true
    fi
    mkdir -p -- "$dir/plans" "$dir/briefs/done"
    # Files a half-made migration left are kept.
    [[ -e $dir/plans/PLAN.md ]] ||
        printf '%s\n' "$(awk '/^## / { exit } { print }' "$plan_template")" >"$dir/plans/PLAN.md"
    [[ -e $dir/briefs/done/.gitkeep ]] || : >"$dir/briefs/done/.gitkeep"
    # Written last: it is what marks the repo as moved.
    awk -v now="$(date '+%Y-%m-%d %H:%M')" \
        '/^#/ { if (n++) print ""; sub(/<YYYY-MM-DD HH:MM>/, now); print }' "$status_template" >"$dir/STATUS.md"
    commit_paths "docs(${checkout##*/}): start the notes" \
        "$rel/STATUS.md" "$rel/plans/PLAN.md" "$rel/briefs/done/.gitkeep" || true

    if ! git -C "$checkout" check-ignore -q .claude/worktrees/x; then
        common=$(git -C "$checkout" rev-parse --path-format=absolute --git-common-dir)
        mkdir -p -- "$common/info"
        # The file may not end in a newline.
        [[ ! -s $common/info/exclude || -z $(tail -c 1 "$common/info/exclude") ]] || echo >>"$common/info/exclude"
        echo '/.claude/worktrees/' >>"$common/info/exclude"
    fi
    echo "$dir"
}

join_names() {
    local joined
    printf -v joined '%s, ' "$@"
    echo "${joined%, }"
}

# The temporary directory holding a rebase's worktree, while there is one.
sync_dir=''

remove_sync_worktree() {
    [[ -n $sync_dir ]] || return 0
    notes_git worktree remove --force --force "$sync_dir/notes" >/dev/null 2>&1 || true
    rm -rf -- "${sync_dir:?}" || true
    notes_git worktree prune >/dev/null 2>&1 || true
    sync_dir=''
}

# <head> <theirs>: sets `new` to our commits rebased onto origin's, without touching the checkout.
rebase_apart() {
    local output
    local -a names
    sync_dir=$(mktemp -d)
    trap remove_sync_worktree EXIT
    notes_git worktree add -q --detach "$sync_dir/notes" "$1"
    if ! output=$(git -C "$sync_dir/notes" -c gc.auto=0 -c maintenance.auto=false \
        rebase -q --no-autostash --no-update-refs "$2" 2>&1); then
        mapfile -d '' -t names < <(git -C "$sync_dir/notes" diff -z --name-only --diff-filter=U)
        git -C "$sync_dir/notes" rebase --abort >/dev/null 2>&1 || true
        ((${#names[@]} == 0)) || fail "our commits conflict with origin's in: $(join_names "${names[@]}")"
        fail "the rebase onto origin failed: $output"
    fi
    new=$(git -C "$sync_dir/notes" rev-parse HEAD)
    remove_sync_worktree
    trap - EXIT
}

# <head> <new>: fails unless the checkout can move between them and keep what isn't committed.
check_blocked() {
    local path output
    local -a changed unstaged cached added names=()
    local -A edited=() blocked=()
    mapfile -d '' -t changed < <(notes_git diff -z --name-only --no-renames "$1" "$2")
    wait "$!"
    mapfile -d '' -t unstaged < <(notes_git diff -z --name-only --no-renames HEAD)
    wait "$!"
    mapfile -d '' -t cached < <(notes_git diff -z --name-only --no-renames --cached HEAD)
    wait "$!"
    mapfile -d '' -t added < <(notes_git diff -z --name-only --no-renames --diff-filter=A "$1" "$2")
    wait "$!"
    for path in "${unstaged[@]}" "${cached[@]}"; do
        edited[$path]=1
    done
    for path in "${changed[@]}"; do
        [[ -z ${edited[$path]-} ]] || blocked[$path]=1
    done
    # Ignored files too, which `reset --keep` overwrites without a word.
    for path in "${added[@]}"; do
        [[ ! -e $notes/$path && ! -L $notes/$path ]] || blocked[$path]=1
    done
    for path in "${changed[@]}"; do
        [[ -z ${blocked[$path]-} ]] || names+=("$path")
    done
    ((${#names[@]} == 0)) || fail "origin changes files with uncommitted changes here: $(join_names "${names[@]}")"
    notes_git update-index -q --refresh >/dev/null || true
    output=$(notes_git read-tree -n -m -u "$1" "$2" 2>&1) || fail "the checkout can't follow origin: $output"
}

# <head> <new>: moves the checkout, unless a commit made without the lock has moved it.
follow() {
    if [[ $(notes_git rev-parse HEAD) != "$1" || $(notes_git symbolic-ref -q --short HEAD) != main ]]; then
        echo "workflow-notes: HEAD moved during the sync" >&2
        return 1
    fi
    notes_git reset -q --keep "$2"
}

# Not named `sync`, which is a command.
sync_notes() {
    local ssh head theirs new took pushed message
    [[ -e $notes/.git ]] || die "no notes repo ($notes)"
    lock_notes
    [[ $(notes_git symbolic-ref -q --short HEAD) == main ]] || fail "$notes is not on main"
    ! notes_git rev-parse -q --verify MERGE_HEAD >/dev/null || fail "$notes has an unfinished merge"
    [[ -z $(notes_git ls-files -u) ]] || fail "$notes has unmerged files"
    notes_git remote get-url origin >/dev/null 2>&1 || fail "$notes has no remote origin"

    # The lock is held: a prompt or a dead connection must end the run.
    ssh=${GIT_SSH_COMMAND:-$(notes_git config core.sshCommand || true)}
    export GIT_TERMINAL_PROMPT=0
    export GIT_SSH_COMMAND="${ssh:-ssh} -o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=5\
 -o ServerAliveCountMax=3"

    # A background gc would inherit the lock and hold it.
    notes_git -c gc.auto=0 -c maintenance.auto=false \
        fetch -q origin +refs/heads/main:refs/remotes/origin/main || fail "the fetch from origin failed"
    head=$(notes_git rev-parse --verify HEAD)
    theirs=$(notes_git rev-parse --verify refs/remotes/origin/main)
    if [[ $head == "$theirs" ]]; then
        echo "up to date"
        return 0
    fi
    took=$(notes_git rev-list --count "$head..$theirs")
    if ((took == 0)); then
        new=$head
    elif notes_git merge-base --is-ancestor "$head" "$theirs"; then
        new=$theirs
    else
        rebase_apart "$head" "$theirs"
    fi
    [[ $new == "$head" ]] || check_blocked "$head" "$new"

    pushed=$(notes_git rev-list --count "$theirs..$new")
    if ((pushed)); then
        notes_git push -q origin "$new:refs/heads/main" ||
            fail "the push to origin failed; the checkout is unchanged (origin may have moved: run sync again)"
    fi
    if [[ $new != "$head" ]] && ! follow "$head" "$new"; then
        message="the checkout didn't follow origin"
        ((!pushed)) || message="pushed $pushed to origin, but the checkout didn't follow"
        fail "$message"
    fi
    if ((!took)); then
        echo "pushed $pushed"
    elif ((!pushed)); then
        echo "took $took from origin"
    else
        echo "took $took, pushed $pushed"
    fi
}

hook() {
    local input event cwd text
    input=$(cat) || return 0
    event=$(jq -r '.hook_event_name // empty' <<<"$input") || return 0
    [[ $event == SessionStart || $event == SubagentStart ]] || return 0
    cwd=$(jq -r '.cwd // empty' <<<"$input") || return 0
    [[ $cwd == /* && -d $cwd ]] || return 0
    locate "$cwd"
    # A session inside the notes repo is not a moved code repo.
    [[ $state == moved && -n $checkout ]] || return 0
    text="This project's notes are in $folder, outside the code repo. STATUS.md, plans/, briefs/ and LEAD.md in the \
rules, the agent definitions, briefs and messages mean the ones there. Write them by full path, and commit each change \
with workflow-notes commit -m \"docs(${folder##*/}): ...\" <paths relative to that folder>. Images, recordings and \
dumps go in its files/<brief>/, which git ignores."
    [[ ! -f $folder/LEAD.md ]] || text+=" It has a LEAD.md, which the lead reads after the shared one."
    [[ ! -f $folder/PRIVATE.md ]] ||
        text+=" Read its PRIVATE.md before starting: details that must not go into the code repo."
    [[ -e $checkout/AGENTS.md || -e $checkout/CLAUDE.md ]] ||
        text+=" The code repo has no AGENTS.md: take its commands from the build files and your brief; the lead \
writes one before starting a worker."
    jq -n --arg event "$event" --arg text "$text" \
        '{hookSpecificOutput: {hookEventName: $event, additionalContext: $text}}'
}

command=${1-}
(($# == 0)) || shift
case $command in
    dir)
        (($# <= 1)) || bad_usage "dir takes one path"
        print_dir "$@"
        ;;
    commit) commit "$@" ;;
    init)
        (($# <= 1)) || bad_usage "init takes one path"
        init "$@"
        ;;
    sync)
        (($# == 0)) || bad_usage "sync takes no arguments"
        sync_notes
        ;;
    hook)
        # A hook must never get in the session's way.
        if (($# == 0)) && out=$(hook 2>/dev/null) && [[ -n $out ]]; then
            printf '%s\n' "$out"
        fi
        ;;
    --help | -h) usage ;;
    '') bad_usage "needs a command" ;;
    *) bad_usage "unknown command $command" ;;
esac
