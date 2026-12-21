#!/usr/bin/env bash
# workflow-hook-stats: reads the warnings log of workflow-bash-hook and prints, per rule, how often it fired,
# how many of those were repeated by the same agent (or session) later, the mode and the last example, then the
# counts per rule by repo, agent type or rule.
set -euo pipefail

usage() {
    echo "usage: workflow-hook-stats [--since <time>] [--by rule|repo|agent] [--log <file>]" >&2
    exit 2
}

log=${XDG_STATE_HOME:-${HOME:-}/.local/state}/workflow-hooks/warnings.jsonl
since='' by=repo
while (($#)); do
    case $1 in
    --since) (($# >= 2)) || usage; since=$2; shift 2 ;;
    --by) (($# >= 2)) || usage; by=$2; shift 2 ;;
    --log) (($# >= 2)) || usage; log=$2; shift 2 ;;
    *) usage ;;
    esac
done
case $by in rule | repo | agent) ;; *) usage ;; esac
if [[ -n $since ]]; then
    since=$(date -u -d "$since" +%Y-%m-%dT%H:%M:%SZ 2>/dev/null) || usage
fi

if [[ ! -s $log ]]; then
    echo "no warnings logged"
    exit 0
fi

read -r -d '' prog <<'JQ' || true
def ident: .agent_id // .session;
def one: gsub("\n"; " ");
[inputs | select(length > 0) | try (fromjson | if type == "object" then . else {_bad: true} end) catch {_bad: true}] as $all
| ($all | map(select(._bad)) | length) as $bad
| ($all | map(select(._bad | not)) | map(select($since == "" or ((.time // "") >= $since)))) as $ok
| ($ok | map(select(.rule == "hook-error")) | length) as $errs
| ($ok | map(select(.rule != "hook-error"))) as $w
| def key: if $by == "rule" then .rule elif $by == "repo" then (.repo // "-") else (.agent_type // "-") end;
  (if ($w | length) == 0 then
     (if $errs == 0 then "no warnings logged" else empty end)
   else
     ($w | group_by(.rule)
       | map({rule: .[0].rule, n: length, last: .[-1],
              rep: ([.[] | select(ident != null)] | group_by(ident) | map(length - 1) | add // 0)})
       | sort_by([-.n, .rule]) | .[]
       | "\(.rule): \(.n), \(.rep) repeated, mode \(.last.mode // "warn")",
         "  last: \(.last.time) \(.last.repo // "-") \((.last.command // "") | one | .[0:120])"),
     "",
     "by \($by):",
     ($w | group_by(key) | sort_by([-length, (.[0] | key)]) | .[]
       | "  \(.[0] | key): " + (group_by(.rule) | sort_by([-length, .[0].rule])
                               | map("\(.[0].rule)=\(length)") | join(" ")))
   end),
  (if $errs > 0 then "hook-error: \($errs)" else empty end),
  (if $bad > 0 then "unparsable lines skipped: \($bad)" else empty end)
JQ

jq -Rrn --arg since "$since" --arg by "$by" "$prog" <"$log"
