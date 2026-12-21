# Brief: a Bash PreToolUse hook that warns on risky command patterns and keeps statistics

Role: worker. Branch: `worktree-bash-hook` from `main`. Files it may touch: new files under `workflow/tools/` (the hook, its tests, a stats command), `claude-config/hooks/`, and how the other `workflow-*` commands are packaged (find it: `flake.nix` and `nix/`; `command -v workflow-land` is a nix-store path). Not `claude-config/settings.json` (it has the user's uncommitted edits; the lead registers the hook after landing) and not the rule files.

## Where it stands

Built and used for real (22:55), branch `worktree-bash-hook`: steps 1 to 4 done. Left for the lead: register the
hook (block under Findings) after landing.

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

The output form (checked in the installed 2.1.337 binary, see Findings): a warning is
`{"hookSpecificOutput":{"hookEventName":"PreToolUse","additionalContext":"<text>"}}` with no `permissionDecision`,
so the normal permission flow goes on; a deny is the `permissionDecision: "deny"` form of `spawn-helpers-only.sh`.

1. **The hook**, `workflow/tools/bash-hook.sh` (run as `workflow-bash-hook`), and its test
   `workflow/tools/bash-hook-test.sh`. Bash, shellcheck-clean, written for `writeShellApplication` (which adds
   `set -euo pipefail`), so every failure path must still exit 0 with no deny.
   - Input: the hook JSON on stdin. Fields read with one `jq` call: `.tool_input.command`, `.session_id`,
     `.agent_id`, `.agent_type`, `.cwd`. Missing `jq`, unparsable JSON or no command string: print nothing,
     exit 0, and append one log line with rule `hook-error` and the reason (written with `printf` and minimal
     escaping when `jq` is missing). Only the first 64 KiB of the command is scanned.
   - **The scanner**, a gawk program run with `LC_ALL=C` (byte-wise, so long commands stay linear), turns the
     command into a "code view": one output line per top-level simple command (split on unquoted `;`, `&`,
     `&&`, `|`, `||`, newline). In it, the contents of `'…'` and of `"…"` are dropped (the quote characters
     stay, as `''` / `""`), except that inside `"…"` a `$NAME`, `${…}`, `$(…)` (paren-counted) or backtick
     expansion is kept verbatim; `\x` escapes are dropped; heredoc bodies (`<<WORD`, `<<-WORD`, `<<'WORD'`,
     `<<"WORD"`, up to the line that is WORD) are dropped; `# comment` at a word start is dropped; and the
     quoted argument right after `sh -c`, `bash -c` (also `-ec`, `-xc`, `-euc` style bundles ending in `c`)
     is scanned recursively and inlined into the same line, its own separators kept as text (so it does not
     split the outer line). A second output, the "whole view", is all lines joined with ` ; `.
     **Correction 1a** (after review): a `$(…)` inside `"…"` is not kept verbatim but scanned recursively as
     inline code and kept as `$(` + its code view + `)`, and heredocs are recognised in inline code too (at an
     inline newline the pending bodies are skipped). Otherwise the usual commit form `git commit -m "$(cat
     <<'EOF' … EOF)" -- a` is read with its message as code: with `fix; pkill -f x` in the message it fired
     both `pgrep-f` and `commit-paths` (the `;` cut the args before `--`).
   - **The rules**, ERE tests on the code view lines (each rule fires at most once per command). "Command
     position" (CP) means: line start, or after `(`, `{`, `;`, `&`, `|`, `!`, or after one of the words `sudo`,
     `command`, `exec`, `nice`, `time`, `env`, `do`, `then`, `else`, `xargs` (with any `-x` options), or
     `timeout <dur>`, all followed by spaces.
     - `pgrep-f`: `pgrep` or `pkill` at CP, then any options, one of which is a short bundle containing `f`
       (`-f`, `-af`, `-fx`) or `--full`.
     - `rm-subst`: `rm` at CP (so `git rm` does not count), and its arguments up to the line end contain
       `$(`, a backtick, or any `$` expansion other than `${NAME:?…}` (so `"$DIR"`, `$DIR`, `${DIR}` and
       `${DIR:-x}` all fire; `"${DIR:?}"`, `"${tmp:?}/x"` don't).
     - `commit-paths`: `git` (with any `-C <dir>` / `-c <k=v>`) then `commit` at CP, and either a short
       option bundle containing `a` (`-a`, `-am`), or `--all`, or no ` -- ` token after `commit`.
     - `build-no-lock`: a build word: `cargo [+toolchain] (build|test|nextest|clippy|check)` or
       `nix (build|flake check)`, preceded by start, space or `(`, followed by space, `)` or end; fires when
       the part of the same line before it holds no `workflow-lock`.
     - `timeout-outside-lock`: `timeout` at CP with any options and a duration (`[0-9.]+[smhd]?`), and the
       rest of the line holds a build word or `workflow-lock`.
     - `loop-no-limit`: on the whole view, `while` or `until` at CP, other than `while [IFS=… ]read`, and the
       whole view holds none of `timeout`, `break`, `exit`, `return`, `seq`, `((`, `-lt`, `-le`, `-gt`,
       `-ge`, `SECONDS`.
   - **Messages** (one line each, prefixed `workflow-bash-hook [<id>]:`): pgrep-f "pgrep -f and pkill -f match
     their own shell's command line; stop or wait on a process by the PID you saved."; rm-subst "rm with a
     command substitution or an unchecked variable can delete the wrong thing or hang; use literal paths or
     \"${DIR:?}\"."; commit-paths "commit with explicit paths: git commit -m '…' -- <paths>, never -a.";
     build-no-lock "builds and tests run through workflow-lock --build <command>."; timeout-outside-lock "use
     workflow-lock --build --limit <minutes> <command> rather than timeout around a build or test.";
     loop-no-limit "this loop has no timeout, counter or break; bound it (timeout N, a counter, a break).".
     A warning adds " (warning only; logged)".
   - **Modes**: `${WORKFLOW_HOOK_MODES:-$HOME/.claude/workflow/hook-modes.toml}`, lines `<id> = "warn"|"deny"`,
     `#` comments; a missing file, unknown id or other value means `warn`. If any matched rule is `deny`, the
     output is the deny form with all matched messages joined by a space as the reason; otherwise the
     additionalContext form with the messages joined by newlines. Nothing is printed when no rule matches.
   - **Log**: `${XDG_STATE_HOME:-$HOME/.local/state}/workflow-hooks/warnings.jsonl` (directory created), one
     line per matched rule: `{"time": UTC "%Y-%m-%dT%H:%M:%SZ", "rule", "mode", "session", "agent_id",
     "agent_type", "cwd", "repo", "command"}`; absent input fields are `null`; `command` is the first 300
     characters; `repo` is the basename of the parent of `git -C <cwd> rev-parse --path-format=absolute
     --git-common-dir` (so a worktree gives the main repo's name), else the basename of cwd. A failed log
     write never changes the output or the exit status.
   - **Test** (style of `land-test.sh`: own `HOME`, `XDG_STATE_HOME`, a temp dir removed on exit, `ok:` /
     `FAILED:` lines). Usage `bash-hook-test.sh <workflow-bash-hook> [<bash-hook.sh>]`. For each rule at least
     three commands that must match and three that must not, including: `git commit -m "fix pgrep -f use" --
     a.sh` (no rule), `rm -rf "${DIR:?}"`, `rm -rf "${tmp:?}/x"` (no rule), `rm -rf "$(cat dir)"`, `rm $f`,
     `git rm $f` (no rule), `workflow-lock --build nix develop -c cargo build` and `workflow-lock --build nix
     develop -c sh -c 'cargo fmt --all --check && cargo clippy'` (no rule), `cd x && cargo build` (fires),
     `nix develop -c sh -c 'cargo test'` (fires), `workflow-tmux -L t new -d` (no rule), `while read -r l; do
     echo "$l"; done < f` and `while IFS= read -r l; do :; done` (no rule), `until [ -e f ]; do sleep 1;
     done` (fires), `timeout 600 bash -c 'until [ -e f ]; do sleep 1; done'` (loop rule silent), `timeout 60
     cargo test` (timeout-outside-lock and build-no-lock both), a heredoc commit `git commit -F - -- a <<'EOF'`
     with `pkill -f` in its body (no pgrep-f), `git commit -am x` and `git commit -m x` (fire), `git commit -m
     x -- a b` (no rule). Also: the log line's fields (with and without agent fields; repo name from a scratch
     repo's worktree), the 300-character cut, `deny` mode output for one rule while another stays warn, empty
     stdin, `not json`, and JSON without a command all exit 0 with no output and a `hook-error` line; and,
     when the source path is given, running it with a PATH that has no `jq` exits 0, prints nothing and logs.
   - Check: `bash workflow/tools/bash-hook-test.sh workflow/tools/bash-hook.sh workflow/tools/bash-hook.sh`
     passes and `shellcheck` on both files is clean (from `nix develop -c`, or `nix shell nixpkgs#shellcheck`).
2. **The stats command**, `workflow/tools/hook-stats.sh` (run as `workflow-hook-stats`), tests added to
   `bash-hook-test.sh` (usage becomes `<workflow-bash-hook> <workflow-hook-stats> [<bash-hook.sh>]`).
   `workflow-hook-stats [--since <time>] [--by rule|repo|agent] [--log <file>]`: reads the log (default as in
   step 1), keeps lines with `time` >= `--since` (any `date -d` input, turned into the same UTC form), and
   prints, per rule (sorted by count, highest first): the count, the count of "repeats" (warnings whose same
   `agent_id`, else same `session`, logged the same rule again later; the "ignored" figure), the mode of its
   last line, and the last example (time, repo, command cut to 120 characters); then a table of counts by the
   `--by` key (default `repo`; `agent` uses `agent_type`, `-` when null) per rule. `hook-error` lines are
   counted on their own line at the end. Unparsable lines are skipped and counted. Exit 2 with usage on bad
   arguments; an absent or empty log prints "no warnings logged" and exits 0.
   - Check: the test feeds a fixed log (with times, two sessions, a repeat, a bad line) and compares exact
     output for the default, `--by agent`, `--by rule` and a `--since` that drops the first lines; passes as
     in step 1.
3. **Packaging**: `nix/claude-workflow.nix` gets `workflow-bash-hook` and `workflow-hook-stats`
   (`writeShellApplication`, same inputs) and runs `bash-hook-test.sh` in `postBuild` with both outputs and
   the source file; the header comment and `nix/home-manager-workflow.nix`'s description list the new
   commands. Check: `workflow-lock --build nix build --no-link -L .#claude-workflow` succeeds and its log shows
   the hook test's `ok:` lines.
4. **Real run** (mine): a scratch settings file registering the built `workflow-bash-hook` as a `PreToolUse`
   `Bash` hook, a throwaway `claude -p --settings <file>` in a scratch dir with its own `XDG_STATE_HOME`,
   asked to run a command that fires a rule (e.g. `git commit -am x` in a scratch repo, and one `pgrep -f`);
   show from the transcript / output that the warning reached the model and that the log line was written.
   Then the deny form once with a scratch modes file. Findings get the run and the exact `hooks` block for
   the lead. Check: both seen; then `workflow-land --check` passes.

Who builds: steps 1 to 3 go to one `coder`, resumed per step (they are code with a written spec); step 4 is
runs and finding causes, so it stays with me.

## Findings

- **The warning form** (22:40): the installed Claude Code 2.1.337 (patched) normalises a `PreToolUse`
  `hookSpecificOutput` to `hookEventName`, `permissionDecision` (only when `deny` or `ask`),
  `permissionDecisionReason` (only then) and `additionalContext` (always passed through); found in
  `.claude-wrapped` of `/nix/store/x631mw787z4gfqdfrvb12c1lizc63zq6-claude-code-patched-2.1.337` near byte
  351734500. So a warning is `additionalContext` with no decision, which leaves the permission flow alone.
  Step 4 confirms it reaches the model.
- **Steps 1 to 3** (coder, 22:46 to 22:53): `2d422d6` hook and test, `5567a98` correction 1a, `91fff6e` stats,
  `21fefe2` packaging. Beyond the spec: `commit-paths` strips `$(…)` groups before cutting at `;&|` (a nested or
  unbalanced `$(…)` in a message can still leave residue); file-level shellcheck directives don't apply under
  `writeShellApplication` (its `set -euo pipefail` comes first), so the SC2016 disable sits above `msg=(`. Stats
  format: `<rule>: <n>, <r> repeated, mode <m>` and a `last:` line per rule, then `by <key>:` rows. The
  package build runs `bash-hook-test.sh` (31 `ok:` lines, including the no-`jq` case).
- **Real run** (22:54, step 4): scratch `--settings` with the built hook, `claude -p --model haiku` in a scratch
  dir with its own `XDG_STATE_HOME`. Asked to run `pgrep -f bh-real-nothing-matches-this ; echo done`: the
  model quoted back `PreToolUse:Bash hook additional context: workflow-bash-hook [pgrep-f]: … (warning only;
  logged)`, the command ran (and returned four PIDs, its own shells, the very fault the rule names), and the
  log got `{"time":"2026-12-21T21:54:45Z","rule":"pgrep-f","mode":"warn","session":"60ef9495-…","agent_id":null,
  "agent_type":null,"cwd":"/tmp/bh-real.WkEd/work","repo":"work","command":"pgrep -f … ; echo done"}`. With
  `WORKFLOW_HOOK_MODES` holding `pgrep-f = "deny"`, the tool result was `is_error: true`, `PreToolUse:Bash hook
  error: workflow-bash-hook [pgrep-f]: …` and the line logged `"mode":"deny"`; `workflow-hook-stats` gave
  `pgrep-f: 2, 0 repeated, mode deny`. A command with no match takes about 11 ms. `agent_id` and `agent_type`
  are field names in the 2.1.337 binary; no subagent run was made, so those fields were seen only in tests.
- **For the lead, after landing** (`claude-config/settings.json`, beside any existing `PreToolUse` entries):
  ```json
  "PreToolUse": [
    { "matcher": "Bash", "hooks": [ { "type": "command", "command": "workflow-bash-hook" } ] }
  ]
  ```
  To switch a rule to deny, add `<id> = "deny"` to `~/.claude/workflow/hook-modes.toml` (the file doesn't
  exist yet; every rule is `warn` without it).
