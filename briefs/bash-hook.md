# Brief: a Bash PreToolUse hook that warns on risky command patterns and keeps statistics

Role: worker. Branch: `worktree-bash-hook` from `main`. Files it may touch: new files under `workflow/tools/` (the hook, its tests, a stats command), `claude-config/hooks/`, and how the other `workflow-*` commands are packaged (find it: `flake.nix` and `nix/`; `command -v workflow-land` is a nix-store path). Not `claude-config/settings.json` (it has the user's uncommitted edits; the lead registers the hook after landing) and not the rule files.

## Where it stands

Not started (2026-12-21 22:45).

## The symptom

The 12-15 to 12-21 reflection across seven repos found rules that agents break repeatedly and that a program can check from the command line. A `PreToolUse` hook on `Bash` can see each command before it runs. `claude-config/hooks/spawn-helpers-only.sh` is the existing example (it denies with a reason through `hookSpecificOutput`). The user's decision: **warn first, and keep statistics here** before any pattern is switched to deny.

| Id | Pattern in the command | Incident |
| --- | --- | --- |
| `pgrep-f` | `pgrep -f` or `pkill -f` | claude 12-05: two `pkill -f` ended the caller's own wait loops; inference 12-15 to 12-20: two workers' `pgrep -f` wait loops matched themselves |
| `rm-subst` | `rm` (any flags) whose argument contains `$(` or a backtick, or an unbraced or unchecked variable (`"$DIR"` but not `"${DIR:?}"`) | image-editor 12-19: `rm "$(…)"` hung agents 40 min; hearth 12-17: `kill $(cat pid); rm -rf "$(cat dir)"` hung three coders 4 to 22 min |
| `commit-paths` | `git commit` with `-a`, `-am`, or no ` -- <paths>` | the Commits rule |
| `build-no-lock` | `cargo build`, `cargo test`, `cargo nextest`, `cargo clippy`, `nix build`, `nix develop -c cargo …` not behind `workflow-lock` | image-editor 12-19: three landings failed under unlocked load; RULES.md "Builds and tests run through `workflow-lock --build`" |
| `timeout-outside-lock` | `timeout N` wrapping a build or test command instead of `workflow-lock --build --limit N` | constellation 12-16: 93 command lines |
| `loop-no-limit` | an `until` or `while` loop that has no `timeout`, counter or `break` | coexist 12-20: a grep that never matched held a lock 26 min; media 12-18: a poll loop that could never succeed ran 45 min |

Patterns are tried on the command string; keep each one as tight as it can be so a false positive is rare, and give each a test with commands that must match and commands that must not (a `git commit -m "… pgrep -f …"` message, `rm -rf "${DIR:?}"`, `cargo build` behind `workflow-lock --build`, `workflow-tmux`, a `while read` loop over a file).

## What a good answer looks like

- `workflow/tools/bash-hook.sh`, installed as `workflow-bash-hook` the way the other tools are. It reads the hook's JSON on stdin and never blocks in warn mode: it exits 0 and puts a short warning (the rule, what to do instead, one line) in the output's additional context, and appends one JSON line to `${XDG_STATE_HOME:-~/.local/state}/workflow-hooks/warnings.jsonl`: time (UTC), rule id, session id, agent id and type if the input has them, cwd, repo name, the command cut to 300 characters, and the mode. A mode per rule, `warn` or `deny`, from `~/.claude/workflow/hook-modes.toml` (or the same dir's file; default `warn` for all), so switching a pattern to deny is a one-line change; in `deny` mode it returns the `permissionDecision: deny` form like `spawn-helpers-only.sh`. A parse failure or a missing `jq` allows the command and logs once, never blocks.
- `workflow-hook-stats [--since <time>] [--by rule|repo|agent]`: counts per rule and repo from the log, the last example of each, and how many warnings were followed by the same session running the pattern again (a rough "ignored" figure). The lead reads this to decide which rules switch to deny.
- Tests (`workflow/tools/bash-hook-test.sh`, in the style of `land-test.sh`): each rule matches and does not match as above; the log line's fields; `deny` mode output; broken input allows.
- Check what the installed Claude Code version accepts for a `PreToolUse` warning (additional context on an allowed call) before writing it, from its docs or the existing hook, and say which form you used in Findings.
- Used once for real before it reaches `main`: register it in a scratch settings file for a throwaway `claude -p` run (or a test session; see `workflow-tmux` for test tmux) and show a warning arriving and the log line written. Put the run in Findings. The lead registers it in `claude-config/settings.json` after landing: list the exact `hooks` block to add (matcher `Bash`, command `workflow-bash-hook`).
- `workflow-land --check` passes before the report.

## Not in scope

Registering the hook in `settings.json`, editing the rule files, the spawn gate, `workflow-land` and `workflow-checkin` changes (other briefs).

## Steps

<The worker writes these before any code.>

## Findings

<The worker fills this in.>
