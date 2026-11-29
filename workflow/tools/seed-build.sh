#!/usr/bin/env bash
# Gives a new worktree a copy of the main checkout's build directory that shares its blocks (reflink, on Btrfs
# or XFS), so the first build compiles only what differs from main. Does nothing when the worktree already has
# one. Usage: tools/seed-build.sh [dir], default target.
set -euo pipefail
dir=${1:-target}
here=$(cd -- "$(dirname -- "$0")/.." && pwd)
main=$(dirname -- "$(git -C "$here" rev-parse --path-format=absolute --git-common-dir)")
[[ $here == "$main" ]] && { echo "this is the main checkout"; exit 0; }
[[ -e $here/$dir ]] && { echo "$dir/ is already there"; exit 0; }
[[ -d $main/$dir ]] || { echo "the main checkout has no $dir/"; exit 0; }
cp -a --reflink=always -- "$main/$dir" "$here/$dir"
echo "$dir/ copied from $main by reflink"
