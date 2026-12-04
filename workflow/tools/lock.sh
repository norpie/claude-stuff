#!/usr/bin/env bash
# Runs a command holding the lock on a shared resource, waiting for it if another session or worktree has it.
# The lock lives beside the main checkout's .git, so every worktree takes the same one. It is held on fd 9,
# which the command's children inherit, so it stays taken while any of them lives.
# Usage: workflow-lock <command> [args], from anywhere in the repo or one of its worktrees.
set -euo pipefail
common=$(git rev-parse --path-format=absolute --git-common-dir)
if [[ ${RESOURCE_LOCKED-} != 1 ]]; then
    lock="$common/resource.lock"
    exec 9>>"$lock"
    if ! flock -n 9; then
        echo "waiting for the lock ($lock)" >&2
        flock 9
    fi
    export RESOURCE_LOCKED=1
fi
exec "$@"
