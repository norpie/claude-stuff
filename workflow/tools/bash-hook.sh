#!/usr/bin/env bash
# PreToolUse hook on Bash (workflow-bash-hook): warns, or denies, when a command matches a pattern that breaks a
# workflow rule, and logs each match to $XDG_STATE_HOME/workflow-hooks/warnings.jsonl. Reads the hook's JSON on
# stdin. A rule's mode (warn or deny) comes from $WORKFLOW_HOOK_MODES, default ~/.claude/workflow/hook-modes.toml,
# lines of the form `<id> = "deny"`. Every failure path allows the command.
# shellcheck disable=SC2016
set -eEuo pipefail
trap 'exit 0' ERR
export LC_ALL=C TZ=UTC

state=${XDG_STATE_HOME:-${HOME:-}/.local/state}/workflow-hooks
log=$state/warnings.jsonl
modes=${WORKFLOW_HOOK_MODES:-${HOME:-}/.claude/workflow/hook-modes.toml}

log_error() {
    local t
    printf -v t '%(%Y-%m-%dT%H:%M:%SZ)T' -1
    { mkdir -p "$state" && printf '{"time":"%s","rule":"hook-error","mode":"warn","reason":"%s"}\n' "$t" "$1" >>"$log"; } 2>/dev/null || true
}

input=$(cat) || input=
if ! command -v jq >/dev/null 2>&1; then
    log_error "jq missing"
    exit 0
fi

fields=()
mapfile -d '' -t fields < <(printf '%s' "$input" | jq -j '
    (.tool_input.command // null) as $c
    | if ($c | type) != "string" then error("no command")
      else [$c, (.session_id // ""), (.agent_id // ""), (.agent_type // ""), (.cwd // "")]
           | map(tostring) | join("\u0000") + "\u0000" end' 2>/dev/null) || true
if ((${#fields[@]} < 5)) || [[ -z ${fields[0]} ]]; then
    log_error "input not parsable or has no command string"
    exit 0
fi
cmd=${fields[0]:0:65536}
session=${fields[1]} agent_id=${fields[2]} agent_type=${fields[3]} cwd=${fields[4]}

# The scanner: turns the command into one line per top-level simple command (quoted text and heredoc bodies
# dropped, `sh -c` arguments inlined in parentheses), then tests each rule on those lines.
read -r -d '' prog <<'AWK' || true
function trim(x) { gsub(/^[[:space:]]+|[[:space:]]+$/, "", x); return x }
function tail(x) { return substr(x, length(x) - 40) }
function is_shc(x) { return tail(x) ~ /(^|[[:space:];&|(){!\/])(sh|bash|zsh|dash)[[:space:]]+-[a-zA-Z]*c[[:space:]]+$/ }
function addline(x) { x = trim(x); if (x != "") L[++nl] = x }

function match_close(s, p, o, cl,   n, j, d, ch) {
  n = length(s); d = 0
  for (j = p; j <= n; j++) {
    ch = substr(s, j, 1)
    if (ch == o) d++
    else if (ch == cl) { d--; if (d == 0) return j }
  }
  return n
}

# s[i] is a double quote. Sets dq_end (index of the closing quote), dq_kept (the expansions inside) and dq_raw.
function dquote(s, i,   n, c, d, j, e, k, kept) {
  n = length(s); kept = ""; j = i + 1
  while (j <= n) {
    c = substr(s, j, 1)
    if (c == "\"") break
    if (c == "\\") { j += 2; continue }
    if (c == "$") {
      d = substr(s, j + 1, 1)
      if (d == "(") {
        e = match_close(s, j + 1, "(", ")")
        kept = kept "$(" scan(substr(s, j + 2, e - j - 2), 1) ")"
        j = e + 1; continue
      }
      if (d == "{") { e = match_close(s, j + 1, "{", "}"); kept = kept substr(s, j, e - j + 1); j = e + 1; continue }
      if (d ~ /[A-Za-z_]/) {
        k = j + 1
        while (k <= n && substr(s, k, 1) ~ /[A-Za-z0-9_]/) k++
        kept = kept substr(s, j, k - j); j = k; continue
      }
      if (d ~ /[0-9@*#?!$-]/) { kept = kept "$" d; j += 2; continue }
    }
    if (c == "`") {
      k = j + 1
      while (k <= n && substr(s, k, 1) != "`") { if (substr(s, k, 1) == "\\") k++; k++ }
      kept = kept substr(s, j, k - j + 1); j = k + 1; continue
    }
    j++
  }
  dq_end = j; dq_kept = kept; dq_raw = substr(s, i + 1, j - i - 1)
}

# s[i] is a newline with heredocs pending: returns the index just before the line after the last body.
function skip_heredocs(s, i,   n, pos, h, k, ln) {
  n = length(s); pos = i + 1
  for (h = 1; h <= npend; h++) {
    while (pos <= n) {
      k = pos
      while (k <= n && substr(s, k, 1) != "\n") k++
      ln = substr(s, pos, k - pos); pos = k + 1
      if (pd[h]) sub(/^\t+/, "", ln)
      if (ln == pw[h]) break
    }
  }
  npend = 0
  return pos - 1
}

function scan(s, inl,   n, i, j, c, p, r, e, k, raw, dash, w, ch) {
  n = length(s); r = ""
  for (i = 1; i <= n; i++) {
    c = substr(s, i, 1)
    if (c == "\\") { if (substr(s, i + 1, 1) == "\n") r = r " "; i++; continue }
    if (c == "'") {
      j = i + 1
      while (j <= n && substr(s, j, 1) != "'") j++
      raw = substr(s, i + 1, j - i - 1)
      if (is_shc(r)) r = r "(" scan(raw, 1) ")"; else r = r "''"
      i = j; continue
    }
    if (c == "\"") {
      dquote(s, i)
      e = dq_end; raw = dq_raw; k = dq_kept
      if (is_shc(r)) r = r "(" scan(raw, 1) ")"; else r = r "\"" k "\""
      i = e; continue
    }
    if (c == "<" && substr(s, i, 3) == "<<<") { r = r "<<<"; i += 2; continue }
    if (c == "<" && substr(s, i, 2) == "<<") {
      k = i + 2; dash = 0
      if (substr(s, k, 1) == "-") { dash = 1; k++ }
      while (substr(s, k, 1) ~ /[ \t]/) k++
      w = ""
      while (k <= n && substr(s, k, 1) !~ /[[:space:];&|()<>]/) {
        ch = substr(s, k, 1)
        if (ch != "'" && ch != "\"" && ch != "\\") w = w ch
        k++
      }
      npend++; pw[npend] = w; pd[npend] = dash
      r = r " "; i = k - 1; continue
    }
    if (c == ";" || c == "|" || c == "&" || c == "\n") {
      if (c == "&" && (substr(s, i - 1, 1) == ">" || substr(s, i - 1, 1) == "<" || substr(s, i + 1, 1) == ">")) { r = r c; continue }
      if (c != "\n" && substr(s, i + 1, 1) == c) i++
      if (inl) {
        r = r " ; "
        if (c == "\n" && npend > 0) i = skip_heredocs(s, i)
      } else {
        addline(r); r = ""
        if (c == "\n" && npend > 0) i = skip_heredocs(s, i)
      }
      continue
    }
    if (c == "#") {
      p = substr(s, i - 1, 1)
      if (i == 1 || p ~ /[[:space:];&|(]/) {
        while (i < n && substr(s, i + 1, 1) != "\n") i++
        continue
      }
    }
    r = r c
  }
  if (inl) return r
  addline(r)
  return ""
}

function rm_fires(line,   rem, a) {
  rem = line
  while (match(rem, RM)) {
    a = substr(rem, RSTART + RLENGTH); rem = a
    sub(/[;&|].*$/, "", a)
    gsub(/[$][{][A-Za-z_][A-Za-z0-9_]*:[?][^}]*[}]/, "", a)
    if (a ~ /[$`]/) return 1
  }
  return 0
}

function commit_fires(line,   a) {
  if (!match(line, GIT)) return 0
  a = substr(line, RSTART + RLENGTH)
  gsub(/[$][(][^)]*[)]/, "", a)
  sub(/[;&|].*$/, "", a)
  if (a ~ /(^|[[:space:]])-[a-zA-Z]*a[a-zA-Z]*([[:space:]]|$)/) return 1
  if (a ~ /(^|[[:space:]])--all([[:space:]]|$)/) return 1
  return a !~ /(^|[[:space:]])--([[:space:]]|$)/
}

function loop_fires(v,   rem) {
  if (v ~ /(timeout|break|exit|return|seq|[(][(]|-lt|-le|-gt|-ge|SECONDS)/) return 0
  rem = v
  while (match(rem, WH)) {
    rem = substr(rem, RSTART + RLENGTH)
    if (rem !~ /^(IFS=[^[:space:]]*[[:space:]]+)?read([[:space:]]|$)/) return 1
  }
  return 0
}

BEGIN {
  while ((getline ln) > 0) src = src (got++ ? "\n" : "") ln
  W = "(sudo|command|exec|nice|time|env|do|then|else|xargs([[:space:]]+-[^[:space:]]+)*|timeout([[:space:]]+-[^[:space:]]+)*[[:space:]]+[0-9.]+[smhd]?|[A-Za-z_][A-Za-z0-9_]*=[^[:space:]]*)"
  CP = "(^|[({;&|!])[[:space:]]*(" W "[[:space:]]+)*"
  PG = CP "(pgrep|pkill)[[:space:]]+([^;&|)]*[[:space:]])?(-[a-zA-Z0-9]*f[a-zA-Z0-9]*|--full)([[:space:])]|$)"
  RM = CP "rm[[:space:]]+"
  GIT = CP "git(([[:space:]]+-C[[:space:]]+[^[:space:]]+)|([[:space:]]+-c[[:space:]]+[^[:space:]]+)|([[:space:]]+--[a-z-]+(=[^[:space:]]+)?))*[[:space:]]+commit([[:space:]]|$|[)])"
  TO = CP "timeout([[:space:]]+-[^[:space:]]+)*[[:space:]]+[0-9.]+[smhd]?([[:space:]]|$)"
  WH = CP "(while|until)[[:space:]]+"
  BWC = "cargo([[:space:]]+[+][^[:space:]]+)?[[:space:]]+(build|test|nextest|clippy|check)"
  BWN = "nix[[:space:]]+(build|flake[[:space:]]+check)"
  BWRE = "(^|[[:space:](])(" BWC "|" BWN ")([[:space:])]|$)"

  scan(src, 0)
  for (j = 1; j <= nl; j++) whole = whole (j > 1 ? " ; " : "") L[j]
  for (j = 1; j <= nl; j++) {
    l = L[j]
    if (l ~ PG) f["pgrep-f"] = 1
    if (rm_fires(l)) f["rm-subst"] = 1
    if (commit_fires(l)) f["commit-paths"] = 1
    if (match(l, BWRE) && substr(l, 1, RSTART - 1) !~ /workflow-lock/) f["build-no-lock"] = 1
    if (match(l, TO)) {
      rem = substr(l, RSTART + RLENGTH)
      if (rem ~ BWRE || rem ~ /workflow-lock/) f["timeout-outside-lock"] = 1
    }
  }
  if (loop_fires(whole)) f["loop-no-limit"] = 1
  split("pgrep-f rm-subst commit-paths build-no-lock timeout-outside-lock loop-no-limit", ord, " ")
  for (j = 1; j <= 6; j++) if (ord[j] in f) print ord[j]
}
AWK

rules=$(printf '%s' "$cmd" | gawk "$prog" 2>/dev/null) || rules=
[[ -n $rules ]] || exit 0

# shellcheck disable=SC2016
declare -A msg=(
    [pgrep-f]="pgrep -f and pkill -f match their own shell's command line; stop or wait on a process by the PID you saved."
    [rm-subst]='rm with a command substitution or an unchecked variable can delete the wrong thing or hang; use literal paths or "${DIR:?}".'
    [commit-paths]="commit with explicit paths: git commit -m '…' -- <paths>, never -a."
    [build-no-lock]="builds and tests run through workflow-lock --build <command>."
    [timeout-outside-lock]="use workflow-lock --build --limit <minutes> <command> rather than timeout around a build or test."
    [loop-no-limit]="this loop has no timeout, counter or break; bound it (timeout N, a counter, a break)."
)

mode_of() {
    local m=warn line
    if [[ -r $modes ]]; then
        while IFS= read -r line || [[ -n $line ]]; do
            line=${line%%#*}
            if [[ $line =~ ^[[:space:]]*([a-z-]+)[[:space:]]*=[[:space:]]*\"(warn|deny)\"[[:space:]]*$ ]] &&
                [[ ${BASH_REMATCH[1]} == "$1" ]]; then
                m=${BASH_REMATCH[2]}
            fi
        done <"$modes"
    fi
    printf '%s' "$m"
}

repo=
if [[ -n $cwd ]]; then
    common=$(git -C "$cwd" rev-parse --path-format=absolute --git-common-dir 2>/dev/null) || common=
    if [[ -n $common ]]; then
        repo=$(basename "$(dirname "$common")")
        # A project's folder in the notes repo is the one with a STATUS.md.
        notes=$(realpath -m -- "${WORKFLOW_NOTES_DIR:-${HOME:-}/repos/notes}")
        if [[ $common == "$notes/.git" ]]; then
            at=$(realpath -- "$cwd")
            while [[ $at == "$notes"/* && ! -e $at/STATUS.md ]]; do at=${at%/*}; done
            [[ $at != "$notes"/* ]] || repo=${at##*/}
        fi
    else
        repo=$(basename "$cwd")
    fi
fi
printf -v now '%(%Y-%m-%dT%H:%M:%SZ)T' -1

deny=0 warn_text='' deny_text=''
while IFS= read -r id; do
    [[ -n $id ]] || continue
    m=$(mode_of "$id")
    text="workflow-bash-hook [$id]: ${msg[$id]}"
    deny_text+="${deny_text:+ }$text"
    if [[ $m == deny ]]; then
        deny=1
    else
        warn_text+="${warn_text:+$'\n'}$text (warning only; logged)"
    fi
    line=$(jq -nc --arg time "$now" --arg rule "$id" --arg mode "$m" --arg session "$session" \
        --arg aid "$agent_id" --arg atype "$agent_type" --arg cwd "$cwd" --arg repo "$repo" --arg cmd "$cmd" '
        def n: if . == "" then null else . end;
        {time: $time, rule: $rule, mode: $mode, session: ($session | n), agent_id: ($aid | n),
         agent_type: ($atype | n), cwd: ($cwd | n), repo: ($repo | n), command: $cmd[0:300]}') || line=
    if [[ -n $line ]]; then
        { mkdir -p "$state" && printf '%s\n' "$line" >>"$log"; } 2>/dev/null || true
    fi
done <<<"$rules"

if ((deny)); then
    jq -nc --arg r "$deny_text" '{hookSpecificOutput: {hookEventName: "PreToolUse",
        permissionDecision: "deny", permissionDecisionReason: $r}}'
else
    jq -nc --arg c "$warn_text" '{hookSpecificOutput: {hookEventName: "PreToolUse", additionalContext: $c}}'
fi
