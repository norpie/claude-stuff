# Brief: `workflow-slots`, a machine-wide count of worker slots (`orchestrator` stage 1)

Role: worker. Branch: `worktree-slots` from `main`. Files it may touch: `workflow/tools/slots.sh`,
`workflow/tools/slots-test.sh` (new), `workflow/tools/checkin.sh` and `checkin-test.sh` (only the slots line),
`nix/claude-workflow.nix` and `nix/home-manager-workflow.nix` (packaging, like `workflow-hook-stats`),
`plans/orchestrator.md` (one log line). Not `workflow/RULES.md` or `workflow/LEAD.md`: the lead edits those after.

## Where it stands

14:04 Steps written; the worktree is `.claude/worktrees/agent-a3bc7415cbee73b04` (the harness made it), its
branch renamed to `worktree-slots`.

## What has to exist

Read `plans/orchestrator.md` first, then `workflow/tools/lock.sh` (holder records, dead holders, the runtime
directory) and `workflow/tools/hook-stats.sh` (how a small tool is packaged and tested).

`workflow-slots` lets leads in different repos share a cap on how many workers run at once:

1. **Commands.**
   - `workflow-slots take N [--wait]`: record N slots for the caller. Without `--wait`, take what is free and
     print how many it got (0 is a normal answer, exit 0); with it, wait up to a few minutes for them.
   - `workflow-slots release [N]`: give back N, or all of the caller's.
   - `workflow-slots status [--json]`: the cap, how many are taken, and each holder (repo, session, count, since).
2. **Holders** are recorded per repo and per lead session (the lead's `CLAUDE_CODE_SESSION_ID` when set, else
   its PID). A holder whose session is gone is dropped the next time anything reads the table, the way
   `lock.sh` drops dead lock holders. Say in Findings how you tell a session is gone.
3. **The cap** is read from `~/.claude/workflow/slots.toml` (`cap = N`), and defaults to 8 when the file is
   missing. An optional `--cap-from-usage` is out of scope for this stage: note in Findings what reading
   `usage_now`'s `more_agents_fit` would take (the daemon's MCP or a CLI it already has).
4. **Warn mode.** `take` over the cap still records nothing and prints how many it got, so a lead that ignores
   the answer isn't blocked; nothing here refuses work. It writes one JSON line per over-cap request to
   `${XDG_STATE_HOME:-~/.local/state}/workflow-hooks/slots.jsonl` (time, repo, session, asked, got).
5. **`workflow-checkin`** prints one line when the lead's repo holds slots and none of its agents run, and one
   when the machine is at the cap. Silent otherwise, like the rest of its output.
6. **Packaging**: in `nix/claude-workflow.nix` and `nix/home-manager-workflow.nix`, the way `workflow-hook-stats`
   is, with its test run by the package build.
7. **Tests** in `slots-test.sh`, against a runtime directory and a settings file of its own, never the real
   ones: take and release, taking over the cap, `--wait` ending when another holder releases, a dead holder
   dropped, two repos, `status --json`, a missing or bad settings file.
8. Used once for real before it reaches `main` (RULES.md, "a script the workflow runs"): two real `claude -p`
   or shell sessions in different directories taking slots against a throwaway cap, with the run in Findings.
9. `workflow-land --check` before reporting.

## Not in scope

The ready signal and the priority table (stage 2), the orchestrator's rules and launcher, any change to
`RULES.md` or `LEAD.md`, reading the daemon's advice.

## Steps

Design, shared by the steps:

- **Table**: `${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/workflow-slots/`, one file per holder,
  `<key>.holder`, where `<key>` is the sha256 (first 16 hex) of `<repo>\n<session>`. Lines: owner pid, its
  start ticks (field 22 of `/proc/<pid>/stat`, read as `start_ticks` in `lock.sh`), repo (the main checkout's
  full path, from `git rev-parse --path-format=absolute --git-common-dir` without `/.git`; `$PWD` outside git),
  session, count, since (`date -u +%FT%TZ` of the first take). Written to a dot-temp file and `mv`ed. Every
  read-modify-write holds `flock` on `table.lock` in that directory (the read-only `status` too, since it drops
  dead holders).
- **Who the caller is**: session is `$CLAUDE_CODE_SESSION_ID`, else `pid-<owner>`. The owner pid is
  `$CLAUDE_PID` (the Claude Code process, which a subagent's shell has too) when it names a live process, else
  `$PPID` (the shell that ran the command). A holder is **gone** when its owner pid no longer has the recorded
  start ticks; it is deleted on any read. A take from a holder whose owner changed (a resumed session in a new
  process) rewrites the owner.
- **Cap**: `${WORKFLOW_SLOTS_SETTINGS:-$HOME/.claude/workflow/slots.toml}`, the line `cap = N` (N 0 to 999,
  spaces optional, `#` comments ignored). Missing file: 8, silently. File present but no valid `cap` line:
  8, with `workflow-slots: <file> has no valid "cap = N"; using 8` on stderr.
- **Warn log**: `${XDG_STATE_HOME:-$HOME/.local/state}/workflow-hooks/slots.jsonl`, one line
  `{"time","repo","session","asked","got"}` per take that got fewer than asked (time `date -u +%FT%TZ`).

1. **`workflow/tools/slots.sh`** (new). Commands, all exit 0 on success and 2 with a usage line on bad input:
   - `take N [--wait]` (N 1 to 999): adds `min(N, free)` to the caller's count (no file when that is 0)
     and prints that number alone on stdout. With `--wait`, polls once a second, until N are free or
     `${WORKFLOW_SLOTS_WAIT_SECONDS:-300}` seconds pass, then takes what is free (the lock is not held while
     sleeping); prints `workflow-slots: waiting for N slots (F free)` on stderr once when it starts waiting.
     A short take logs the warn line.
   - `release [N]`: lowers the caller's count by N (all when no N), deleting the file at 0; prints what the
     caller still holds.
   - `status [--json]`: text: `cap C, taken T, free F` then one line per holder
     `  <repo basename>, session <s>, <n> since <since> (pid <p>)`; JSON:
     `{"cap":C,"taken":T,"free":F,"holders":[{"repo","session","count","since","pid"}]}` sorted by since.
     Free is never below 0 (a lowered cap can leave taken above it).
   - `--help`. Shellcheck-clean, `set -euo pipefail`, the style of `lock.sh`.
   Check: `shellcheck workflow/tools/slots.sh`; a hand run of take/status/release with a temp
   `XDG_RUNTIME_DIR` and `WORKFLOW_SLOTS_SETTINGS`.
2. **`workflow/tools/slots-test.sh`** (new), `slots-test.sh <workflow-slots>`, the style of `lock-test.sh`:
   a temp dir for `XDG_RUNTIME_DIR`, `XDG_STATE_HOME`, `HOME` and `WORKFLOW_SLOTS_SETTINGS`; owners are
   `sleep` processes started per case, the command run as `CLAUDE_PID=<sleep pid>` (and a session id) so the
   owner is controlled, `CLAUDE_CODE_SESSION_ID` unset for the pid fallback case. Cases: take and release
   (counts, status), take over the cap (gets the rest, then 0, logs one JSON line each with asked/got),
   `--wait` ending when another holder releases (`WORKFLOW_SLOTS_WAIT_SECONDS=20`, release after ~2 s, the take
   gets all), `--wait` timing out (`=2`, gets what was free), a dead holder dropped (kill its sleep, status no
   longer lists it and its slots are free), two repos (two scratch git repos, separate holders, `status --json`
   lists both with the right repo), `status --json` parsed by jq, missing settings (cap 8, no stderr), bad
   settings (cap 8, warning), `cap = 3` respected, bad arguments exit 2. Every sleep it starts is killed by PID
   in an EXIT trap. Check: `bash workflow/tools/slots-test.sh workflow/tools/slots.sh` passes; shellcheck clean.
3. **Packaging**: `nix/claude-workflow.nix` gets `workflow-slots` (a `let` binding, so `workflow-checkin`
   can have it in its `runtimeInputs`), the header comment's list, and
   `${lib.getExe bash} ${../workflow/tools/slots-test.sh} $out/bin/workflow-slots` in `postBuild`;
   `nix/home-manager-workflow.nix`'s enable description lists it. Check:
   `workflow-lock --build nix build --no-link -L .#claude-workflow` passes with the slots test in its log.
4. **`workflow-checkin`**: after the agents loop, one `slots:` line each, only when it applies:
   `slots: <repo basename> holds N slots and none of its agents run; release them with workflow-slots release`
   when holders whose repo is this main checkout hold N > 0 and the agents loop found none working or waiting
   on its own background work (set a flag in those two branches, whether or not they were reported); and
   `slots: the machine is at its cap (T of C taken)` when free is 0 and C > 0. Calls `workflow-slots status
   --json` only if `command -v workflow-slots` finds it; any failure of it is silent. `checkin-test.sh` gets
   cases for both lines and for silence (holds with an agent working; under the cap), using
   `WORKFLOW_SLOTS_SETTINGS` and its own `XDG_RUNTIME_DIR`. Check: the package build of step 3 passes.
5. **Real use** (me): two shells in different scratch repos, against a throwaway cap of 3 in a temp settings
   file and a temp `XDG_RUNTIME_DIR`: take 2 each (second gets 1), `--wait` in one ended by a release in the
   other, kill one shell and see its holder dropped; recorded in Findings. Then the `plans/orchestrator.md` log
   line, lint is not needed (no Rust), `workflow-land --check`.

Who builds: steps 1-4 write code, so a `coder` builds them, resumed step by step; step 5 is runs, so it stays
with me.

## Findings

<Written by the agent as it goes.>
