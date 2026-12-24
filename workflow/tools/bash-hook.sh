#!/usr/bin/env bash
# PreToolUse hook on Bash (workflow-bash-hook): warns, or denies, when a command matches a pattern that breaks a
# workflow rule, and logs each match to $XDG_STATE_HOME/workflow-hooks/warnings.jsonl. Reads the hook's JSON on
# stdin. A rule's mode (warn or deny) comes from $WORKFLOW_HOOK_MODES, default ~/.claude/workflow/hook-modes.toml,
# lines of the form `<id> = "deny"`. Rules warn by default, except bare-cat, lead-worktree-cd and lead-notes-cd,
# which deny unless that file says warn. Every failure path allows the command.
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

# Prints two lines for a command started in $CD_CWD: `bare-cat` if a top-level cat reads the command's own stdin,
# else nothing; then the folder the shell is left in, taking each command to succeed, or nothing when that can't
# be told. Prints nothing at all when the command can't be read to its end. The scanner above drops quoted text
# and nesting, so it can't answer either.
read -r -d '' cdprog <<'AWK' || true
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

rules=$(printf '%s' "$cmd" | gawk "$prog" 2>/dev/null) || rules=
want_cd=0 want_notes=0 want_cat=0
if lasting_cd; then
    if lead_cd_wanted; then want_cd=1; fi
    if notes_cd_wanted; then want_notes=1; fi
fi
if bare_cat_wanted; then want_cat=1; fi
if ((want_cd || want_notes || want_cat)); then
    answer=$(printf '%s' "$cmd" | CD_CWD=$cwd gawk "$cdprog" 2>/dev/null) || answer=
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
    [pgrep-f]="pgrep -f and pkill -f match their own shell's command line; stop or wait on a process by the PID you saved."
    [rm-subst]='rm with a command substitution or an unchecked variable can delete the wrong thing or hang; use literal paths or "${DIR:?}".'
    [commit-paths]="commit with explicit paths: git commit -m '…' -- <paths>, never -a."
    [build-no-lock]="builds and tests run through workflow-lock --build <command>."
    [timeout-outside-lock]="use workflow-lock --build --limit <minutes> <command> rather than timeout around a build or test."
    [loop-no-limit]="this loop has no timeout, counter or break; bound it (timeout N, a counter, a break)."
    [bare-cat]="cat without a file waits for input that never comes, which can hang the command for minutes; leave it out."
    [lead-worktree-cd]="a cd that lasts makes Claude Code take the worktree for this session's own folder, tell it not to go back, and workflow-land refuse; write git -C <worktree> ..., or (cd <worktree> && ...) in parentheses."
    [lead-notes-cd]="a cd that lasts moves this session into the notes repo, where its next agent's worktree would be made; workflow-notes commit needs no cd (paths relative to the project's notes folder, or full ones), and anything else can run as (cd <notes folder> && ...) in parentheses."
)

mode_of() {
    local m=warn line
    [[ $1 != bare-cat && $1 != lead-worktree-cd && $1 != lead-notes-cd ]] || m=deny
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
