#!/usr/bin/env bash
# PreToolUse hook on Bash (workflow-bash-hook): warns, or denies, when a command matches a pattern that breaks a
# workflow rule, and logs each match to $XDG_STATE_HOME/workflow-hooks/warnings.jsonl. Reads the hook's JSON on
# stdin. A rule's mode (warn or deny) comes from $WORKFLOW_HOOK_MODES, default ~/.claude/workflow/hook-modes.toml,
# lines of the form `<id> = "warn"`. Without one, commit-paths and rm-var warn and the others deny. Every failure
# path allows the command.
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
      else [$c, (.session_id // ""), (.agent_id // ""), (.agent_type // ""), (.cwd // ""),
            (.tool_input.run_in_background // false)]
           | map(tostring) | join("\u0000") + "\u0000" end' 2>/dev/null) || true
if ((${#fields[@]} < 6)) || [[ -z ${fields[0]} ]]; then
    log_error "input not parsable or has no command string"
    exit 0
fi
cmd=${fields[0]:0:65536}
session=${fields[1]} agent_id=${fields[2]} agent_type=${fields[3]} cwd=${fields[4]} background=${fields[5]}

# How to skip over shell syntax, for both programs below: `s` is the command and `n` its length. Heredocs go to
# gawk by descriptor, since bash's own `read` takes one a byte at a time.
with_lib() {
    "$@" 3<<'AWK'
function at(i) { return substr(s, i, 1) }
function is_meta(c) { return c == "" || index(" \t\n;&|()<>", c) > 0 }

# parens, arith, squote, ansi, backtick, skipdq, brace and subst take the index where a construct opens and
# return the index of its last character.
function parens(i,   d, c) {
  for (; i <= n; i++) {
    c = at(i)
    if (c == "(") d++
    else if (c == ")" && --d == 0) return i
  }
  return 0
}
function arith(i,   e) {
  if (at(i + 1) != "(") return 0
  e = parens(i)
  return e && parens(i + 1) == e - 1 ? e : 0
}
function squote(i) {
  for (i++; i <= n; i++) if (at(i) == "'") return i
  bad = 1
  return n
}
function ansi(i,   c) {
  for (i++; i <= n; i++) { c = at(i); if (c == "\\") i++; else if (c == "'") return i }
  bad = 1
  return n
}
function backtick(i,   c) {
  for (i++; i <= n; i++) { c = at(i); if (c == "\\") i++; else if (c == "`") return i }
  bad = 1
  return n
}
function skipdq(i,   c) {
  for (i++; i <= n; i++) {
    c = at(i)
    if (c == "\\") i++
    else if (c == "\"") return i
    else if (c == "`") i = backtick(i)
    else if (c == "$" && at(i + 1) == "(") i = subst(i + 1)
    else if (c == "$" && at(i + 1) == "{") i = brace(i + 1)
  }
  bad = 1
  return n
}
function brace(i,   c, d) {
  for (; i <= n; i++) {
    c = at(i)
    if (c == "\\") i++
    else if (c == "'") i = squote(i)
    else if (c == "\"") i = skipdq(i)
    else if (c == "`") i = backtick(i)
    else if (c == "$" && at(i + 1) == "(") i = subst(i + 1)
    else if (c == "{") d++
    else if (c == "}" && --d == 0) return i
  }
  bad = 1
  return n
}
# i is at "<<": queues the delimiter in hw and hd.
function heredoc(i, hw, hd,   c, w) {
  i += 2
  hd[++hw[0]] = 0
  if (at(i) == "-") { hd[hw[0]] = 1; i++ }
  while (at(i) == " " || at(i) == "\t") i++
  for (; i <= n && !is_meta(at(i)); i++) {
    c = at(i)
    if (c != "'" && c != "\"" && c != "\\") w = w c
  }
  hw[hw[0]] = w
  return i - 1
}
# i is at a newline: returns the index just before the newline or end that follows the last queued body.
function bodies(i, hw, hd,   h, k, ln) {
  for (h = 1; h <= hw[0]; h++) {
    while (i < n) {
      for (k = i + 1; k <= n && at(k) != "\n"; k++) ;
      ln = substr(s, i + 1, k - i - 1); i = k
      if (hd[h]) sub(/^\t+/, "", ln)
      if (ln == hw[h]) break
    }
  }
  hw[0] = 0
  return i - 1
}
# A command or process substitution, from its "(".
function subst(i,   c, d, e, hw, hd) {
  if ((e = arith(i))) return e
  hw[0] = 0
  for (; i <= n; i++) {
    c = at(i)
    if (c == "\\") i++
    else if (c == "'") i = at(i - 1) == "$" ? ansi(i) : squote(i)
    else if (c == "\"") i = skipdq(i)
    else if (c == "`") i = backtick(i)
    else if (c == "#" && index(" \t\n;&|(", at(i - 1))) { while (i < n && at(i + 1) != "\n") i++ }
    else if (substr(s, i, 3) == "<<<") i += 2
    else if (substr(s, i, 2) == "<<") i = heredoc(i, hw, hd)
    else if (c == "\n" && hw[0]) i = bodies(i, hw, hd)
    else if (c == "(") { if ((e = arith(i))) i = e; else d++ }
    else if (c == ")" && --d == 0) return i
  }
  bad = 1
  return n
}
AWK
}

# The scanner turns the command into one normalized text, in which a quoted string is part of one word with its special
# characters encoded, and $(...), backticks and `sh -c` arguments are groups in parentheses. A walk over the text then
# tests each rule on its simple commands, past the wrappers it knows. What it can't follow (a wrapper or variable it
# doesn't know, a script, a heredoc body) matches nothing.
#
# Codes in the text: \001 N \002 the group N, \003 before an expansion in double quotes, \005 the & of a redirection,
# \006 &&, \010 ||, \016 to \035 the encoded characters, \036 $$, \037 a command substitution inside ${...}.
scan_rules() {
    CD_CWD=$cwd gawk -f /dev/fd/3 -f /dev/fd/4 4<<'AWK'
function enc(x,   i, m, c, r) {
  if (x !~ /[[:space:];|&()<>`$"'\\#]/) return x
  m = length(x)
  if (m > 2000) m = 2000
  for (i = 1; i <= m; i++) { c = substr(x, i, 1); r = r ((c in code) ? code[c] : c) }
  return r
}
function dec(x,   i, m, c, r) {
  m = length(x)
  for (i = 1; i <= m; i++) { c = substr(x, i, 1); r = r ((c in char) ? char[c] : c) }
  return r
}
function is_shc(r) {
  return substr(r, length(r) - 60) ~ /(^|[[:space:];&|(){!\/])(sh|bash|zsh|dash)([[:space:]]+-[^[:space:]]+)*[[:space:]]+-[a-zA-Z]*c[[:space:]]+$/
}
# i is at a "$": returns the text for the expansion and leaves the index of its last character in dol_end.
function expansion(i, mark,   d, e, x) {
  d = at(i + 1); dol_end = i + 1
  if (d == "$") return "\036"
  if (d == "(") {
    if ((e = arith(i + 1))) { dol_end = e; return "_" }
    e = subst(i + 1)
    x = "$(" scan(i + 2, e - 1) ")"
    dol_end = e
    return x
  }
  if (d == "{") {
    dol_end = e = brace(i + 1); x = substr(s, i, e - i + 1)
    if (x ~ /^[$][{][A-Za-z_][A-Za-z0-9_]*(\[[@*]\])?[}]$/) return mark x
    if (x ~ /^[$][{][A-Za-z_][A-Za-z0-9_]*:[?]/) return "_"
    return x ~ /[$][(]|`/ ? "${\037}" : "${_}"
  }
  if (d ~ /[A-Za-z_]/) {
    for (e = i + 1; e < n && at(e + 1) ~ /[A-Za-z0-9_]/; e++) ;
    dol_end = e
    return mark substr(s, i, e - i + 1)
  }
  if (d != "" && index("0123456789@*#?!-", d)) return "$" (d == "#" ? "_" : d)
  dol_end = i
  return code["$"]
}
function dquoted(i, b,   c, d, r) {
  for (; i <= b; i++) {
    c = at(i)
    if (c == "\\") {
      d = at(++i)
      if (d != "" && index("$`\"\\", d)) r = r code[d]
      else if (d != "\n") r = r code["\\"] enc(d)
    } else if (c == "$") { r = r expansion(i, "\003"); i = dol_end }
    else if (c == "`") { d = backtick(i); r = r "$(" scan(i + 1, d - 1) ")"; i = d }
    else r = r ((c in code) ? code[c] : c)
  }
  return r == "" ? "''" : r
}
function scan(i, b,   first, n0, c, d, e, r, hw, hd) {
  first = i; n0 = n; n = b; hw[0] = 0
  for (; i <= n; i++) {
    c = at(i); d = i < n ? at(i + 1) : ""
    if (c == "\\") { if (d != "\n") r = r enc(d); i++ }
    else if (c == "'") {
      e = squote(i)
      if (is_shc(r)) r = r "(" scan(i + 1, e - 1) ")"
      else r = r (e == i + 1 ? "''" : enc(substr(s, i + 1, e - i - 1)))
      i = e
    } else if (c == "\"") {
      e = skipdq(i)
      if (is_shc(r)) r = r "(" scan(i + 1, e - 1) ")"
      else r = r dquoted(i + 1, e - 1)
      i = e
    } else if (c == "$" && d == "'") { e = ansi(i + 1); r = r enc(substr(s, i + 2, e - i - 2)); i = e }
    else if (c == "$" && d == "\"") continue
    else if (c == "$") { r = r expansion(i, ""); i = dol_end }
    else if (c == "`") { e = backtick(i); r = r "$(" scan(i + 1, e - 1) ")"; i = e }
    else if (c == "(" && (e = arith(i))) { r = r "_"; i = e }
    else if (c == "<" && substr(s, i, 3) == "<<<") { r = r "<<<"; i += 2 }
    else if (c == "<" && d == "<") { i = heredoc(i, hw, hd); r = r " " }
    else if (c == "&" && (d == ">" || (i > first && at(i - 1) ~ /[<>]/))) r = r "\005"
    else if (c == "&" && d == "&") { r = r " \006 "; i++ }
    else if (c == "|" && d == "|") { r = r " \010 "; i++ }
    else if (c == "|" && i > first && at(i - 1) == ">") continue
    else if (c == "|") { r = r " | "; if (d == "&") i++ }
    else if (c == "&") r = r " & "
    else if (c == ";" || c == "\n") { r = r " ; "; if (c == "\n" && hw[0]) i = bodies(i, hw, hd) }
    else if (c == "#" && (i == first || at(i - 1) ~ /[[:space:];&|(]/)) { while (i < n && at(i + 1) != "\n") i++ }
    else r = r c
  }
  n = n0
  return r
}

function expand(w, quoted,   r, x, v, tok) {
  while (match(w, /\003?[$]([A-Za-z_][A-Za-z0-9_]*|[{][A-Za-z_][A-Za-z0-9_]*(\[[@*]\])?[}])/)) {
    x = v = tok = substr(w, RSTART, RLENGTH); r = r substr(w, 1, RSTART - 1); w = substr(w, RSTART + RLENGTH)
    gsub(/[^A-Za-z0-9_]/, "", x)
    if (x in val) {
      v = val[x]
      if (quoted || (tok ~ /^\003/ && tok !~ /\[/)) gsub(/ /, code[" "], v)
      else gsub(code[" "] "|" code["\n"], " ", v)
    }
    r = r v
  }
  return r w
}
function words(x, W,   R, V, m, i, j, k, nw, w) {
  m = split(x, R, " ")
  for (i = 1; i <= m; i++) {
    if (R[i] !~ /[$][A-Za-z_{]/) { W[++nw] = R[i]; continue }
    w = expand(R[i], R[i] ~ ASSIGN)
    k = split(w, V, " ")
    for (j = 1; j <= k; j++) W[++nw] = V[j]
  }
  return nw
}

# val holds the text the command gives a variable, tmpdir marks one set by mktemp, and found one with pgrep -f's output.
function forget(name) { delete val[name]; delete tmpdir[name]; delete found[name] }
function name_of(w) { sub(/[+]?=.*/, "", w); return w }
function group_of(w) { sub(/^[^\001]*\001/, "", w); sub(/\002.*/, "", w); return w }
# The substitutions in the words of an assignment are walked before this, which is where found is set.
function assign(w,   name, v) {
  name = name_of(w); v = w; sub(/^[^=]*=/, "", v)
  delete val[name]; delete tmpdir[name]
  if (w ~ /^[^=]*[+]=/ || v == "" || v == "''") return
  if (v !~ /\001/) { val[name] = v; return }
  if (v ~ /^\001[0-9]+\002$/ && G[group_of(v)] !~ /\001|[(]/) val[name] = G[group_of(v)]
  else if (v ~ /^[$]\001[0-9]+\002$/ && G[group_of(v)] ~ MKTEMP) tmpdir[name] = 1
}

# The folder a path names when the shell is in dir, or "" when that can't be told.
function resolve(x) {
  if (x ~ /^\003?[$][A-Za-z_{]/) {
    sub(/^\003?[$][{]?/, "", x); sub(/[^A-Za-z0-9_].*/, "", x)
    return x in tmpdir ? "/tmp/_" : ""
  }
  if (x ~ /^[$]\001/) return G[group_of(x)] ~ MKTEMP ? "/tmp/_" : ""
  if (x == "" || x ~ /^[$~-]/) return ""
  return x ~ /^\// ? x : dir == "" ? "" : dir "/" x
}
function in_tmp(d) {
  while (sub(/\/[^\/]+\/\.\.(\/|$)/, "/", d)) ;
  return d ~ /^\/tmp(\/|$)/
}

function skip_options(W, k, nw, valued) {
  for (; k <= nw && W[k] ~ /^-/; k++) {
    if (W[k] == "--") return k + 1
    if (W[k] ~ /^--(signal|kill-after|unit|property|slice|setenv|working-directory|adjustment)$/) k++
    else if (length(W[k]) == 2 && index(valued, substr(W[k], 2))) k++
  }
  return k
}
# k is after `workflow-lock`: returns the index of its command, and sets lock_mode when it asks for the machine.
function skip_lock(W, k, nw) {
  lock_mode = 0
  for (; k <= nw && W[k] ~ /^--/; k++) {
    if (W[k] ~ /^--(build|quiet|load)$/) lock_mode = 1
    else if (W[k] ~ /^--(need|limit|memory-limit)$/) k++
  }
  return k
}
# A command under a timeout that may be a wrapper script around workflow-lock.
function check_timed(W, k, nw) {
  if (W[k] ~ /(grep|rg|ps|echo|printf|cat|man|which)$/) return
  while (++k <= nw) if (W[k] == "workflow-lock") {
    skip_lock(W, k + 1, nw)
    if (lock_mode) f["timeout-outside-lock"] = 1
  }
}

function is_redirection(w) { return w ~ /^[0-9]*\005?[<>]/ }
function is_build(W, k, nw,   verb, here, other) {
  if (W[k] == "cargo") {
    if (W[++k] ~ /^[+]/) k++
    k = skip_options(W, k, nw, "")
    if (W[k] !~ /^(build|test|nextest|clippy|check)$/) return 0
    if (W[k] == "nextest") {
      k = skip_options(W, k + 1, nw, "")
      if (W[k] !~ /^(run|list|archive)$/) return 0
    }
    for (; k <= nw && W[k] != "--"; k++) if (W[k] ~ /^(--version|-V|--help|-h)$/) return 0
    return 1
  }
  k = skip_options(W, k + 1, nw, "")
  verb = W[k]
  if (verb == "flake") verb = verb " " W[++k]
  if (verb != "build" && verb != "flake check") return 0
  # What it builds: something here (also when it names nothing), or only things from elsewhere, which a cache has.
  while (++k <= nw) {
    if (W[k] ~ /^(--dry-run|--no-build|--help|--version|--expr)$/) return 0
    if (W[k] ~ /^(--option|--override-input|--arg|--argstr)$/) k += 2
    else if (W[k] ~ /^(-f|--file)$/) { here = 1; k++ }
    else if (W[k] ~ /^(-o|-j|--out-link|--profile|--max-jobs|--cores|--system|--store|--eval-store|--builders|--log-format|--inputs-from|--update-input)$/) k++
    else if (is_redirection(W[k])) { if (W[k] ~ /[<>]$/) k++ }
    else if (W[k] ~ /^-/) continue
    else if (W[k] ~ /^([.#\/]|path:|self#|git[+]file:)/ && W[k] !~ /^\/nix\/store\/|[.]src$/) here = 1
    else other = 1
  }
  return here || !other
}

function check_rm(W, k, nw) {
  while (++k <= nw) {
    if (is_redirection(W[k])) { if (W[k] ~ /[<>]$/) k++ }
    else if (W[k] ~ /[$]\001|\037/) f["rm-subst"] = 1
    else if (W[k] ~ /[$]/) f["rm-var"] = 1
  }
}

function check_git(W, k, nw,   d, all, fine) {
  d = dir
  while (++k <= nw && W[k] ~ /^-/) {
    if (W[k] == "-C") { d = resolve(W[++k]); if (d == "") d = dir }
    else if (W[k] == "-c") k++
  }
  if (W[k] == "apply") while (++k <= nw) if (W[k] == "--cached") staged = 1
  if (W[k] != "commit") return
  while (++k <= nw) {
    if (W[k] == "--") { fine = 1; break }
    if (W[k] == "--all" || W[k] ~ /^-[a-zA-Z]*a[a-zA-Z]*$/) all = 1
    if (W[k] ~ /^--(amend|fixup|pathspec-from-file)(=|$)/) fine = 1
    if (W[k] ~ /^-[a-zA-Z]*[mFCct]$/) k++
  }
  if ((all || !(fine || staged)) && !in_tmp(d)) f["commit-paths"] = 1
}

# Whether the pattern matches the command line of the shell that runs this command.
function matches_self(pat, exact, nocase,   t) {
  if (pat ~ /[$\001\036\037]/) return 0
  pat = dec(pat); t = "/bin/bash -c eval '" s "' < /dev/null"
  if (exact) pat = "^(" pat ")$"
  if (nocase) { pat = tolower(pat); t = tolower(t) }
  return t ~ pat
}
function check_pgrep(W, k, nw, S, P, i, use,   kills, full, exact, nocase, newest, list, file, pat, has, m, j, R) {
  kills = W[k] == "pkill"
  while (++k <= nw) {
    if (is_redirection(W[k])) {
      m = W[k]
      if (m ~ /[<>]$/) m = m W[++k]
      if (m ~ /^(1|\005)?>/ && m !~ />(\005|\/dev\/)/) file = 1
    } else if (W[k] == "--full") full = 1
    else if (W[k] == "--exact") exact = 1
    else if (W[k] == "--ignore-case") nocase = 1
    else if (W[k] == "--newest") newest = 1
    else if (W[k] ~ /^--parent/) return
    else if (W[k] == "--") { if (!has && k < nw) { pat = W[++k]; has = 1 } }
    else if (W[k] ~ /^--(signal|euid|uid|group|pgroup|session|terminal|delimiter)$/) k++
    else if (W[k] ~ /^-[a-zA-Z0-9]+$/) {
      if (W[k] ~ /P/) return
      if (W[k] ~ /f/) full = 1
      if (W[k] ~ /x/) exact = 1
      if (W[k] ~ /i/) nocase = 1
      if (W[k] ~ /n/) newest = 1
      if (W[k] ~ /[alc]/) list = 1
      if (W[k] ~ /[uUgGstdFO]$/) k++
    } else if (W[k] !~ /^-/ && !has) { pat = W[k]; has = 1 }
  }
  if (!full) return
  if (kills) { f["pgrep-f"] = 1; return }
  if (!has || own_pid_checked || !matches_self(pat, exact, nocase)) return
  for (j = i; P[j] == "|"; j++) {
    if (S[j + 1] ~ /grep[[:space:]]+(-[^[:space:]]+[[:space:]]+)*-[a-zA-Z]*v/) return
    if (S[j + 1] ~ /(^|[[:space:]])kill([[:space:]]|$)/) use = "wait"
    if (S[j + 1] ~ /^[[:space:]]*tee([[:space:]]|$)/) file = 1
    if (match(S[j + 1], /(^|[[:space:]])read[[:space:]]/)) {
      m = split(substr(S[j + 1], RSTART + RLENGTH), R, " ")
      for (; m; m--) if (R[m] ~ /^[A-Za-z_]/) found[R[m]] = 1
    }
  }
  if ((P[j] == "\006" || P[j] == "\010") && S[j + 1] ~ /^[[:space:]]*break([[:space:]]|$)/) use = "wait"
  if (use ~ /^var /) found[substr(use, 5)] = 1
  if (use == "wait" || (file && !list && !newest)) f["pgrep-f"] = 1
}
# A kill of, or wait on, a variable that holds pgrep -f's output.
function check_found(W, k, nw,   name, w) {
  name = W[k]
  while (++k <= nw) if ((name != "tail" || W[k] ~ /^--pid=/) && match(W[k], /[$][{]?[A-Za-z_][A-Za-z0-9_]*/)) {
    w = substr(W[k], RSTART, RLENGTH); gsub(/[${]/, "", w)
    if (w in found) f["pgrep-f"] = 1
  }
}

# The substitutions in a word. They run before the command, outside its wrappers.
function groups(w, lock, timed, use,   id) {
  while (match(w, /[$<>]\001[0-9]+\002/)) {
    id = substr(w, RSTART + 2, RLENGTH - 3); w = substr(w, RSTART + RLENGTH)
    walk(G[id], lock, timed, use)
  }
}

# Command i of the list S, with the separator after it in P. lock: under a lock; timed: under a timeout; use: what
# becomes of the output, "wait" for a wait or a kill and "var NAME" for a variable.
function simple(S, P, i, lock, timed, use,   W, nw, k, j, w, name, target, lock0, timed0) {
  nw = words(S[i], W)
  lock0 = lock; timed0 = timed
  for (k = 1; k <= nw; ) {
    w = W[k]
    if (w == "while" || w == "until") { cond = 1; k++ }
    else if (w == "do") { cond = 0; k++ }
    else if (w ~ /^(then|else|elif|if|!|[{])$/ || w ~ /^[A-Za-z_][A-Za-z0-9_-]*\001[0-9]+\002$/) k++
    else if (w == "function") k += 2
    else if (w ~ /^\001[0-9]+\002$/) { walk(G[group_of(w)], lock, timed, cond ? "wait" : use); return }
    else if (w ~ ASSIGN) {
      for (j = k; j <= nw && W[j] ~ ASSIGN; j++) {
        w = name_of(W[j]); delete found[w]
        groups(W[j], lock0, timed0, cond ? "wait" : "var " w)
      }
      if (j > nw) { for (; k <= nw; k++) assign(W[k]); return }
      k = j
    }
    else if (w == "timeout") { k = skip_options(W, k + 1, nw, "ks") + 1; timed = 1 }
    else if (w == "flock") k = skip_options(W, k + 1, nw, "wE") + 1
    else if (w == "taskset") k = skip_options(W, k + 1, nw, "") + 1
    else if (w == "workflow-lock") {
      k = skip_lock(W, k + 1, nw)
      if (lock_mode && timed) f["timeout-outside-lock"] = 1
      lock = 1; timed = 0
    }
    else if (w in WRAPPER) k = skip_options(W, k + 1, nw, WRAPPER[w])
    else if (w == "nix" && W[k + 1] ~ /^(develop|shell)$/) {
      for (j = k + 2; j <= nw && W[j] !~ /^(-c|--command)$/; j++) ;
      if (j > nw) break
      k = j + 1
    }
    else break
  }
  if (k > nw) return
  name = W[k]
  if (name ~ /^(.*\/)?(sh|bash|zsh|dash)$/) {
    for (j = k + 1; j <= nw && W[j] ~ /^-/; j++) ;
    if (W[j] ~ /^\001[0-9]+\002$/ && W[j - 1] ~ /^-[a-zA-Z]*c$/) {
      walk(G[group_of(W[j])], lock, timed, cond ? "wait" : use)
      return
    }
  }
  if (timed) check_timed(W, k, nw)
  if (name ~ /^(for|select)$/) { target = W[k + 1]; forget(target) }
  for (j = k; j <= nw; j++) if (W[j] ~ /\001/) {
    if (cond || name ~ /^(kill|wait)$/ || W[j] ~ /^--pid=/) w = "wait"
    else if (target != "") w = "var " target
    else if (W[j] ~ ASSIGN && name ~ /^(export|local|declare|readonly|typeset)$/) { w = name_of(W[j]); delete found[w]; w = "var " w }
    else w = ""
    groups(W[j], lock0, timed0, w)
  }
  if (name == "rm") check_rm(W, k, nw)
  else if (name == "git") check_git(W, k, nw)
  else if (name ~ /^p(grep|kill)$/) check_pgrep(W, k, nw, S, P, i, cond ? "wait" : use)
  else if (name ~ /^(cargo|nix)$/) { if (!lock && is_build(W, k, nw)) f["build-no-lock"] = 1 }
  else if (name ~ /^(kill|wait|tail)$/) check_found(W, k, nw)
  else if (name ~ /^(cd|pushd)$/) dir = resolve(W[skip_options(W, k + 1, nw, "")])
  else if (name ~ /^(export|local|declare|readonly|typeset)$/) { while (++k <= nw) if (W[k] ~ ASSIGN) assign(W[k]) }
  else if (name ~ /^(read|unset)$/) {
    # After a pipe, check_pgrep may have marked these.
    while (++k <= nw) if (i > 1 && P[i - 1] == "|") delete val[W[k]]; else forget(W[k])
  }
}

function walk(t, lock, timed, use,   S, P, cnt, seg, ch, d, i, dir0, cond0, rest, id) {
  dir0 = dir; cond0 = cond; cond = 0
  t = t " ;"
  while (match(t, /[;|&()\006\010]/)) {
    ch = substr(t, RSTART, 1); seg = seg substr(t, 1, RSTART - 1); t = substr(t, RSTART + 1)
    if (ch == "(") {
      d = 1; rest = t; i = 0
      while (d && match(rest, /[()]/)) {
        d += substr(rest, RSTART, 1) == "(" ? 1 : -1
        i += RSTART; rest = substr(rest, RSTART + 1)
      }
      if (d) break
      id = ++ngroups; G[id] = substr(t, 1, i - 1); t = rest
      seg = seg "\001" id "\002"
    } else if (ch == ")") seg = ""  # a case pattern
    else {
      if (seg ~ /[^[:space:]]/) { S[++cnt] = seg; P[cnt] = ch }
      seg = ""
    }
  }
  for (i = 1; i <= cnt; i++) simple(S, P, i, lock, timed, use)
  dir = dir0; cond = cond0
}

BEGIN {
  while ((getline ln) > 0) s = s (got++ ? "\n" : "") ln
  gsub(/[\001-\010\016-\037]/, "_", s)
  n = length(s)
  split("\n,\t, ,;,|,&,(,),<,>,`,$,\",',\\,#", special, ",")
  for (i = 1; i <= 16; i++) { code[special[i]] = sprintf("%c", 13 + i); char[sprintf("%c", 13 + i)] = special[i] }
  ASSIGN = "^[A-Za-z_][A-Za-z0-9_]*[+]?="
  MKTEMP = "^[[:space:]]*mktemp([[:space:]]|$)"
  # Commands that run the rest of their words, with the short options that take a value.
  WRAPPER["sudo"] = "ugh"; WRAPPER["command"] = ""; WRAPPER["exec"] = "a"; WRAPPER["nohup"] = ""; WRAPPER["setsid"] = ""
  WRAPPER["builtin"] = ""; WRAPPER["nice"] = "n"; WRAPPER["ionice"] = "cn"; WRAPPER["env"] = "uC"; WRAPPER["time"] = "fo"
  WRAPPER["stdbuf"] = "ioe"; WRAPPER["xargs"] = "IndPLsa"; WRAPPER["systemd-run"] = "pu"
  text = scan(1, n)
  # An unfinished command isn't one, or was misread, unless it was cut at the length limit.
  if (bad && n < 65536) exit
  own_pid_checked = text ~ /(=|-ne|-eq|-[a-zA-Z]*v[a-zA-Z]*)[[:space:]]*\036/
  dir = ENVIRON["CD_CWD"]
  walk(text, 0, 0, "")
  m = split("pgrep-f rm-subst rm-var commit-paths build-no-lock timeout-outside-lock", ord, " ")
  for (i = 1; i <= m; i++) if (ord[i] in f) print ord[i]
}
AWK
}

# Prints two lines for a command started in $CD_CWD: `bare-cat` if a top-level cat reads the command's own stdin,
# else nothing; then the folder the shell is left in, taking each command to succeed, or nothing when that can't
# be told. Prints nothing at all when the command can't be read to its end. The scanner above drops
# quoting, so it can't answer either.
follow_cd() {
    CD_CWD=$cwd gawk -f /dev/fd/3 -f /dev/fd/4 4<<'AWK'
# The word being read: w, with unk set when its value can't be told and quo when any of it was quoted.
function add(c) { inword = 1; w = w c }
function opaque() { inword = 1; unk = 1 }
function lookup(name) {
  if (name in var) add(var[name])
  else if (name == "HOME" && !(name in lost) && ENVIRON["HOME"] != "") add(ENVIRON["HOME"])
  else if (name == "PWD" && !(name in lost) && cur != "") add(cur)
  else opaque()
}
function unset_var(name) { delete var[name]; lost[name] = 1 }
# i is at "$", in or out of double quotes.
function dollar(i, quoted,   c, e, k, name) {
  c = at(i + 1)
  if (c == "(") { opaque(); return subst(i + 1) }
  if (c == "{") {
    e = brace(i + 1); name = substr(s, i + 2, e - i - 2)
    if (name ~ /^[A-Za-z_][A-Za-z0-9_]*$/) lookup(name); else opaque()
    return e
  }
  if (c ~ /[A-Za-z_]/) {
    for (k = i + 1; k <= n && at(k) ~ /[A-Za-z0-9_]/; k++) ;
    lookup(substr(s, i + 1, k - i - 1))
    return k - 1
  }
  if (c != "" && index("0123456789@*#?!$-", c)) { opaque(); return i + 1 }
  if (!quoted && c == "'") { opaque(); return ansi(i + 1) }
  if (!quoted && c == "\"") return i
  add("$")
  return i
}
function dquote(i,   c, d) {
  inword = 1; quo = 1
  for (i++; i <= n; i++) {
    c = at(i)
    if (c == "\"") return i
    if (c == "\\") {
      d = at(i + 1)
      if (d != "" && index("$`\"\\\n", d)) { if (d != "\n") add(d); i++ } else add(c)
    } else if (c == "$") i = dollar(i, 1)
    else if (c == "`") { opaque(); i = backtick(i) }
    else add(c)
  }
  bad = 1
  return n
}

# The folder state: cur ("" when unknown), old for `cd -`, and the pushd stack.
function snap() { return cur SUBSEP old SUBSEP stack }
function restore(x,   a) { split(x, a, SUBSEP); cur = a[1]; old = a[2]; stack = a[3] }
function join(dir,   a, b, i, m, k, r) {
  if (substr(dir, 1, 1) != "/") {
    if (cur == "") return ""
    dir = cur "/" dir
  }
  m = split(dir, a, "/")
  for (i = 1; i <= m; i++) {
    if (a[i] == "..") { if (k) k-- }
    else if (a[i] != "" && a[i] != ".") b[++k] = a[i]
  }
  for (i = 1; i <= k; i++) r = r "/" b[i]
  return r == "" ? "/" : r
}
function go(to) { old = cur; cur = to }

function assign(k,   p, name) {
  p = index(word[k], "=")
  name = substr(word[k], 1, p - 1)
  if (sub(/[+]$/, "", name) || unkw[k]) unset_var(name)
  else { var[name] = substr(word[k], p + 1); delete lost[name] }
}
function reads_stdin(k) {
  for (; k <= cnt; k++) {
    if (unkw[k]) return 0
    if (word[k] !~ /^(-|-[unbsvetETA]+|--(number|number-nonblank|squeeze-blank|show-all|show-ends|show-tabs|show-nonprinting))$/) return 0
  }
  return 1
}
# Applies the simple command collected in word[1..cnt] to the variables and the folder state.
function run_cmd(   k, j, name, args, to, in_fed) {
  in_fed = fed; fed = 0
  if (header == "for") { if (cnt) unset_var(word[1]); header = ""; cnt = 0; return }
  if (!cnt) return
  for (k = 1; k <= cnt && isas[k]; k++) ;
  if (k > cnt) { for (j = 1; j <= cnt; j++) assign(j); cnt = 0; return }
  while (k <= cnt && word[k] ~ /^(command|builtin|time|!)$/) k++
  name = k <= cnt && !unkw[k] ? word[k] : ""
  k++
  if (name == "exec" && in_fed) exec_fed = 1
  if (name == "cat" && !depth && !in_fed && !inpipe[0] && !exec_fed && reads_stdin(k)) cand = 1
  if (name == "read" || name ~ /^(export|local|declare)$/) {
    for (; k <= cnt; k++) {
      if (name != "read" && isas[k]) assign(k)
      else if (word[k] ~ /^[A-Za-z_][A-Za-z0-9_]*$/) unset_var(word[k])
    }
  } else if (name == "cd") {
    while (k <= cnt && word[k] ~ /^-[LPe@]+$/) k++
    if (k <= cnt && word[k] == "--") k++
    args = cnt - k + 1
    if (args <= 0) go(ENVIRON["HOME"])
    else if (args == 1) {
      if (unkw[k]) go("")
      else if (word[k] == "-") go(old)
      else go(join(word[k]))
    }
  } else if (name == "pushd") {
    if (cnt == k && word[k] !~ /^[-+]/) {
      to = unkw[k] ? "" : join(word[k])
      stack = cur "\001" stack
      go(to)
    } else cur = ""
  } else if (name == "popd") {
    j = index(stack, "\001")
    if (k > cnt && j) { to = substr(stack, 1, j - 1); stack = substr(stack, j + 1); go(to) }
    else cur = ""
  }
  cnt = 0
}

# Frame `depth` holds where its current and-or list and pipeline began, and whether the pipeline moves nothing.
function end_pipe() {
  if (inpipe[depth] || afteror[depth]) restore(pipe[depth])
  pipe[depth] = snap(); inpipe[depth] = 0; afteror[depth] = 0
}
# A command separator: ";" (also a newline), "&&", "||", "|" or "&".
function operator(op) {
  run_cmd(); redir = 0
  # A background list reads /dev/null.
  if (!depth && (op == ";" || op == "&")) { if (op == ";" && cand) bare = 1; cand = 0 }
  if (op == "|") { restore(pipe[depth]); inpipe[depth] = 1; pending = 1; return }
  end_pipe()
  if (op == "&&" || op == "||") { if (op == "||") afteror[depth] = 1; pending = 1; return }
  if (op == "&") { restore(list[depth]); pipe[depth] = snap() }
  list[depth] = snap()
}
# A subshell and a function body end in the folder they started in.
function push(type) {
  depth++
  ftype[depth] = type; own[depth] = type == "(" || fn; start[depth] = snap()
  list[depth] = snap(); pipe[depth] = snap(); inpipe[depth] = 0; afteror[depth] = 0; pat[depth] = 0
  fn = 0; pending = 0
}
function pop(type) {
  if (!depth || ftype[depth] != type) { bad = 1; return }
  run_cmd(); end_pipe()
  if (own[depth]) restore(start[depth])
  depth--; pending = 0; redir = 0
}
function keep(x, unknown, assignment) { cnt++; word[cnt] = x; unkw[cnt] = unknown; isas[cnt] = assignment; pending = 0 }

function end_word(   x, u, q, a) {
  if (!inword) return
  x = w; u = unk; q = quo; a = isasn
  w = ""; inword = 0; unk = 0; quo = 0; isasn = 0
  if (redir) { redir = 0; return }
  pending = 0
  if (header == "function") { if (x == "cat") catfn = 1; header = ""; fn = 1; pending = 1; return }
  if (header == "case") {
    if (x == "in" && !q && cnt) { header = ""; cnt = 0; pat[depth] = 1 }
    else keep(x, u, a)
    return
  }
  if (header == "for" && x == "do" && !q && cnt) run_cmd()
  if (!cnt && !q && !u && header == "") {
    if (pat[depth]) { if (x == "esac") { pop("case"); return } }
    else if (x == "then" || x == "do" || x == "else" || x == "elif" || x == "!" || x == "time") return
    else if (x == "{") { push("{"); return }
    else if (x == "}") { pop("{"); return }
    else if (x == "if") { push("if"); return }
    else if (x == "fi") { pop("if"); return }
    else if (x == "while" || x == "until") { push("loop"); return }
    else if (x == "for" || x == "select") { push("loop"); header = "for"; return }
    else if (x == "done") { pop("loop"); return }
    else if (x == "case") { push("case"); header = "case"; return }
    else if (x == "esac") { pop("case"); return }
    else if (x == "function") { header = "function"; return }
  }
  keep(x, u, a)
}

# The index of the ")" that follows i with only blanks between, or 0.
function empty_parens(i) {
  for (i++; at(i) == " " || at(i) == "\t"; i++) ;
  return at(i) == ")" ? i : 0
}
# i is at "[[": returns the index of the last character of its "]]".
function test_end(i,   c) {
  for (i += 2; i <= n; i++) {
    c = at(i)
    if (c == "\\") i++
    else if (c == "'") i = squote(i)
    else if (c == "\"") i = skipdq(i)
    else if (c == "$" && at(i + 1) == "(") i = subst(i + 1)
    else if (substr(s, i, 2) == "]]" && index(" \t\n", at(i - 1)) && is_meta(at(i + 2))) return i + 1
  }
  bad = 1
  return n
}

BEGIN {
  while ((getline ln) > 0) s = s (got++ ? "\n" : "") ln
  n = length(s)
  cur = ENVIRON["CD_CWD"]; cur = join(cur)
  depth = 0; list[0] = snap(); pipe[0] = snap()
  hw[0] = 0
  for (i = 1; i <= n && !bad; i++) {
    c = at(i); d = at(i + 1)
    if (c == "\\") {
      if (d != "\n") { add(d); quo = 1 }
      i++
    } else if (c == "'") {
      e = squote(i); add(substr(s, i + 1, e - i - 1)); quo = 1; i = e
    } else if (c == "\"") i = dquote(i)
    else if (c == "$") i = dollar(i, 0)
    else if (c == "`") { opaque(); i = backtick(i) }
    else if (c == " " || c == "\t") end_word()
    else if (c == "#" && !inword) { while (i < n && at(i + 1) != "\n") i++ }
    else if (c == "\n") {
      end_word()
      if (hw[0]) i = bodies(i, hw, hd)
      if (header != "case" && !pat[depth] && !pending) operator(";")
    } else if (c == ";") {
      end_word()
      operator(";")
      if (d == ";" || d == "&") {
        i++
        if (d == ";" && at(i + 1) == "&") i++
        if (ftype[depth] == "case") pat[depth] = 1
      }
    } else if (c == "&" && d != ">") {
      end_word()
      if (d == "&") { operator("&&"); i++ } else operator("&")
    } else if (c == "|") {
      end_word()
      if (pat[depth]) continue
      if (d == "|") { operator("||"); i++ } else { operator("|"); if (d == "&") i++ }
    } else if ((c == "<" || c == ">") && d == "(") {
      opaque(); i = subst(i + 1)
    } else if (c == "<" || c == ">" || c == "&") {
      fd = ""
      if (inword && !quo && w ~ /^[0-9]+$/) { fd = w; w = ""; inword = 0 }
      end_word()
      if (c == "<" && fd + 0 == 0) fed = 1
      if (substr(s, i, 3) == "<<<") { i += 2; redir = 1 }
      else if (substr(s, i, 2) == "<<") i = heredoc(i, hw, hd)
      else {
        if (c == "&") { i++; if (at(i + 1) == ">") i++ }
        else if (d == ">" || d == "&" || (c == ">" && d == "|")) i++
        redir = 1
      }
    } else if (c == "(") {
      if (inword && isasn && at(i - 1) == "=") { unk = 1; i = subst(i); continue }
      end_word()
      if (pat[depth]) continue
      if ((cnt == 1 || (fn && !cnt)) && (e = empty_parens(i))) { if (cnt && word[1] == "cat") catfn = 1; cnt = 0; fn = 1; pending = 1; i = e }
      else if (cnt) bad = 1
      else if ((e = arith(i))) { keep("((", 1, 0); i = e }
      else push("(")
    } else if (c == ")") {
      end_word()
      if (pat[depth]) { cnt = 0; pat[depth] = 0 }
      else pop("(")
    } else if (c == "[" && d == "[" && !inword && !cnt && index(" \t\n", at(i + 2))) {
      keep("[[", 1, 0); i = test_end(i)
    } else if (c == "~" && (!inword || (isasn && at(i - 1) == "="))) {
      if ((d == "/" || is_meta(d)) && ENVIRON["HOME"] != "") add(ENVIRON["HOME"])
      else { add(c); unk = 1 }
    } else if (c == "*" || c == "?" || c == "[") { add(c); unk = 1 }
    else {
      if (c == "=" && !isasn && !quo && !unk && w ~ /^[A-Za-z_][A-Za-z0-9_]*[+]?$/) isasn = 1
      add(c)
    }
  }
  end_word(); run_cmd()
  if (bad || depth) exit
  end_pipe()
  print ((bare || cand) && !catfn ? "bare-cat" : "")
  print cur
}
AWK
}

# Claude Code takes a worktree that a main session's shell stays in for the session's own folder, and only one
# inside the session's working directories keeps the shell.
project=${CLAUDE_PROJECT_DIR:-$cwd}
inside='/.claude/worktrees/?*'
lead_cd_wanted() {
    [[ $cwd != *$inside && ${CLAUDE_PROJECT_DIR:-} != *$inside ]] || return 1
    [[ $cmd == *worktrees* || $cwd == *worktrees* ]]
}

# The notes repo is a working directory of every session, so a `cd` there lasts too.
notes=$(realpath -m -- "${WORKFLOW_NOTES_DIR:-${HOME:-}/repos/notes}" 2>/dev/null) || notes=
in_notes() {
    local at
    [[ -n $notes ]] || return 1
    at=$(realpath -m -- "$1") || return 1
    [[ $at == "$notes" || $at == "$notes"/* ]]
}
notes_cd_wanted() {
    local name=${WORKFLOW_NOTES_DIR:-notes}
    while [[ $name == */ ]]; do name=${name%/}; done
    [[ $cmd == *"${name##*/}"* || $cmd == *"${notes##*/}"* ]] || return 1
    ! in_notes "$cwd" && ! in_notes "$project"
}

lasting_cd() {
    [[ -z $agent_id && $background != true && $cwd == /* ]] || return 1
    ((${#fields[0]} <= 65536)) || return 1
    [[ $cmd =~ (^|[^A-Za-z0-9_-])(cd|pushd)($|[^A-Za-z0-9_-]) ]]
}

bare_cat_wanted() {
    ((${#fields[0]} <= 65536)) || return 1
    [[ $cmd =~ (^|[^A-Za-z0-9_-])cat($|[^A-Za-z0-9_-]) ]]
}

rules=
# Every rule needs one of these words.
if [[ $cmd =~ (^|[^A-Za-z0-9_-])rm($|[^A-Za-z0-9_-]) || $cmd =~ (commit|pgrep|pkill|cargo|nix|workflow-lock) ]]; then
    rules=$(printf '%s' "$cmd" | with_lib scan_rules 2>/dev/null) || rules=
fi
want_cd=0 want_notes=0 want_cat=0
if lasting_cd; then
    if lead_cd_wanted; then want_cd=1; fi
    if notes_cd_wanted; then want_notes=1; fi
fi
if bare_cat_wanted; then want_cat=1; fi
if ((want_cd || want_notes || want_cat)); then
    answer=$(printf '%s' "$cmd" | with_lib follow_cd 2>/dev/null) || answer=
    end=
    [[ $answer != *$'\n'* ]] || end=${answer#*$'\n'}
    if ((want_cat)) && [[ ${answer%%$'\n'*} == bare-cat ]]; then
        rules+=${rules:+$'\n'}bare-cat
    fi
    if ((want_cd)) && [[ $end == *$inside && ($end == "${project%/}"/* || $end == "${cwd%/}"/*) ]]; then
        rules+=${rules:+$'\n'}lead-worktree-cd
    fi
    if ((want_notes)) && [[ -n $end ]] && in_notes "$end"; then
        rules+=${rules:+$'\n'}lead-notes-cd
    fi
fi
[[ -n $rules ]] || exit 0

# shellcheck disable=SC2016
declare -A msg=(
    [pgrep-f]="pkill -f can match and kill the shell that runs it, and a loop that waits on pgrep -f finds itself and never ends; stop a process, or wait on it, by the PID you saved when you started it (kill <pid>), and stop a waiting loop of your own by its task or PID."
    [rm-subst]='rm with $(...) or backticks can delete the wrong thing or hang; write the paths out, or set a variable first and use rm -- "${DIR:?}".'
    [rm-var]='rm with a variable that this command does not set to a literal path can delete the wrong thing; use literal paths or "${DIR:?}".'
    [commit-paths]="commit with explicit paths: git commit -m '…' -- <paths>, never -a."
    [build-no-lock]="builds and tests run through workflow-lock --build <command>, so that a timing run can have the machine to itself."
    [timeout-outside-lock]="a timeout around workflow-lock also counts the wait for the lock; use workflow-lock --build --limit <minutes> <command>, or put the timeout inside: workflow-lock --build timeout <seconds> <command>."
    [bare-cat]="cat without a file waits for input that never comes, which can hang the command for minutes; leave it out."
    [lead-worktree-cd]="a cd that lasts makes Claude Code take the worktree for this session's own folder, tell it not to go back, and workflow-land refuse; write git -C <worktree> ..., or (cd <worktree> && ...) in parentheses."
    [lead-notes-cd]="a cd that lasts moves this session into the notes repo, where its next agent's worktree would be made; workflow-notes commit needs no cd (paths relative to the project's notes folder, or full ones), and anything else can run as (cd <notes folder> && ...) in parentheses."
)

mode_of() {
    local m=deny line
    [[ $1 != commit-paths && $1 != rm-var ]] || m=warn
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
