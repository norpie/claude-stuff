# Brief: `workflow-checkin` reads the recorded fields (`land` stage 1)

Role: chore. Branch: your worktree's, from `main`. Files it may touch: `workflow/tools/checkin.sh`, a test script beside it,
`nix/claude-workflow.nix` (to run the test in the build), `workflow/README.md` (only if it describes this) and this brief.

## Where it stands

Done: `checkin.sh` uses the `agent_busy` jq program; `checkin-test.sh` (8 cases) runs in the nix build. Build passed.

## The symptom

`workflow-checkin` finds an agent's unfinished background work by matching text in its transcript. It is wrong in two cases:
- The agent printed another session's transcript, and the quoted text counts as its own work: agent-a7e7b7a06795d3bd4 is
  listed as waiting on bfuy02m5f and bnymzk0b0, which it never ran.
- A Monitor that reached its timeout gets no notification with a final status, so it counts as running for ever.

`agent_busy` in `workflow/tools/land.sh` reads the fields Claude Code records instead and handles both. The findings
behind it are in `briefs/done/land-s1.md`.

## What a good answer looks like

- `checkin.sh` decides what is pending as `agent_busy` does. Its wording, limits (20 and 45 minutes) and everything else it
  prints stay the same. Copy the jq program rather than sharing a file: each script is packaged by itself.
- A test script against stand-in transcripts in a temporary directory with its own `HOME`, run by the nix build as
  `land-test.sh` is: an agent waiting on real work past 45 minutes is reported; one that has ended, one that stopped its
  own task, one whose Monitor expired and one that only quoted another transcript are not; one working with no write
  for 20 minutes is reported.
- `checkin.sh` before and after, run read-only in this repo: only the line on agent-a7e7b7a06795d3bd4 goes.
- `nix build --no-link .#claude-workflow` passes through `workflow-lock --build`. Then, with everything committed, the
  package's own `workflow-land --check` passes in your worktree:
  `"$(workflow-lock --build nix build --no-link --print-out-paths .#claude-workflow)/bin/workflow-land" --check`
- Don't land the branch, install or deploy. Stop processes only by a PID you started.

## Findings

- Before: `agent: worker "Running work, crons, context maximum" (agent-a7e7b7a06795d3bd4) has waited on its own background work (bfuy02m5f bnymzk0b0) for 941 min`, then the housekeeping line. After: only the housekeeping line.
- `checkin-test.sh` passes on the new script; on the old one it fails its first case.
- `nix build --no-link .#claude-workflow` through `workflow-lock --build` passed (shellcheck and both test scripts included).
