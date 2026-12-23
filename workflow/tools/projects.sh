#!/usr/bin/env bash
# Lists the repos that use the workflow and whether the orchestrator's note on each is older than its STATUS.md.
# The design and the reasons are in plans/orchestrator.md of the claude repo.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: workflow-projects [--dir]

  (no argument)  list the repos using the workflow, sorted by path, one per line:
                   <new|changed|current>  <repo>  status <STATUS.md modified>  read <note's "Read:" time, or never>
                 new: no note yet; changed: STATUS.md was modified since the note was read, or the note has no
                 valid "Read: YYYY-MM-DD HH:MM" line. Then "gone  <note>" for each note whose repo wasn't found
  --dir          print the orchestrator's data directory

The notes are projects/<repo>.md in the data directory (WORKFLOW_ORCHESTRATOR_DIR). A repo is a directory up to
3 levels under ~/repos (WORKFLOW_REPOS_DIR) with a .git and a STATUS.md, and an AGENTS.md naming workflow/RULES.md
or a note.
EOF
}

die() {
    echo "workflow-projects: $*" >&2
    exit 2
}

bad_usage() {
    echo "workflow-projects: $* (see --help)" >&2
    exit 2
}

data=${WORKFLOW_ORCHESTRATOR_DIR:-$HOME/.claude/orchestrator}

# Sets `read_at` to the note's time, or to nothing when it has no valid one.
read_note() {
    local line when=''
    read_at=''
    while IFS= read -r line || [[ -n $line ]]; do
        if [[ $line =~ ^Read:\ ([0-9]{4}-[0-9]{2}-[0-9]{2}\ [0-9]{2}:[0-9]{2})[[:space:]]*$ ]]; then
            when=${BASH_REMATCH[1]}
            break
        fi
    done <"$1"
    [[ -n $when && $(date -d "$when" '+%Y-%m-%d %H:%M' 2>/dev/null) == "$when" ]] || return 0
    read_at=$when
}

list() {
    local root=${WORKFLOW_REPOS_DIR:-$HOME/repos} status repo note modified state
    root=${root%/}
    [[ -d $root/ ]] || die "no repos directory ($root)"
    local -A found=()
    while IFS= read -r -d '' status; do
        repo=${status%/STATUS.md}
        [[ $repo != "$root" && -e $repo/.git && -f $status ]] || continue
        note=$data/projects/${repo##*/}.md
        if [[ ! -f $note ]] && ! grep -qsF workflow/RULES.md "$repo/AGENTS.md"; then
            continue
        fi
        found[$note]=1
        modified=$(date -r "$status" '+%Y-%m-%d %H:%M')
        read_at=''
        if [[ ! -f $note ]]; then
            state=new
        else
            read_note "$note"
            if [[ -z $read_at || ! $modified < $read_at ]]; then
                state=changed
            else
                state=current
            fi
        fi
        echo "$state  $repo  status $modified  read ${read_at:-never}"
    done < <(
        find "$root/" -mindepth 1 -maxdepth 4 \
            \( -type d \( -name '.*' -o -name node_modules -o -name target \) -prune \) -o \
            \( -name STATUS.md -print0 \) | LC_ALL=C sort -z
    )
    for note in "$data"/projects/*.md; do
        [[ -f $note && -z ${found[$note]-} ]] || continue
        echo "gone  $note"
    done
}

case $#:${1-} in
    0:) list ;;
    1:--dir) echo "$data" ;;
    1:--help | 1:-h) usage ;;
    *) bad_usage "takes no argument but --dir" ;;
esac
