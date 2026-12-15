#!/usr/bin/env bash
# Checks workflow-tmux against a server on a temp socket, with a HOME holding a config that would show if it loaded.
# Usage: tmux-test.sh <workflow-tmux>. Never touches the default tmux socket.
set -euo pipefail

wt=$(realpath "$1")
tmp=$(mktemp -d)
export HOME=$tmp/home TMUX=$tmp/bogus,1,0
unset TMUX_PANE
mkdir -p "$HOME/.config/tmux"
echo 'set -g @loaded yes' >"$HOME/.config/tmux/tmux.conf"
echo 'set -g @loaded yes' >"$HOME/.tmux.conf"
sock=$tmp/test.sock
cd "$tmp"

finish() {
    if [[ -S $sock ]]; then
        env -u TMUX tmux -S "$sock" kill-server 2>/dev/null || true
    fi
    rm -rf -- "${tmp:?}"
}
trap finish EXIT

fail() {
    echo "FAILED: $*" >&2
    exit 1
}
ok() { echo "ok: $*"; }

refused() { # <description> <args...>
    local what=$1 code=0
    shift
    "$wt" "$@" >/dev/null 2>"$tmp/err" || code=$?
    [[ $code -eq 2 ]] || fail "$what: exit $code, wanted 2"
    [[ -s $tmp/err ]] || fail "$what: nothing on stderr"
    ok "$what refused"
}

refused "no socket" new-session -d
refused "no socket, list" list-sessions
refused "-f of its own" -S "$sock" -f x new-session -d
refused "-L without a name" -L
refused "-L default" -L default list-sessions
refused "-Ldefault" -Ldefault list-sessions
refused "-S of the default socket" -S "/tmp//tmux-$(id -u)/./default" list-sessions
TMUX_TMPDIR=$tmp/run refused "-S of the default socket in TMUX_TMPDIR" -S "$tmp/run/tmux-$(id -u)/default" list-sessions
[[ ! -e $sock ]] || fail "a refused call started a server"

"$wt" -S "$sock" new-session -d 'sleep 600'
[[ -S $sock ]] || fail "no server socket"
[[ -z $("$wt" -S "$sock" show -gv @loaded 2>/dev/null) ]] || fail "the user config was read"
ok "no config read"
"$wt" -S "$sock" list-sessions >/dev/null || fail "server not running"
ok "server runs although TMUX is set"
"$wt" -S "$sock" kill-server
for _ in $(seq 50); do
    env -u TMUX tmux -S "$sock" list-sessions >/dev/null 2>&1 || break
    sleep 0.1
done
if env -u TMUX tmux -S "$sock" list-sessions >/dev/null 2>&1; then fail "server still running"; fi
ok "server gone after kill-server"
