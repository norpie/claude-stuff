#!/usr/bin/env bash
# Checks workflow-bash-hook: each rule against commands that must and must not match, the log line, the modes,
# and the failure paths, with a home and a state directory of its own.
# Usage: bash-hook-test.sh <workflow-bash-hook> <workflow-hook-stats> [<bash-hook.sh>]
# shellcheck disable=SC2016
set -euo pipefail

hook=$(realpath "$1")
stats=$(realpath "$2")
src=${3:+$(realpath "$3")}
tmp=$(realpath "$(mktemp -d)")
export HOME=$tmp/home XDG_STATE_HOME=$tmp/state GIT_CONFIG_NOSYSTEM=1
unset WORKFLOW_HOOK_MODES WORKFLOW_NOTES_DIR GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_CONFIG_GLOBAL XDG_CONFIG_HOME CLAUDE_PROJECT_DIR
mkdir "$HOME" "$XDG_STATE_HOME" "$XDG_STATE_HOME/workflow-hooks"
log=$XDG_STATE_HOME/workflow-hooks/warnings.jsonl

hook_run() { if [[ -x $hook ]]; then "$hook"; else bash "$hook"; fi; }

finish() { rm -rf -- "${tmp:?}"; }
trap finish EXIT

fail() {
    echo "FAILED: $*" >&2
    exit 1
}
ok() { echo "ok: $*"; }

# run <command> [cwd]: runs the hook on a command; the output is in $tmp/out, the rules matched in $rules.
# RUN_AGENT sets the call's agent_id and RUN_BG its run_in_background, RUN_CWD its folder.
run() {
    : >"$log" 2>/dev/null || true
    jq -nc --arg c "$1" --arg d "${2:-${RUN_CWD:-$tmp}}" --arg a "${RUN_AGENT:-}" --arg bg "${RUN_BG:-}" '
        {tool_input: ({command: $c} + if $bg == "" then {} else {run_in_background: true} end),
         session_id: "s1", cwd: $d} + if $a == "" then {} else {agent_id: $a} end' |
        hook_run >"$tmp/out"
    rules=''
    [[ ! -s $log ]] || rules=$(jq -r 'select(.rule != "hook-error") | .rule' "$log" | paste -sd' ')
}
fires() { # <rule> <command...>
    local rule=$1
    shift
    for c in "$@"; do
        run "$c"
        [[ " $rules " == *" $rule "* ]] || fail "$rule should match: $c (rules: ${rules:-none})"
    done
    ok "$rule matches ${#} commands"
}
silent() { # <rule> <command...>: the rule does not match
    local rule=$1
    shift
    for c in "$@"; do
        run "$c"
        [[ " $rules " != *" $rule "* ]] || fail "$rule should not match: $c (rules: $rules)"
    done
    ok "$rule is silent on ${#} commands"
}
none() { # <command...>: no rule matches and nothing is printed
    for c in "$@"; do
        run "$c"
        [[ -z $rules && ! -s $tmp/out ]] || fail "no rule should match: $c (rules: $rules)"
    done
    ok "no rule on ${#} commands"
}

heredoc=$'git commit -F - -- a <<\'EOF\'\nuse pkill -f here\nrm $x\nEOF'

fires pgrep-f 'pkill -f "x y"' 'pkill -9 -fx wait' 'sudo pkill --full x' "sh -c 'pkill -f x'" 'cd /tmp && pkill -f x' \
    'timeout 5 pkill -f x' 'until ! pgrep -f x; do sleep 1; done' 'while pgrep -f x >/dev/null; do sleep 1; done' \
    "until ! pgrep -x -f '.*/probe.sh.*' >/dev/null; do sleep 3; done" 'while [ -n "$(pgrep -f x)" ]; do sleep 1; done' \
    "while kill -0 \"\$(pgrep -f -o 'run -p tui')\" 2>/dev/null; do sleep 3; done" 'while true; do pgrep -af x || break; sleep 1; done' \
    'kill $(pgrep -f x)' 'kill `pgrep -f x`' 'pgrep -f x | xargs -r kill' 'pgrep -f x | head -1 | xargs kill -9' \
    'p=$(pgrep -f x); kill "$p"' 'p=$(pgrep -f x | head -1); echo "$p"; while kill -0 $p; do sleep 1; done' \
    'for p in $(pgrep -f x); do kill $p; done' 'pgrep -f x | while read -r p; do kill "$p"; done' \
    'tail --pid=$(pgrep -f x) -f /dev/null' 'pgrep -f "w.py serve" | tee w.pid' 'pgrep -f x > w.pid' \
    'N=x; until ! pgrep -f "$N"; do sleep 1; done' "bash -c 'until ! pgrep -f x; do sleep 1; done'"
silent pgrep-f 'pgrep foo' 'pkill -x foo' 'git commit -m "fix pgrep -f use" -- a.sh' 'echo "pkill -f"' \
    'grep -f pat file' "git commit -m 'pgrep -f' -- a" "$heredoc" 'echo pgrep -f x' 'pgrep -f foo' 'pgrep -af "a b" | grep -v pgrep' \
    'pgrep -af x; ls' 'pgrep -f x >/dev/null && echo up' 'pgrep -af x > list.txt' 'p=$(pgrep -f x); echo "$p"' \
    'while ls; do pgrep -af x; sleep 5; done' "until ! pgrep -f '[c]ache-probe'; do sleep 1; done" \
    "while pgrep -f '^/nix/store/x'; do sleep 1; done" "p=\$(pgrep -fx 'bash /tmp/run.sh'); kill \$p" \
    'for p in $(pgrep -f x); do [ "$p" != $$ ] && kill $p; done' 'while pgrep -x x; do sleep 1; done' \
    'p=$(pgrep -f x); p=$(cat w.pid); kill $p' 'nohup ./srv & sleep 1; pgrep -n -f srv > w.pid' "ssh host 'pkill -f x'" \
    'pkill -P 12 -f x' 'while pgrep -f "$UNKNOWN"; do sleep 1; done' 'rg "pkill -f|pgrep -f" .'

fires rm-subst 'rm -rf "$(cat dir)"' 'kill $(cat pid); rm -rf "$(cat dir)"' 'rm -f `cat x`' 'rm "`cat x`"' 'rm $(ls | head)' \
    'rm "a/$(basename "$x")"' '(cd x && rm $(cat l))' "sh -c 'rm \$(cat l)'" 'rm "${DIR:-$(pwd)}"' 'x=$(rm $(cat l))'
silent rm-subst 'rm -rf "${DIR:?}"' 'git rm $(cat l)' 'ls "$(pwd)"' 'rm $f' 'rm -f a b' 'echo "rm $(cat l)"' "$heredoc" \
    'rm a; ls $(pwd)' 'rm f$((i + 1))' 'rm a >"$(date).log"' "git commit -m 'rm \$(x)' -- a" "docker exec c sh -c 'rm \$(cat l)'" \
    'rm x # $(cat l)' 'rm "a\$(b)"' "rm 'a\$(b)'"
fires rm-var 'rm $f' 'rm -rf "$DIR"' 'rm "${DIR}/x"' 'rm -rf "${DIR:-x}"' 'for f in a; do rm $f; done' 'rm $1' \
    'F=$X/y; rm $F' 'F=; rm -rf "$F/x"' 'd=$(mktemp -d) && rm -r "$d"' 'F=/a; read F; rm $F' 'rm -rf $F; F=/a' 'F=/a rm $F'
silent rm-var 'rm -rf "${DIR:?}"' 'rm -rf "${tmp:?}/x"' 'git rm $f' 'rm -rf /tmp/literal' 'ls "$(pwd)"' \
    'echo rm $f' 'rm -f a b' "$heredoc" 'rm "$(cat f)"' 'F=/a/b; rm -rf $F/work "$F"/c "${F}/d"' 'rm -f /tmp/x-$$.sh' \
    'D=/tmp/x.$$; ls; rm -r "$D"' 'export F="/a b"; rm "$F"' 'A=/a; B=$A/b; rm $B' 'rm a >"$log"'

export RUN_CWD=/work/repo
fires commit-paths 'git commit -am x' 'git commit -m x' 'git commit -a -m x' 'git -C d commit -m x' \
    'git commit --all -m x' 'git commit -m "x" && ls' 'git commit -a --amend' 'git commit -a --fixup HEAD' \
    'git commit -m x; git apply --cached p' 'git apply p; git commit -m x' 'git apply --cached p && git commit -am x' \
    '(cd /tmp/x && ls); git commit -m x' 'cd /tmp/../work && git commit -m x' 'git commit -m "$(cat <<E'$'\nx\nE\n)"'
silent commit-paths 'git commit -m x -- a b' 'git status' 'git commit -m "x" -- a.sh' 'git -C d commit -m x -- p' \
    'git log --amend' "$heredoc" 'echo git commit -am x' 'git commit --amend --no-edit' 'git commit --amend -m "a -a b"' \
    'git commit --fixup HEAD~1' 'git commit --fixup=abc' 'git apply --cached p.diff && git commit -m x' \
    'cd /tmp/x && git commit -m x' 'git -C /tmp/x commit -am x' 'git -C "/tmp/x" commit -m x' 'd=/tmp/x; cd $d/r; git commit -m x' \
    'd=$(mktemp -d); cd "$d"; git init -q; git commit -m x' 'cd "$(mktemp -d)" && git commit --allow-empty -m x'
RUN_CWD=/tmp/x silent commit-paths 'git commit -m x' 'git commit -am x'
unset RUN_CWD

fires build-no-lock 'cargo build' 'cd x && cargo build' "nix develop -c sh -c 'cargo test'" 'nix build .#x' \
    'cargo +nightly clippy' 'nix flake check' 'nix develop -c cargo nextest run' 'workflow-lock --build true; cargo test' \
    'nix build' 'nix build ".#x" 2>&1 | tail' 'p=$(nix build --no-link --print-out-paths .#default)' 'timeout 60 cargo test' \
    "nix develop -c sh -c 'cargo fmt --all --check && cargo clippy -p x'" 'RUST_LOG=x cargo test' 'cargo nextest list' \
    'cargo test -- --help' 'nix build nixpkgs#jq; cargo check' "sh -c 'workflow-lock --build true; cargo test'" \
    'nix build nixpkgs#jq .#x' 'C="cargo test"; $C' 'if cargo check; then ls; fi' 'cargo --version; cargo build'
silent build-no-lock 'workflow-lock --build nix develop -c cargo build' \
    "workflow-lock --build nix develop -c sh -c 'cargo fmt --all --check && cargo clippy'" \
    'workflow-lock --build cargo test' 'cargo fmt --all --check' 'cargo run -p x' 'echo "cargo build"' \
    'workflow-tmux -L t new -d' 'git commit -m "cargo build" -- a' 'L="workflow-lock --build nix develop -c"; $L cargo build' \
    "L='/usr/bin/env workflow-lock --build'; cd x; \"\$L\" cargo test; \$L sh -c 'cargo build && cargo test'" \
    'L=(workflow-lock --build nix develop -c); "${L[@]}" cargo test' 'nix build --dry-run .#x' 'nix build .#x --dry-run 2>&1 | tail' \
    'cargo nextest --version' 'nix develop -c cargo nextest show-config test-groups' 'cargo clippy --version' 'cargo test --help' \
    'nix build --no-link --print-out-paths nixpkgs#imagemagick' "nix build 'nixpkgs#jq'" 'P=$(nix build --no-link nixpkgs#jq | tail -1)' \
    'nix build /nix/store/abc-x' 'nix build --no-link .#pkgs.jq.src' 'nix build --expr "(import <nixpkgs> {}).jq.src"' 'nix flake show' \
    "scripts/gpu 120 nix develop -c sh -c 'cargo test -p engine'" '/work/repo/scripts/gpu 120 cargo test' 'ssh host cargo build' \
    '$WRAP cargo build' 'b() { workflow-lock --build "$@"; }; b cargo test' 'grep -rn cargo test docs' \
    'workflow-lock --need note20 cargo test'

fires timeout-outside-lock 'timeout 600 workflow-lock --build cargo build' 'timeout -k 5 60 workflow-lock --quiet nix build .#x' \
    'timeout 30s workflow-lock --need gpu --load x' 'X=1 timeout 170 bash two.sh workflow-lock --build nix develop -c true' \
    'cd x && timeout 9 workflow-lock --limit 5 --build cargo test' 'L="workflow-lock --build"; timeout 60 $L cargo test' \
    "timeout 600 sh -c 'cd x && workflow-lock --build cargo test'" 'timeout "$T" workflow-lock --build cargo test'
silent timeout-outside-lock 'timeout 5 sleep 1' 'workflow-lock --build --limit 5 cargo test' 'timeout 60 cargo test' \
    "timeout 600 bash -c 'until [ -e f ]; do sleep 1; done'" 'cargo test' 'workflow-lock --build timeout 300 cargo test' \
    "workflow-lock --build nix develop -c sh -c 'cargo fmt --all && timeout 300 cargo test -p x'" 'timeout 5 workflow-lock --status' \
    'timeout 60 workflow-lock --need note20 adb install --quiet' 'timeout 60 nix build --dry-run .#x' \
    'timeout 5 grep "workflow-lock --build" f' 'timeout 5 grep -c x /run/workflow-locks/m; workflow-lock --build true' \
    'timeout 5 sleep 1 | cat; workflow-lock --build cargo test' 'timeout 170 bash lock-test.sh ./bin/workflow-lock'
run 'timeout 60 cargo test'
[[ $rules == build-no-lock ]] || fail "timeout 60 cargo test: rules: $rules"

none 'until [ -e f ]; do sleep 1; done' 'while true; do sleep 1; done' 'ls -la' 'echo hello' 'git status' \
    'echo "pkill -f x' 'x=$((1 << 2)); echo $x' 'case $x in a) ls ;; esac'

# lead-worktree-cd. The folders needn't exist.
R=$tmp/repo
W=.claude/worktrees/a
CD_RULE=lead-worktree-cd
lasting() { # <cwd> <command...>
    local d=$1 c
    shift
    for c in "$@"; do
        run "$c" "$d"
        [[ " $rules " == *" $CD_RULE "* ]] || fail "$CD_RULE should match in $d: $c (rules: ${rules:-none})"
    done
    ok "$CD_RULE matches ${#} commands"
}
passing() { # <cwd> <command...>
    local d=$1 c
    shift
    for c in "$@"; do
        run "$c" "$d"
        [[ " $rules " != *" $CD_RULE "* ]] || fail "$CD_RULE should not match in $d: $c"
    done
    ok "$CD_RULE is silent on ${#} commands"
}
msg_cd=$'git commit -m "$(cat <<\'EOF\'\nfix: a ) and a \' here\nEOF\n)" -- a && cd '"$W"
body_cd="cd $W && cat <<'EOF' > f"$'\ncd /tmp\nEOF'

lasting "$R" "cd $W" "cd $R/$W && git commit -m x -- a" "cd \"$W\"" "cd '$W' && ls" "pushd $W" \
    "cd $W/crates; ls | tail" 'cd .claude && cd worktrees/a' "git worktree add $W && cd $W && ls" \
    "W=$W; cd \$W" "W=\$PWD/$W && cd \"\$W\" && ls" "{ cd $W; ls; }" "if true; then cd $W; fi" \
    "cd $W || exit 1" "cd $W && ls || cd /tmp" "(ls); cd $W" "cd $W && ls 2>&1 | tail -3" "$msg_cd" "$body_cd" \
    "cd -- $W" "builtin cd $W" $'ls &&\ncd '"$W" "case \$x in (a|b) ls ;; *) cd $W ;; esac" \
    "[[ -d x && (-e y) ]] && cd $W" "for ((i=0; i<2; i++)); do ls; done; cd $W" "a=(1 2); cd $W" \
    "echo \$((1 << 2)) \$'it\\'s'; cd $W" "f() { ls; }; cd $W" "cd $W &>log" "cd $W # && cd /tmp" "ls | tail -3; cd $W" "ls | cat; cd $W && ls | cat" \
    "cd $W; (ls) 2>&1 | tail" "cd $W"$'\n(time ls) 2>&1 | tail'
lasting "$HOME/repo" "cd ~/repo/$W" "cd \$HOME/repo/$W" "cd $W && cd && cd -"
lasting "$R/.claude/worktrees" 'cd a'
CLAUDE_PROJECT_DIR=$R lasting "$tmp/elsewhere" "cd $R/$W"

RUN_AGENT=A passing "$R" "cd $W"
RUN_BG=true passing "$R" "cd $W"
passing "$R/$W" 'cd ../b' 'cd .' "cd $R/.claude/worktrees/b" 'cd ../../..' 'cd crates'
CLAUDE_PROJECT_DIR=$R/$W passing "$R" "cd $W"
passing "$R" "(cd $W && ls)" "( cd $W; ls ) | tail" "sh -c 'cd $W && ls'" "x=\$(cd $W && pwd)" \
    "x=\`cd $W; pwd\`" "diff <(cd $W; ls) b" "cd $W | cat" "ls | while read -r l; do cd $W; done" \
    "cd $W && ls &" "{ cd $W; ls; } | tail" "cd $W && git status && cd /tmp" "cd $W && ls; cd -" \
    "cd $W && git rebase main && cd ../../.." "pushd $W; ls; popd" "echo \"cd $W\"" \
    "git commit -m 'cd $W' -- a" $'cat <<EOF > f\ncd '"$W"$'\nEOF' "# cd $W" "ls # ; cd $W" "cd \"\$X\"/$W" \
    "cd \$(cat f)/$W" "for d in $W; do cd \"\$d\"; done" 'cd .claude/worktrees' 'cd src' "git -C $W status" \
    "cd $tmp/other/$W" "f() { cd $W; }" "function f { cd $W; }" "cd $W && echo \"x" "cd $W; (ls" \
    "ls || cd $W" "cd $W &"

run "cd $W" "$R"
[[ $(jq -r '.hookSpecificOutput | [.permissionDecision, .permissionDecisionReason] | join("|")' "$tmp/out") == deny\|'workflow-bash-hook [lead-worktree-cd]: a cd that lasts'*'in parentheses.' ]] ||
    fail "lead-worktree-cd deny output: $(cat "$tmp/out")"
[[ $(jq -r '[.rule, .mode] | join(":")' "$log") == lead-worktree-cd:deny ]] || fail "lead-worktree-cd log: $(cat "$log")"
run "rm \$f; cd $W" "$R"
[[ $(jq -r '[.rule, .mode] | join(":")' "$log" | paste -sd' ') == 'rm-var:warn lead-worktree-cd:deny' ]] ||
    fail "lead-worktree-cd beside a warn rule: $(cat "$log")"
jq -e '.hookSpecificOutput.permissionDecisionReason | test("rm-var") and test("lead-worktree-cd")' "$tmp/out" >/dev/null ||
    fail "both rules in the denial: $(cat "$tmp/out")"
printf 'lead-worktree-cd = "warn"\n' >"$tmp/cd.toml"
WORKFLOW_HOOK_MODES=$tmp/cd.toml run "cd $W" "$R"
jq -e '.hookSpecificOutput | (has("permissionDecision") | not) and (.additionalContext | test("warning only"))' "$tmp/out" >/dev/null ||
    fail "lead-worktree-cd warn mode: $(cat "$tmp/out")"
ok "lead-worktree-cd denies by default and can warn"

# lead-notes-cd. The notes repo is ~/repos/notes, and the folders needn't exist.
CD_RULE=lead-notes-cd
N=$HOME/repos/notes
C=$HOME/repos/app
lasting "$C" "cd $N/app" "cd $N" "cd ~/repos/notes/app && git add STATUS.md" "cd \"\$HOME/repos/notes/app\"; ls" \
    'cd ../notes/app' "pushd $N/app" "N=$N; cd \$N/app && ls | tail -3" "cd $N/app && workflow-notes commit -m x a" \
    "(ls); cd $N" "{ cd $N; ls; }" "cd $N || exit 1" "cd /tmp && ls; cd $N/app" "cd $N/app && cat <<'EOF' > f"$'\ncd /tmp\nEOF'
lasting "$HOME/repos" 'cd notes' 'cd ./notes/app'
lasting "$HOME/.claude/orchestrator" "cd $N/app && git log -1"
lasting "$C/.claude/worktrees/a" "cd $N/app"
CLAUDE_PROJECT_DIR=$C lasting "$tmp/elsewhere" "cd $N/app"
RUN_AGENT=A passing "$C" "cd $N/app"
RUN_BG=true passing "$C" "cd $N/app"
passing "$N/app" "cd $N/other" 'cd ..' "cd $N" "cd $C"
CLAUDE_PROJECT_DIR=$N/app passing "$C" "cd $N/app"
CLAUDE_PROJECT_DIR=$N passing /tmp "cd $N"
passing "$C" "(cd $N/app && workflow-notes commit -m x a)" "( cd $N; ls ) | tail" "sh -c 'cd $N && ls'" "x=\$(cd $N && pwd)" \
    "cd $N | cat" "cd $N && ls &" "cd $N/app && ls && cd $C" "cd $N && ls; cd -" "pushd $N; ls; popd" "echo \"cd $N\"" \
    "git commit -m 'cd $N' -- a" $'cat <<EOF > f\ncd '"$N"$'\nEOF' "# cd $N" "cd \"\$X\"/notes" 'cd "$(workflow-notes dir)"' \
    "git -C $N status" "ls $N; cd src" "cd $N-old" 'cd notes' "cd $tmp/repos/notes" "cd $N/app && echo \"x" \
    "workflow-notes commit -m 'cd notes' a"
mkdir -p "$tmp/real" "$HOME/repos"
ln -s "$tmp/real" "$HOME/link"
WORKFLOW_NOTES_DIR=$tmp/real/ lasting "$C" "cd $tmp/real/app"
WORKFLOW_NOTES_DIR=$HOME/link lasting "$C" "cd $tmp/real/app" 'cd ~/link'
WORKFLOW_NOTES_DIR=$HOME/link passing "$tmp/real/app" 'cd ~/link'
WORKFLOW_NOTES_DIR=$HOME/link passing "$C" "cd $N/app"

run "cd $N/app" "$C"
[[ $(jq -r '.hookSpecificOutput | [.permissionDecision, .permissionDecisionReason] | join("|")' "$tmp/out") == deny\|'workflow-bash-hook [lead-notes-cd]: a cd that lasts'*'in parentheses.' ]] ||
    fail "lead-notes-cd deny output: $(cat "$tmp/out")"
[[ $(jq -r '[.rule, .mode, .repo] | join(":")' "$log") == lead-notes-cd:deny:app ]] || fail "lead-notes-cd log: $(cat "$log")"
printf 'lead-notes-cd = "warn"\n' >"$tmp/notes.toml"
WORKFLOW_HOOK_MODES=$tmp/notes.toml run "cd $N/app" "$C"
jq -e '.hookSpecificOutput | (has("permissionDecision") | not) and (.additionalContext | test("warning only"))' "$tmp/out" >/dev/null ||
    fail "lead-notes-cd warn mode: $(cat "$tmp/out")"
ok "lead-notes-cd denies by default and can warn"

# bare-cat.
body=$'python3 - <<\'E\'\nprint(1)\nE'
bare=('cat > /dev/null; ls' 'cat >/dev/null' 'cat' 'cat -' 'cat -n' 'cat >> /dev/null && ls'
    'cd x && cat > /dev/null; ls' 'ls; cat 2>/dev/null' "cat > /dev/null; $body" "$body"$'\ncat > /dev/null'
    'cat | head' 'ls | head; cat > /dev/null' 'cat > /tmp/x 2>/dev/null; true' 'X=1 cat' 'cat 3<f'
    'cat &>/dev/null; ls')
fires bare-cat "${bare[@]}"
RUN_AGENT=A fires bare-cat "${bare[@]}"
RUN_BG=true fires bare-cat "${bare[@]}"
silent bare-cat 'cat f' 'cat -n f' 'cat - f' 'cat < f' 'cat 0<f' 'cat <&3' 'cat <<< x' $'cat > f <<\'E\'\nx\nE' \
    $'cat <<E > f\nx\nE' 'ls | cat' 'ls | cat -n' 'ls | cat > f; true' 'ls |& cat' 'ls | sort | cat' $'ls |\ncat' \
    'cat <(ls)' 'cat $f' 'cat "$f"' 'cat *.md' 'cat --version' 'cat --help' 'x=$(cat)' $'mk() { cat; }; mk <<E\nx\nE' \
    'while read -r l; do cat; done < f' 'ls | { read -r l; cat; }' '(cat) < f' '{ echo a; cat; } < f' 'exec < f; cat' \
    'echo "cat > /dev/null"' "echo 'cat; ls'" '# cat' $'python3 - <<\'E\'\ncat > /dev/null\nE' "bash -c 'cat'" \
    "git commit -m 'cat > /dev/null' -- a" 'cat > /dev/null &' 'cat() { :; }; cat' 'cat > /dev/null; echo "x' \
    'concat' 'git cat-file -p x'

run 'cat > /dev/null'
[[ $(jq -r '.hookSpecificOutput | [.permissionDecision, .permissionDecisionReason] | join("|")' "$tmp/out") == deny\|'workflow-bash-hook [bare-cat]: cat without a file'*'leave it out.' ]] ||
    fail "bare-cat deny output: $(cat "$tmp/out")"
[[ $(jq -r '[.rule, .mode] | join(":")' "$log") == bare-cat:deny ]] || fail "bare-cat log: $(cat "$log")"
printf 'bare-cat = "warn"\n' >"$tmp/cat.toml"
WORKFLOW_HOOK_MODES=$tmp/cat.toml run 'cat > /dev/null'
jq -e '.hookSpecificOutput | (has("permissionDecision") | not) and (.additionalContext | test("warning only"))' "$tmp/out" >/dev/null ||
    fail "bare-cat warn mode: $(cat "$tmp/out")"
run "cat > /dev/null; cd $W" "$R"
[[ $(jq -r '[.rule, .mode] | join(":")' "$log" | paste -sd' ') == 'bare-cat:deny lead-worktree-cd:deny' ]] ||
    fail "bare-cat beside lead-worktree-cd: $(cat "$log")"
ok "bare-cat denies by default, can warn, and is logged beside lead-worktree-cd"

# A heredoc inside a quoted command substitution is a message, not code.
msgcommit=$'git commit -m "$(cat <<\'EOF\'\nfix; pkill -f x\nEOF\n)" -- a'
none "$msgcommit"
run "${msgcommit/-m/-am}" /work/repo
[[ $rules == commit-paths ]] || fail "heredoc message with -am: rules: ${rules:-none}"
run 'rm -rf "$(cat dir)"'
[[ $rules == rm-subst ]] || fail "rm in a command substitution: rules: ${rules:-none}"
ok "heredoc bodies inside a quoted command substitution are skipped"

# The log line.
git init -q "$tmp/scratch"
git -C "$tmp/scratch" -c user.name=t -c user.email=t@example.invalid commit -q --allow-empty -m init
git -C "$tmp/scratch" worktree add -q "$tmp/wt"
jq -nc --arg d "$tmp/wt" '{tool_input: {command: "pkill -f x"}, session_id: "S", agent_id: "A", agent_type: "worker", cwd: $d}' |
    hook_run >"$tmp/out"
line=$(tail -n 1 "$log")
[[ $(jq -r '[.rule, .mode, .session, .agent_id, .agent_type, .cwd, .repo, .command] | join("|")' <<<"$line") == "pgrep-f|deny|S|A|worker|$tmp/wt|scratch|pkill -f x" ]] ||
    fail "log line: $line"
jq -e '.time | test("^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$")' <<<"$line" >/dev/null || fail "log time: $line"
ok "log line fields, repo from a worktree"

notes=$HOME/repos/notes
git init -q "$notes"
mkdir -p "$notes/group/app/plans" "$notes/other"
touch "$notes/group/app/STATUS.md"
for pair in "group/app:app" "group/app/plans:app" "other:notes" ".:notes"; do
    run 'pkill -f x' "$notes/${pair%:*}"
    [[ $(tail -n 1 "$log" | jq -r .repo) == "${pair#*:}" ]] || fail "repo in ${pair%:*}: $(tail -n 1 "$log")"
done
ok "a notes folder counts as its code repo"

run 'pkill -f x'
line=$(tail -n 1 "$log")
[[ $(jq -c '[.agent_id, .agent_type, .repo]' <<<"$line") == '[null,null,"'"$(basename "$tmp")"'"]' ]] || fail "log line without agent: $line"
ok "log line without agent fields"

long=$(printf 'x%.0s' $(seq 400))
run "pkill -f $long"
[[ $(jq -r '.command | length' "$log") == 300 ]] || fail "command not cut to 300"
ok "command cut to 300 characters"

# The output forms.
run 'rm $f'
got=$(jq -r '.hookSpecificOutput | [.hookEventName, (.permissionDecision // "none"), .additionalContext] | join("|")' "$tmp/out")
want='PreToolUse|none|workflow-bash-hook [rm-var]: rm with a variable that this command does not set to a literal path can delete the wrong thing; use literal paths or "${DIR:?}". (warning only; logged)'
[[ $got == "$want" ]] || fail "warn output: $(cat "$tmp/out")"
ok "warn output"

denies=(pgrep-f:'pkill -f x' pgrep-f:'until ! pgrep -f x; do sleep 1; done' rm-subst:'rm "$(cat f)"' rm-subst:'rm `cat f`'
    build-no-lock:'cargo build' timeout-outside-lock:'timeout 9 workflow-lock --build cargo build')
for pair in "${denies[@]}"; do
    rule=${pair%%:*}
    run "${pair#*:}"
    [[ $(jq -r '.hookSpecificOutput | [.permissionDecision, .permissionDecisionReason] | join("|")' "$tmp/out") == "deny|workflow-bash-hook [$rule]: "* ]] ||
        fail "$rule should deny: $(cat "$tmp/out")"
    [[ $(jq -r '[.rule, .mode] | join(":")' "$log") == "$rule:deny" ]] || fail "$rule deny log: $(cat "$log")"
    printf '%s = "warn"\n' "$rule" >"$tmp/warn.toml"
    WORKFLOW_HOOK_MODES=$tmp/warn.toml run "${pair#*:}"
    jq -e '.hookSpecificOutput | (has("permissionDecision") | not) and (.additionalContext | test("warning only"))' "$tmp/out" >/dev/null ||
        fail "$rule warn mode: $(cat "$tmp/out")"
done
run 'git commit -m x' /work/repo
jq -e '.hookSpecificOutput | has("permissionDecision") | not' "$tmp/out" >/dev/null || fail "commit-paths should warn: $(cat "$tmp/out")"
ok "pgrep-f, rm-subst, build-no-lock and timeout-outside-lock deny by default and can warn; commit-paths warns"

mkdir -p "$HOME/.claude/workflow"
printf '# modes\ncommit-paths = "deny"  # strict\nloop-no-limit = "deny"\nrm-subst = "warn"\nrm-var = "maybe"\n' >"$HOME/.claude/workflow/hook-modes.toml"
run 'git commit -m x; rm $f; rm $(cat l)' /work/repo
[[ $(jq -r '.hookSpecificOutput | [.permissionDecision, .permissionDecisionReason] | join("|")' "$tmp/out") == deny\|*'[rm-subst]'*'[rm-var]'*'[commit-paths]'* ]] ||
    fail "deny output: $(cat "$tmp/out")"
[[ $(jq -r '[.rule, .mode] | join(":")' "$log" | paste -sd' ') == 'rm-subst:warn rm-var:warn commit-paths:deny' ]] || fail "modes in log: $(cat "$log")"
run 'rm $f'
jq -e '.hookSpecificOutput | has("permissionDecision") | not' "$tmp/out" >/dev/null || fail "warn rule beside a deny rule: $(cat "$tmp/out")"
WORKFLOW_HOOK_MODES=$tmp/other.toml
export WORKFLOW_HOOK_MODES
printf 'rm-var = "deny"\n' >"$WORKFLOW_HOOK_MODES"
run 'rm $f'
[[ $(jq -r '.hookSpecificOutput.permissionDecision' "$tmp/out") == deny ]] || fail "WORKFLOW_HOOK_MODES: $(cat "$tmp/out")"
unset WORKFLOW_HOOK_MODES
rm -f "$HOME/.claude/workflow/hook-modes.toml"
ok "deny mode for one rule while another stays warn, and a removed rule in the mode file"

# Failure paths.
broken() { # <label> <stdin text>
    : >"$log" 2>/dev/null || true
    local out
    out=$(printf '%s' "$2" | hook_run) || fail "$1: exit status $?"
    [[ -z $out ]] || fail "$1: printed $out"
    [[ $(jq -r .rule "$log") == hook-error ]] || fail "$1: no hook-error line: $(cat "$log")"
    ok "$1 allows and logs"
}
broken 'empty stdin' ''
broken 'not json' 'not json'
broken 'no command' '{"tool_input":{"file_path":"x"}}'
broken 'command not a string' '{"tool_input":{"command":5}}'

if [[ -n $src ]]; then
    mkdir "$tmp/nojq"
    for t in date mkdir cat git gawk basename dirname paste; do ln -s "$(command -v "$t")" "$tmp/nojq/$t"; done
    : >"$log"
    out=$(echo '{"tool_input":{"command":"pkill -f x"}}' | PATH=$tmp/nojq "$BASH" "$src") || fail "no jq: exit status $?"
    [[ -z $out ]] || fail "no jq: printed $out"
    grep -q '"reason":"jq missing"' "$log" || fail "no jq: log: $(cat "$log")"
    ok "no jq allows and logs"
fi

# workflow-hook-stats on a fixed log: two sessions, a repeat, an error line and a bad line.
stats_run() { if [[ -x $stats ]]; then "$stats" "$@"; else bash "$stats" "$@"; fi; }
digits=0123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789
entry() { # <time> <rule> <mode> <session> <agent id|null> <agent type|null> <repo> <command>
    jq -nc --arg t "$1" --arg r "$2" --arg m "$3" --arg s "$4" --arg ai "$5" --arg at "$6" --arg repo "$7" --arg c "$8" \
        '{time: $t, rule: $r, mode: $m, session: $s, agent_id: (if $ai == "null" then null else $ai end),
          agent_type: (if $at == "null" then null else $at end), cwd: "/x", repo: $repo, command: $c}'
}
fixture=$tmp/fixture.jsonl
{
    entry 2026-12-20T10:00:00Z pgrep-f warn S1 A1 worker r1 'pgrep -f a'
    entry 2026-12-20T11:00:00Z rm-subst warn S1 A1 worker r1 'rm $f'
    entry 2026-12-20T12:00:00Z pgrep-f warn S1 A1 worker r1 'pgrep -f b'
    entry 2026-12-21T09:00:00Z pgrep-f deny S2 null null r2 'pkill -f c'
    echo 'not json'
    echo '{"time":"2026-12-21T09:30:00Z","rule":"hook-error","mode":"warn","reason":"jq missing"}'
    entry 2026-12-21T10:00:00Z rm-subst warn S2 null null r2 "rm -rf \"\$(cat $digits)\""
} >"$fixture"
long=$(printf 'rm -rf "$(cat %s)"' "$digits")
last_rm="  last: 2026-12-21T10:00:00Z r2 ${long:0:120}"

check_stats() { # <label> <expected> <args...>
    local label=$1 want=$2 got
    shift 2
    got=$(stats_run --log "$fixture" "$@") || fail "stats $label: exit status $?"
    [[ $got == "$want" ]] || fail "stats $label: got
$got
want
$want"
    ok "stats $label"
}
check_stats 'by repo' "pgrep-f: 3, 1 repeated, mode deny
  last: 2026-12-21T09:00:00Z r2 pkill -f c
rm-subst: 2, 0 repeated, mode warn
$last_rm

by repo:
  r1: pgrep-f=2 rm-subst=1
  r2: pgrep-f=1 rm-subst=1
hook-error: 1
unparsable lines skipped: 1"
check_stats 'by agent' "pgrep-f: 3, 1 repeated, mode deny
  last: 2026-12-21T09:00:00Z r2 pkill -f c
rm-subst: 2, 0 repeated, mode warn
$last_rm

by agent:
  worker: pgrep-f=2 rm-subst=1
  -: pgrep-f=1 rm-subst=1
hook-error: 1
unparsable lines skipped: 1" --by agent
check_stats 'by rule' "pgrep-f: 3, 1 repeated, mode deny
  last: 2026-12-21T09:00:00Z r2 pkill -f c
rm-subst: 2, 0 repeated, mode warn
$last_rm

by rule:
  pgrep-f: pgrep-f=3
  rm-subst: rm-subst=2
hook-error: 1
unparsable lines skipped: 1" --by rule
check_stats 'since' "pgrep-f: 2, 0 repeated, mode deny
  last: 2026-12-21T09:00:00Z r2 pkill -f c
rm-subst: 1, 0 repeated, mode warn
$last_rm

by repo:
  r2: pgrep-f=1 rm-subst=1
  r1: pgrep-f=1
hook-error: 1
unparsable lines skipped: 1" --since 2026-12-20T11:30:00Z

[[ $(stats_run --log "$tmp/absent.jsonl") == 'no warnings logged' ]] || fail "stats: absent log"
: >"$tmp/empty.jsonl"
[[ $(stats_run --log "$tmp/empty.jsonl") == 'no warnings logged' ]] || fail "stats: empty log"
ok "stats on an absent and an empty log"
for bad in '--by x' '--since' '--since not-a-time' '--nope' '--by'; do
    set +e
    # shellcheck disable=SC2086
    stats_run --log "$fixture" $bad >"$tmp/out" 2>"$tmp/err"
    status=$?
    set -e
    [[ $status == 2 && ! -s $tmp/out && -s $tmp/err ]] || fail "stats $bad: status $status"
done
ok "stats rejects bad arguments with exit 2"
