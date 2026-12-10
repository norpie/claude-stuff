# Brief: tandem lands through `workflow-land` (`land` stage 3)

Role: worker, in tandem (`/home/norpie/repos/Leonida/tandem`), on branch `worktree-land-scripts` in
`/home/norpie/repos/Leonida/tandem/.claude/worktrees/land-scripts`, made from tandem's `main`. Keep the steps, findings
and results in `briefs/LAND.md` on that branch; this file is the assignment and stays as it is.

Files it may touch, all in tandem: `scripts/check` (new), `AGENTS.md`, `LEAD.md` (its Landing section), `briefs/LAND.md`.
Nothing in `/home/norpie/repos/claude`: a fault in `workflow-land` is reported to the lead.

## What has to exist

The plan is `plans/land.md` here (Decisions, Design, stage 3). `workflow-land` is installed; `--help` explains it.

1. **`scripts/check [<commit>]`**: the same contract and shape as this repo's `scripts/check` and ky-legal's
   (`/home/norpie/repos/dc/ky-group/ky-legal/scripts/check`). Its steps are the lint, the native tests and the Wine tests
   from tandem's `AGENTS.md`, for the paths listed there. Look at what else feeds them (`flake.nix` and `nix/` are in the
   workspace above and not in this git repo) and which of them each path can affect; when unsure, run the step. A change
   to `scripts/check` itself runs everything.
2. **The card only for the GPU tests.** The lint takes `workflow-lock --build`. The test steps go through `tools/gpu.sh`,
   one call per suite, so the card is free between them. Compile what can be compiled before taking the card if that
   is simple (`cargo test --no-run` under `--build`); say in the brief what it saved.
3. **The user playing.** Their own play takes the card's lock, so a check waits for it. Find out what happens when the
   card is in use without the lock, and whether `tools/gpu.sh` covers it. Don't have the script stop anything.
4. **It works from a worktree**, where `..` isn't the workspace: find the workspace in a way that works in both places.
   The first build there is a full one unless `tools/seed-target.sh` has run; `AGENTS.md` already asks for that.
5. **The notes**: `AGENTS.md`'s commands name `workflow-land --check` (before reporting) and `workflow-land <branch>` (the
   lead, from the main checkout). `LEAD.md`'s Landing section drops the `land-<item>` branch and its chore: the command
   runs the suites, and **the lead writes the follow-up notes on `main` after the landing**, which no check has to
   repeat for. Say there that a landing may wait for the card, so it runs in the background.

## Checks

- The steps it picks for a few past commits' file lists, with stand-ins for `workflow-lock` and `tools/gpu.sh`.
- shellcheck (`nix run nixpkgs#shellcheck -- scripts/check`).
- For real: `workflow-land --check` in the worktree, with everything committed. It runs all steps, both GPU suites
  included. Before it, check that the user isn't playing (`ps -eo comm | grep -E 'wineserver|tandem|victory'`); if they are,
  report that instead. Afterwards look at `sudo dmesg -T` for a ring timeout since the start, and report one.
- Don't land the branch: the lead does, as the stage's real landing.

## Limits

Tandem's own rules hold (its `AGENTS.md`): no title runs for this, no reboots, no edits to `~/repos/nix`, game data never
in git, no `cargo fmt`. Don't touch its `main` or its other worktrees. Stop processes only by a PID you started: on 12-10
a worker that matched by name stopped the user's queue runner there.
