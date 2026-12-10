# Brief: `scripts/check` and `scripts/up` in the other repos (`land` stage 4)

Role: worker. Two workers share this brief; your prompt names your repos. This file is the assignment and stays as it is.
In each repo work on branch `worktree-land-scripts` in `<repo>/.claude/worktrees/land-scripts`, made from its `main`.
The plan is `plans/land.md` here. Nothing in `/home/norpie/repos/claude` changes.

- **Group A**: `/home/norpie/repos/` `tuidom`, `seer`, `xr`, `ky-components`.
- **Group B**: `/home/norpie/repos/dc/ky-group/` `ky-auth`, `ky-notify`, `ky-asset-management`, `ky-bi`,
  `ky-commodity-exchange-new`; `/home/norpie/repos/dc/mods/` `dc-utils`, `dc-utils-extended`.

## What has to exist, per repo

1. **`scripts/check [<commit>]`**: the same contract and shape as ky-legal's and tandem's
   (`/home/norpie/repos/dc/ky-group/ky-legal/scripts/check`, `/home/norpie/repos/Leonida/tandem/scripts/check`): it picks the
   steps by the files changed, each step takes its own lock, `== <step>` before each, and a change to itself runs
   everything. The steps are the lint, tests and builds the repo's `AGENTS.md` asks for before a commit or a landing. When
   unsure whether a file reaches a step, run it. A check on a device (a phone, the glasses) isn't a step: say in
   `AGENTS.md` that it stays by hand.
2. **`scripts/up`**, only where a copy runs that the lead keeps current (a user unit, a server): the shape of ky-bi's
   (`/home/norpie/repos/dc/ky-group/ky-bi/scripts/up`). It builds under the lock, restarts, waits until it answers, and
   refuses a worktree. Keep an existing deploy script for something else (a mod's jar, an app) under its own name.
3. **`AGENTS.md`** (and the repo's `LEAD.md`, if it describes landing): the two `workflow-land` rows and `scripts/up`, worded
   as in ky-legal's, and old landing steps of its own removed.

## Checks

- shellcheck (`nix run nixpkgs#shellcheck -- scripts/<name>`), and with everything committed, `workflow-land --check` in the
  worktree, which runs every step. A worktree may need packages installed or sibling paths; the script does what it needs
  itself, without writing into the main checkout (ky-bi's `AGENTS.md` describes such a case).
- A failure that `main` has too is not yours to fix: report it and leave that repo's branch unlanded.
- **Never run a `scripts/up`**, or stop, start or restart a unit: those copies are the user's, and the lead runs each once.
- A repo with uncommitted work or another worktree in use: leave those alone and name them in the report.
- Don't land the branches. The lead does, one real landing per repo.

Commits: Conventional Commits, subject line only, explicit paths, no attribution lines, never pushed. A commit in a repo is
its own record; findings go in your report, per repo: the commit, the steps with their times and result, what `scripts/up`
will restart, and what is open.
