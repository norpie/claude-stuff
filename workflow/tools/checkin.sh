#!/usr/bin/env bash
# The lead's check-in: prints a few lines about what needs a look, and nothing when all is well.
#
#   tools/checkin.sh
#
# Checks: files two worktrees both changed; low free disk; and, only when something can be cleared, which
# worktrees and `worktree-*` branches are already in main. Branches named in .claude/parked-branches.txt (one per
# line, `#` comments) are skipped there. It only reports.
set -euo pipefail
here=$(cd -- "$(dirname -- "$0")/.." && pwd)
main=$(dirname -- "$(git -C "$here" rev-parse --path-format=absolute --git-common-dir)")
out=()
say() { out+=("$*"); }

tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT
wts=()
for wt in "$main"/.claude/worktrees/*/; do
    [[ -d $wt ]] || continue
    wt=${wt%/}
    wts+=("$wt")
    name=$(basename -- "$wt")
    {
        git -C "$wt" diff --name-only main...HEAD 2>/dev/null || true
        git -C "$wt" diff --name-only HEAD 2>/dev/null || true
        git -C "$wt" ls-files -o --exclude-standard 2>/dev/null || true
    } | sort -u | sed "s|\$|\t$name|" >>"$tmp"
done
shared=$(awk -F'\t' '{ w[$1] = w[$1] " " $2; n[$1]++ } END { for (f in n) if (n[f] > 1) print f ":" w[f] }' "$tmp" | sort)
if [[ -n $shared ]]; then
    while IFS= read -r l; do say "shared file: $l"; done <<<"$shared"
fi

free_gb=$(df -BG --output=avail "$main" | tail -1 | tr -dc '0-9')
((free_gb >= 30)) || say "disk: ${free_gb} GB free"

in_main() {
    git -C "$main" merge-base --is-ancestor "$1" main 2>/dev/null && return 0
    [[ -z $(git -C "$main" cherry main "$1" 2>/dev/null | grep '^+' || true) ]]
}
house=()
flagged=0
declare -A parked=()
while IFS= read -r br; do
    br=${br%%#*}
    br=${br//[[:space:]]/}
    [[ -n $br ]] && parked[$br]=1
done < <(cat -- "$main/.claude/parked-branches.txt" 2>/dev/null || true)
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
done < <(git -C "$main" for-each-ref --format='%(refname:short)' 'refs/heads/worktree-*')
if ((flagged)); then
    for l in "${house[@]}"; do say "housekeeping: $l"; done
fi

if ((${#out[@]} > 0)); then printf '%s\n' "${out[@]}"; fi
