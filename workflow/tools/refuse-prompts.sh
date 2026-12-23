#!/usr/bin/env bash
# PermissionRequest hook (workflow-refuse-prompts): under bypassPermissions, refuses a call that would still stop at
# a permission prompt nobody can answer, and logs it to $XDG_STATE_HOME/workflow-hooks/warnings.jsonl. Reads the
# hook's JSON on stdin. It never approves a call, and every failure path leaves the prompt as it is.
set -eEuo pipefail
trap 'exit 0' ERR
export LC_ALL=C TZ=UTC

state=${XDG_STATE_HOME:-${HOME:-}/.local/state}/workflow-hooks
log=$state/warnings.jsonl

# Prints three NUL-terminated fields (the hook's output, the log entry without its repo, the cwd), or nothing.
read -r -d '' prog <<'JQ' || true
def word(re): test("(^|[^A-Za-z0-9_-])(" + re + ")($|[^A-Za-z0-9_-])");
def n: if . == null or . == "" then null else tostring end;
# These tools' prompts are their own question to the user.
["AskUserQuestion", "ExitPlanMode", "EnterPlanMode", "ShowOnboardingRolePicker", "OfferChromeSetup",
 "PublishPlugin"] as $asks
| if length != 1 then empty else .[0] end
| .tool_name as $tool
| select(.hook_event_name == "PermissionRequest" and .permission_mode == "bypassPermissions"
         and ($tool | type == "string" and . != "") and ($asks | index([$tool]) | not))
| ((.tool_input.command? | strings) // "") as $cmd
| (if $tool != "Bash" then
     "Go on without it, or reach the goal in a way that needs no approval, and say so in your report."
   elif $cmd | word("rm|rmdir|unlink|shred|-delete") then
     "If the files are yours to delete, send the removal again as a plain command of its own: rm with each path written out in full (rm -f /tmp/x/a.txt), with no sh -c or bash -c, no variable, command substitution or loop, and nothing else in the command. Run the rest separately. The new command goes through the same check. If it is refused too, or you can't name the exact paths, leave the files, go on with the task and say so in your report."
   else
     "Send it again as plain commands, one per call, with literal paths and no sh -c, bash -c or eval. If that is refused too, go on without it and say so in your report."
   end) as $ending
| ({hookSpecificOutput: {hookEventName: "PermissionRequest", decision: {behavior: "deny",
     message: ("workflow-refuse-prompts: Claude Code wanted a person's approval for this call. Nobody is there to give it, so the call was refused and nothing in it ran. " + $ending)}}}
   | tojson),
  ({time: (now | floor | strftime("%Y-%m-%dT%H:%M:%SZ")), rule: "permission-prompt", mode: "deny",
    session: (.session_id | n), agent_id: (.agent_id | n), agent_type: (.agent_type | n), cwd: (.cwd | n),
    repo: null, command: (if $tool == "Bash" then $cmd else $tool end)[0:300]}
   | tojson),
  ((.cwd | strings) // "")
| . + "\u0000"
JQ

fields=()
mapfile -d '' -t fields < <(jq -sj "$prog" 2>/dev/null) || true
((${#fields[@]} == 3)) || exit 0
output=${fields[0]} entry=${fields[1]} cwd=${fields[2]}

log_denial() {
    local repo='' common line
    if [[ -n $cwd ]]; then
        common=$(git -C "$cwd" rev-parse --path-format=absolute --git-common-dir 2>/dev/null) || common=
        if [[ -n $common ]]; then
            repo=$(basename "$(dirname "$common")")
        else
            repo=$(basename "$cwd")
        fi
    fi
    line=$(jq -c --arg repo "$repo" '.repo = (if $repo == "" then null else $repo end)' <<<"$entry") &&
        mkdir -p "$state" && printf '%s\n' "$line" >>"$log"
}
log_denial 2>/dev/null || true

printf '%s\n' "$output"
