# Brief: `workflow-lead start`, the orchestrator's launcher (`orchestrator` stage 4)

Role: worker. Branch: `worktree-orchestrator-lead`, rebased onto `worktree-notes-layout` (55a67f2, which lands first: it changes the same nix and ORCHESTRATOR.md files). Files it may touch: `workflow/tools/lead.sh` and
`workflow/tools/lead-test.sh` (new), `nix/claude-workflow.nix`, `nix/home-manager-workflow.nix`,
`workflow/ORCHESTRATOR.md`, `claude-config/agents/orchestrator.md` (only if it names the launcher), this brief.
The lead does `plans/orchestrator.md`, `STATUS.md` and `docs/code.md`.

## Where it stands

Not started (14:01). Build steps 1-5 of "Smallest stage 4" in `briefs/orchestrator-launcher.md` (Findings, section 5),
with the user's choices below.

## The user's choices (12-23, taken as the defaults)

1. A script over plain tmux, no hub change.
2. An unattended lead runs with permissions bypassed (`--dangerously-skip-permissions`, written out in the line).
3. An agreed table is the go only for work a repo has already approved. The table's `State:` line now reads
   `AGREED` (`~/.claude/orchestrator/table.md:3`); the script refuses while it starts with `State: DRAFT`.
4. The user closes finished leads; no `close` subcommand.

## Steps

1. `lead.sh`: the checks and the start as section 5, steps 1 and 2 describe. Never retry. `--dry-run` prints the
   checks and the line it would type, starting nothing.
2. `lead-test.sh`: each refusal and one start, with a fake `claude` on `PATH` and a `workflow-tmux -L` socket
   ended by `kill-server`. It runs in the nix build like `slots-test.sh`.
3. Packaging and the command list (section 5, step 4).
4. `ORCHESTRATOR.md`'s "A lead's life" (section 5, step 5).
5. Live use before landing (`RULES.md`: a script the workflow runs is used once for real): `--dry-run` against
   three real repos (this one, which must refuse because the lead runs here, and two others), then one real start
   in a scratch git repo you create under `/tmp/orchestrator-lead/`, trusted only for the run, with the prompt
   "Reply with the word ready and stop." Use a separate tmux socket (`workflow-tmux -L`), so the user's tmux is
   untouched; the script needs a way to name the socket for that (an env var or flag). Check the session appears
   in `claude agents --json`, then end it yourself and remove the scratch repo and its `~/.claude.json` trust entry
   (only that key). Don't start a session in any of the user's real repos.

Commit, run `workflow-land --check`, then report.

## Findings
