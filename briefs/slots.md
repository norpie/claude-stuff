# Brief: `workflow-slots`, a machine-wide count of worker slots (`orchestrator` stage 1)

Role: worker. Branch: `worktree-slots` from `main`. Files it may touch: `workflow/tools/slots.sh`,
`workflow/tools/slots-test.sh` (new), `workflow/tools/checkin.sh` and `checkin-test.sh` (only the slots line),
`nix/claude-workflow.nix` and `nix/home-manager-workflow.nix` (packaging, like `workflow-hook-stats`),
`plans/orchestrator.md` (one log line). Not `workflow/RULES.md` or `workflow/LEAD.md`: the lead edits those after.

## Where it stands

Not started.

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

<Written by the worker before any code.>

## Findings

<Written by the agent as it goes.>
