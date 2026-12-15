#!/usr/bin/env bash
# A tmux for test servers: no user config, no inherited TMUX, and only on a socket of its own.
# Without -f /dev/null a private server still reads ~/.config/tmux/tmux.conf, and the plugins it starts
# can outlive kill-server with the caller's directory as their cwd (claude, 12-13/14: worktree removals refused).
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: workflow-tmux -L <name> | -S <path> [tmux options] <command> [args]

Runs `tmux -f /dev/null` with TMUX and TMUX_PANE unset. The options before the command must name a socket of
their own (-L or -S); a -f of your own is refused. Exit 2 and a line on stderr, tmux not run, when they don't.
EOF
}

die() {
    echo "workflow-tmux: $*" >&2
    exit 2
}

socket=
args=("$@")
i=0
while ((i < ${#args[@]})); do
    arg=${args[i]}
    [[ $arg == -* && $arg != - ]] || break
    i=$((i + 1))
    # Flags may be clustered (-uL name); the first one that takes a value ends the cluster.
    rest=${arg#-}
    while [[ -n $rest ]]; do
        c=${rest:0:1}
        rest=${rest:1}
        case $c in
            L | S | f | c | T)
                if [[ -n $rest ]]; then
                    value=$rest
                else
                    ((i < ${#args[@]})) || die "-$c needs a value"
                    value=${args[i]}
                    i=$((i + 1))
                fi
                case $c in
                    L)
                        [[ -n $value ]] || die "-L needs a value"
                        [[ $value != default ]] || die "-L default is the user's own server"
                        socket=1
                        ;;
                    S)
                        [[ -n $value ]] || die "-S needs a value"
                        [[ $(realpath -m -- "$value") != "$(realpath -m -- "${TMUX_TMPDIR:-/tmp}/tmux-$(id -u)/default")" ]] ||
                            die "-S $value is the user's own server"
                        socket=1
                        ;;
                    f) die "-f is refused: the test server reads no config" ;;
                    *) ;;
                esac
                rest=
                ;;
            h)
                usage
                exit 0
                ;;
            *) ;;
        esac
    done
done
[[ -n $socket ]] || die "give the server a socket of its own with -L <name> or -S <path>"

exec env -u TMUX -u TMUX_PANE tmux -f /dev/null "$@"
