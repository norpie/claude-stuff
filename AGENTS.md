# claude: working notes for agents

This repo holds a personal Claude Code setup (`workflow/` is the lead-and-workers template this file came
from) and a Rust workspace in `crates/`: `claude-usage` (a daemon that records Claude plan usage and predicts
when each limit runs out, with a waybar module and an MCP server) and `claude-notify` (notifications and
questions to the user's phone through ntfy). Both are packaged with nix.

Read first, in this order: `STATUS.md` (where things stand), the active milestones' files in `plans/` (their
stages and log), and `docs/code.md` (where things are in the code). `README.md` is the design. Briefs and the
findings written into them are in `briefs/`: open ones there, finished ones in `briefs/done/`. **The lead** (the
session that talks to the user) also reads `LEAD.md`.

## Plans and status

- `plans/PLAN.md` lists the milestones. Each has a short id (one lowercase word, used in its file name, brief
  names and commit messages), a name, what it is for, its exit, its state (draft, active, closed or parked),
  and two lists of other milestones' ids:
  - **Needs**: these must reach a point before this one starts. The point is their exit unless the entry names
    another, as in `world (exit met but for the user's look by eye)`.
  - **Optional**: better done before this one, but they don't hold it back. Start it anyway when agents are
    free and nothing else is ready, or when it helps an active milestone, as speed work does when the world is
    too slow to test.

  Several milestones can be active at once. The file lists them in no particular order.
- A milestone with stages has `plans/<id>.md` (from `plans/TEMPLATE.md`): where it starts, the user's
  decisions, its stages with their items as checkboxes, what it left open, and a log with times. Findings and
  figures go in the log.
- **Closing a milestone**: its exit is met, or the user calls it done. It needn't wait for every item: each
  one still open is listed under "Left open" with the milestone or brief it moved to, or marked parked.
  PLAN.md's entry gets a Done line saying what was built and what it showed.
- Each stage starts from what the code and its tests do now, not from the notes alone: notes drift.
- `STATUS.md` is what the user reads on coming back, after a night's work for instance, and fits on one screen
  (about 40 lines). It has six sections, one line per entry, each pointing to the brief or log for detail:
  - **Finished**: what landed recently.
  - **In progress**: what the lead and each worker are on, with the brief and the start time.
  - **Problems**: what went wrong recently: failures, regressions, hangs, work reverted or parked.
  - **Next**: what starts after the work in progress.
  - **Waiting on you**: decisions only the user can make, each with the default that holds meanwhile.
  - **Milestones**: one line each: its state, its current stage or what it waits on.

  The lead updates it whenever one of these changes, in the same commit as the work when there is one.
  Figures, findings and stage items stay in the milestone's file and the briefs. Entries under Finished and
  Problems stay until the user has gone over them with the lead, usually when setting the next goals; then the
  lead removes them. If it grows past a screen before that, merge entries rather than add lines.
- **When the user is away**, the lead doesn't wait on a decision only they can make: it adds the question to
  `STATUS.md`'s Waiting on you, keeps the default the plan names, and goes on with work that doesn't depend on
  it.
- **Before asking the user to look at or try something**, build it in the main checkout and check the build's
  time against the landing, so they don't try a build older than the fix.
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
with `.envrc` loaded by direnv), since the system cargo may be a different version.

The lint and tests are for changes to Rust code and its build files (`crates/`, `Cargo.toml`, `Cargo.lock`,
`flake.nix`, `rust-toolchain.toml`). A change that touches none of these (notes, agent definitions, scripts,
config) skips them.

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
  it, and `pkill -f` can kill the agent's own shell that way. Stop a process by its PID, and never wait on one
  with `pgrep -f`: the loop finds itself and never ends.
- **Leave nothing running**: before the final report, stop every background task you started (TaskStop) and
  every process you started with `&` (by the PID you saved when starting it). Name in the report anything left
  running on purpose.
- **No retry loops**: don't wrap a command in a loop that retries it on failure. A failure stops and gets
  read; a download or build that failed once fails the same way the next hundred times.
- **Writing**: plain language, sparse comments (only constraints and reasons the code can't show), times from
  `date +%H:%M`.
- **Rust**: crates live in `crates/<name>`, take `edition.workspace = true` and `[lints] workspace = true`,
  and get shared dependency versions from `[workspace.dependencies]` in the root `Cargo.toml`.

## Shared resources

- **The test phone** (a Note20, on adb by USB or Wi-Fi) goes through `flock /tmp/note20.lock`, so agents queue
  instead of colliding. Pick it with `ANDROID_SERIAL`. Every app change is checked on it before it lands.
- **The user's own phone** (an S24, on adb over Wi-Fi at `192.168.1.115` when reachable) is never used for
  tests. Only the lead installs on it: the APK built from `main` once a batch has landed and passed on the
  Note20, nothing else (no pairing with test hubs, no screenshots, no uninstall). If it can't be reached, the
  install goes under Waiting on you.
- **Give the lock back between checks.** Take it for one check and release it while waiting on a timer or
  reading results; a hold of more than about 10 minutes is agreed with the lead first. On 12-04 one worker held
  the phone through back-to-back timed checks for half an hour while two others waited with built APKs.

## Working in parallel

One session is the lead: it talks to the user, owns `main` and the shared notes (`STATUS.md`, `plans/`,
`docs/code.md`), and lands branches. Other sessions and subagents are workers. **The lead reads `LEAD.md`** before
starting work: check-ins, merging, delegating, how many agents, the user. Workers don't need it.

- **Workers, coders and chores work in worktrees** under `.claude/worktrees/<name>`, on branch `worktree-<name>` from
  `main`. Don't share one `target/` between checkouts.
- **A task is one deliverable** with the files it may touch named. Two workers never edit the same file; when
  they must, the lead sequences them.
- **Findings go into the worker's own brief file** (or the commit messages) as it works, so that someone else
  can pick the work up and a context compaction loses nothing you would have to re-run.
- **The final report is the message to the lead**, and is brief: what changed, the commits, the tests run and
  their results, and what is still open. Mid-run, message the lead (`SendMessage` to `main`; there is no `team-lead`) only for something it must
  act on: a blocker, a shared-file conflict, a finding that affects another agent.
- **Waiting on your own long run** (a build or test run): a Bash command that runs past 3 minutes is moved to
  the background whatever its timeout, and its end wakes you with a notice. End your turn and wait for that
  notice: the lead sees an agent waiting on its own background work, not a finish. Don't poll the run, don't
  write a loop to wait for it, and don't start a second copy. To wait for something other than a task's end (a
  line in a log, a file), run an `until` loop on that file, or on a PID you saved, with `run_in_background`. A
  run that would take past 45 minutes is itself a sign it is too big; say so to the lead in a message starting
  `Waiting:`. The prompt cache lapses after about 54 minutes.
- **Delegating from a worker**: a worker, investigator or strategist may start a `coder`, `chore` or `triage` for
  work that fits them: the steps of a spec you wrote (`coder`), reading and counting over logs or data, a
  mechanical change, a test to a written spec. No other agent: a hook in their definitions refuses the rest,
  and with `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH=2` an agent they start can't start another. A chore's worktree branches from `main`, so one that needs your
  unlanded commits is told to rebase onto your branch first; when it's done, rebase your branch onto
  its branch and fast-forward, then remove its worktree and branch. Its results come back to you, not to the lead.
- **Read-only analysis** (logs, large files, dependency source) goes to `triage` with exact questions, so the
  lead's context keeps room for the work in hand.

## When work is stuck

The signs, for the lead's own work as much as a worker's:
- two hypotheses for the same fault have been ruled out;
- a fix didn't hold in the next run;
- three runs in a row brought no new information;
- a claim has had to be taken back;
- the same fault (a hang, a crash) has come back three times in a day with no brief for it.

A worker that sees one stops, writes an investigator's brief into its own brief file (`briefs/TEMPLATE.md`: the
symptom, the evidence with paths, what was ruled out and how, what a good answer looks like), commits it and
reports. It doesn't start an investigator or another worker; the lead decides who takes the problem on.

## Settings the notes assume

The Bash tool's limits are raised: `BASH_MAX_TIMEOUT_MS=2700000` (45 minutes) and
`BASH_DEFAULT_TIMEOUT_MS=120000`, in the `env` block of `claude-config/settings.json` (linked from
`~/.claude/settings.json`). A command still goes to the background after 3 minutes, whatever its timeout
(checked 2026-12-03); the waiting rule above is written for that. `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH=2`
(same block) keeps agents that workers start from starting more.
