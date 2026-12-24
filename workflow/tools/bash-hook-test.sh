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
# RUN_AGENT sets the call's agent_id and RUN_BG its run_in_background.
run() {
    : >"$log" 2>/dev/null || true
    jq -nc --arg c "$1" --arg d "${2:-$tmp}" --arg a "${RUN_AGENT:-}" --arg bg "${RUN_BG:-}" '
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

fires pgrep-f 'pgrep -f foo' 'pkill -f "x y"' 'pkill -9 -fx wait' 'while true; do pgrep -af x && break; done' \
    'timeout 5 pgrep -f x' 'sudo pkill --full x' 'cd /tmp && pgrep -f x' "sh -c 'pkill -f x'"
silent pgrep-f 'pgrep foo' 'pkill -x foo' 'git commit -m "fix pgrep -f use" -- a.sh' 'echo "pkill -f"' \
    'grep -f pat file' "git commit -m 'pgrep -f' -- a" "$heredoc" 'echo pgrep -f x'

fires rm-subst 'rm -rf "$(cat dir)"' 'rm $f' 'rm -rf "$DIR"' 'kill $(cat pid); rm -rf "$(cat dir)"' \
    'rm -f `cat x`' 'rm "${DIR}/x"' 'rm -rf "${DIR:-x}"' 'for f in a; do rm $f; done'
silent rm-subst 'rm -rf "${DIR:?}"' 'rm -rf "${tmp:?}/x"' 'git rm $f' 'rm -rf /tmp/literal' 'ls "$(pwd)"' \
    'echo rm $f' 'rm -f a b' "$heredoc"

fires commit-paths 'git commit -am x' 'git commit -m x' 'git commit -a -m x' 'git -C d commit -m x' \
    'git commit --all -m x' 'git commit -m "x" && ls'
silent commit-paths 'git commit -m x -- a b' 'git status' 'git commit -m "x" -- a.sh' 'git -C d commit -m x -- p' \
    'git log --amend' "$heredoc" 'echo git commit -am x'

fires build-no-lock 'cargo build' 'cd x && cargo build' "nix develop -c sh -c 'cargo test'" 'nix build .#x' \
    'cargo +nightly clippy' 'nix flake check' 'nix develop -c cargo nextest run' 'workflow-lock --build true; cargo test'
silent build-no-lock 'workflow-lock --build nix develop -c cargo build' \
    "workflow-lock --build nix develop -c sh -c 'cargo fmt --all --check && cargo clippy'" \
    'workflow-lock --build cargo test' 'cargo fmt --all --check' 'cargo run -p x' 'echo "cargo build"' \
    'workflow-tmux -L t new -d' 'git commit -m "cargo build" -- a'

fires timeout-outside-lock 'timeout 60 cargo test' 'timeout 600 workflow-lock --build cargo build' \
    'timeout -k 5 60 nix build .#x' 'timeout 30s cargo clippy'
silent timeout-outside-lock 'timeout 5 sleep 1' 'workflow-lock --build --limit 5 cargo test' \
    "timeout 600 bash -c 'until [ -e f ]; do sleep 1; done'" 'cargo test'
run 'timeout 60 cargo test'
[[ $rules == "build-no-lock timeout-outside-lock" ]] || fail "timeout 60 cargo test: rules: $rules"

fires loop-no-limit 'until [ -e f ]; do sleep 1; done' 'while true; do sleep 1; done' \
    'until grep -q x f; do sleep 2; done' 'while ! [ -e f ]; do sleep 1; done'
silent loop-no-limit 'while read -r l; do echo "$l"; done < f' 'while IFS= read -r l; do :; done' \
    "timeout 600 bash -c 'until [ -e f ]; do sleep 1; done'" \
    'until [ -e f ]; do sleep 1; [ "$i" -gt 5 ] && break; done' 'for i in 1 2 3; do echo "$i"; done' \
    'while [ "$i" -lt 5 ]; do i=$((i + 1)); done'
none 'ls -la' 'echo hello' 'git status'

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
run "pgrep -f x; cd $W" "$R"
[[ $(jq -r '[.rule, .mode] | join(":")' "$log" | paste -sd' ') == 'pgrep-f:warn lead-worktree-cd:deny' ]] ||
    fail "lead-worktree-cd beside a warn rule: $(cat "$log")"
jq -e '.hookSpecificOutput.permissionDecisionReason | test("pgrep-f") and test("lead-worktree-cd")' "$tmp/out" >/dev/null ||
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
run "${msgcommit/-m/-am}"
[[ $rules == commit-paths ]] || fail "heredoc message with -am: rules: ${rules:-none}"
run 'rm -rf "$(cat dir)"'
[[ $rules == rm-subst ]] || fail "rm in a command substitution: rules: ${rules:-none}"
ok "heredoc bodies inside a quoted command substitution are skipped"

# The log line.
git init -q "$tmp/scratch"
git -C "$tmp/scratch" -c user.name=t -c user.email=t@example.invalid commit -q --allow-empty -m init
git -C "$tmp/scratch" worktree add -q "$tmp/wt"
jq -nc --arg d "$tmp/wt" '{tool_input: {command: "pgrep -f x"}, session_id: "S", agent_id: "A", agent_type: "worker", cwd: $d}' |
    hook_run >"$tmp/out"
line=$(tail -n 1 "$log")
[[ $(jq -r '[.rule, .mode, .session, .agent_id, .agent_type, .cwd, .repo, .command] | join("|")' <<<"$line") == "pgrep-f|warn|S|A|worker|$tmp/wt|scratch|pgrep -f x" ]] ||
    fail "log line: $line"
jq -e '.time | test("^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$")' <<<"$line" >/dev/null || fail "log time: $line"
ok "log line fields, repo from a worktree"

notes=$HOME/repos/notes
git init -q "$notes"
mkdir -p "$notes/group/app/plans" "$notes/other"
touch "$notes/group/app/STATUS.md"
for pair in "group/app:app" "group/app/plans:app" "other:notes" ".:notes"; do
    run 'pgrep -f x' "$notes/${pair%:*}"
    [[ $(tail -n 1 "$log" | jq -r .repo) == "${pair#*:}" ]] || fail "repo in ${pair%:*}: $(tail -n 1 "$log")"
done
ok "a notes folder counts as its code repo"

run 'pgrep -f x'
line=$(tail -n 1 "$log")
[[ $(jq -c '[.agent_id, .agent_type, .repo]' <<<"$line") == '[null,null,"'"$(basename "$tmp")"'"]' ]] || fail "log line without agent: $line"
ok "log line without agent fields"

long=$(printf 'x%.0s' $(seq 400))
run "pgrep -f $long"
[[ $(jq -r '.command | length' "$log") == 300 ]] || fail "command not cut to 300"
ok "command cut to 300 characters"

# The output forms.
run 'pgrep -f x'
got=$(jq -r '.hookSpecificOutput | [.hookEventName, (.permissionDecision // "none"), .additionalContext] | join("|")' "$tmp/out")
want="PreToolUse|none|workflow-bash-hook [pgrep-f]: pgrep -f and pkill -f match their own shell's command line; stop or wait on a process by the PID you saved. (warning only; logged)"
[[ $got == "$want" ]] || fail "warn output: $(cat "$tmp/out")"
ok "warn output"

mkdir -p "$HOME/.claude/workflow"
printf '# modes\npgrep-f = "deny"  # strict\nrm-subst = "warn"\nbuild-no-lock = "maybe"\n' >"$HOME/.claude/workflow/hook-modes.toml"
run 'pkill -f x; rm $f; cargo build'
[[ $(jq -r '.hookSpecificOutput | [.permissionDecision, .permissionDecisionReason] | join("|")' "$tmp/out") == deny\|*'[pgrep-f]'*'[rm-subst]'* ]] ||
    fail "deny output: $(cat "$tmp/out")"
[[ $(jq -r '[.rule, .mode] | join(":")' "$log" | paste -sd' ') == 'pgrep-f:deny rm-subst:warn build-no-lock:warn' ]] || fail "modes in log: $(cat "$log")"
run 'rm $f'
jq -e '.hookSpecificOutput | has("permissionDecision") | not' "$tmp/out" >/dev/null || fail "warn rule beside a deny rule: $(cat "$tmp/out")"
WORKFLOW_HOOK_MODES=$tmp/other.toml
export WORKFLOW_HOOK_MODES
printf 'rm-subst = "deny"\n' >"$WORKFLOW_HOOK_MODES"
run 'rm $f'
[[ $(jq -r '.hookSpecificOutput.permissionDecision' "$tmp/out") == deny ]] || fail "WORKFLOW_HOOK_MODES: $(cat "$tmp/out")"
unset WORKFLOW_HOOK_MODES
rm -f "$HOME/.claude/workflow/hook-modes.toml"
ok "deny mode for one rule while another stays warn"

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
    out=$(echo '{"tool_input":{"command":"pgrep -f x"}}' | PATH=$tmp/nojq "$BASH" "$src") || fail "no jq: exit status $?"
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
