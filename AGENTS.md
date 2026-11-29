# claude: working notes for agents

This repo holds a personal Claude Code setup (`workflow/` is the lead-and-workers template this file came
from) and a Rust workspace whose crates go under `crates/`. What the workspace is for hasn't been decided yet;
`STATUS.md` says when it is.

Read first, in this order: `STATUS.md` (where things stand), the current milestone's file in `plans/` (its
stages and log), and `docs/code.md` (where things are in the code). `README.md` is the design. Briefs and the
findings written into them are in `briefs/`: open ones there, finished ones in `briefs/done/`.

## Plans and status

- `plans/PLAN.md` is the overall plan: the milestones in order, each with its exit and what was done. Each
  milestone with stages has `plans/MILESTONE<n>.md`: its stages, the user's decisions, and a log with times.
  A new milestone gets its file there.
- `STATUS.md` is for the user to see at a glance: every milestone and stage as a checkbox, the current stage's
  items as checkboxes under it, what the lead and the workers are on, and what waits on the user. Update it
  after each stage and whenever an item is finished, added or parked, in the same commit as the work when
  there is one. Keep it to state, not findings: those go in the milestone's log.
- Each stage starts from what the code and its tests do now, not from the notes alone: notes drift.
- **When the user is away**, the lead doesn't wait on a decision only they can make: it notes the question in
  `STATUS.md`, keeps the default the plan names, and goes on with work that doesn't depend on it.
- **Estimates**: none beyond "the next few hours", and only for work in the current session, backed by how it
  has gone so far. Asked for more, say what is left and what it depends on.

## Commands

| What | Command |
| --- | --- |
| Lint (before every commit) | `nix develop -c sh -c 'cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings'` |
| Tests | `nix develop -c cargo nextest run --workspace` |
| Build | `nix develop -c cargo build --workspace` |
| Run | `nix develop -c cargo run -p <crate>` |

The toolchain comes from `flake.nix` and `rust-toolchain.toml`. Run cargo through `nix develop -c` (or a shell
with `.envrc` loaded by direnv), since the system cargo may be a different version. The lint and tests fail
with "the workspace has no members" until the first crate exists under `crates/`.

From a worktree under `.claude/worktrees/`, relative paths that leave the repo don't reach what they do from
the main checkout: write them in full (`/home/norpie/repos/claude/...`). Each worktree builds into its own
`target/`; the first build there is a full one (the disk is ext4, so a reflinked copy of `target/` isn't
possible).

The tests pass with no failures; any failure is real. There are no known skips.

## Rules

- **Commits**: commit finished work without being asked, with explicit paths (`git commit -- <paths>`), no
  attribution lines, never pushed. Never a bare `git stash`.
- **Never let a deletion depend on a possibly empty variable**: delete literal paths, or write `"${DIR:?}"`.
- **Matching processes**: `pgrep -f` and `pkill -f` match their own shell's command line when the pattern is in
  it, and `pkill -f` can kill the agent's own shell that way. Stop a process by its PID.
- **Writing**: plain language, sparse comments (only constraints and reasons the code can't show), times from
  `date +%H:%M`.
- **Rust**: crates live in `crates/<name>`, take `edition.workspace = true` and `[lints] workspace = true`,
  and get shared dependency versions from `[workspace.dependencies]` in the root `Cargo.toml`.

## Working in parallel

One session is the lead: it talks to the user, owns `main` and the shared notes (`STATUS.md`, `plans/`,
`docs/code.md`), and merges. Other sessions and subagents are workers.

- **Workers and chores work in worktrees** under `.claude/worktrees/<name>`, on branch `worktree-<name>` from
  `main`. Don't share one `target/` between checkouts.
- **A task is one deliverable** with the files it may touch named. Two workers never edit the same file; when
  they must, the lead sequences them. While agents run, the lead looks every 20 minutes or so, without
  interrupting them, at the files each worktree has changed (`git -C <worktree> diff --name-only main...HEAD`,
  plus `diff --name-only HEAD` for uncommitted work), so two never drift onto the same file.
- **Workers write findings into their brief file** or the commit messages, and report back briefly: what
  changed, the commits, the tests run and their results, and what is still open. The lead updates the shared
  notes.
- **Read-only analysis** (logs, large files, dependency source) goes to `triage` with exact questions, so the
  lead's context keeps room for the work in hand.
- **Merging**: workers commit on their branch, and the lead reviews, merges into `main` and runs the tests there.
- **Nothing reaches `main` without the lint and the full tests**, the lead's own commits included: nobody
  reviews those.
- Once a branch is merged and the tests pass on `main`, the lead removes its worktree and branch
  (`git worktree remove .claude/worktrees/<name>`, then `git branch -d worktree-<name>`, which refuses a branch
  not in `main`). A worktree still locked by a running agent is left until that agent ends.

## Delegating, and to which model

The lead delegates without being asked each time; this section is the standing permission. The roles are
defined in `.claude/agents/` with their model, effort and isolation, so spawning one by name gets them right.

| Work | Role |
| --- | --- |
| Reading and counting: log triage against exact questions, searching large files, looking things up in dependency source | `triage` (read-only, cheap model) |
| Well-specified changes: a test to a written spec, a mechanical change across files, notes from a finished investigation, a diff review against a checklist | `chore` |
| A planned stage: implementation with its tests in a worktree | `worker` |
| Something that isn't going well (below), or a design question with no clear answer | `investigator`; `investigator-fallback` once the investigator's model has run out of usage |

Hand a problem to the `investigator` when it is stuck. The signs:
- two hypotheses for the same fault have been ruled out;
- a fix didn't hold in the next run;
- three runs in a row brought no new information;
- the lead has had to take back a claim.

These apply to the lead's own work as much as to a worker's. When the lead sees one in its own work, it writes
the brief then instead of trying one more run or fix. A worker that sees them stops, writes the investigator's
brief into its brief file and reports; it doesn't start agents itself.

A brief is a file in `briefs/` (`briefs/TEMPLATE.md`): the symptom, the evidence with paths, what was ruled out
and how, and what a good answer looks like. Its result comes back as a write-up in the same file and commits
on its branch, which the lead checks before acting on. Once the work is finished and merged, the lead moves it
to `briefs/done/` with `git mv` and fixes the paths that point to it. A parked brief stays in `briefs/`.

Keep it small: one or two workers beside the lead. Work that needs frequent back-and-forth with the user, or
that the lead already has in context, stays with the lead.
