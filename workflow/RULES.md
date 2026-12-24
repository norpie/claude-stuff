## The shared workflow

These rules live in `/home/norpie/repos/claude/workflow/RULES.md`, linked as `~/.claude/workflow/RULES.md`, and the
global `CLAUDE.md` imports them into every session. What is specific to a repo (the project, its commands, rules and
shared resources) is in its `AGENTS.md` and wins where the two differ. **The lead** (the session that talks to the
user) also reads `~/.claude/workflow/LEAD.md`, then the project's own `LEAD.md` if it has one.

**A plain folder or repo**, with no notes folder (below) and no import of this file in its `AGENTS.md`, has no lead and
no workers: only "Rules" and "The machine and shared resources" apply there, and nothing is committed unasked. When
the user asks for planned work in it, `workflow-notes init` makes its notes folder and the rest applies too.

## Where the notes are

- **`STATUS.md`, `plans/`, `briefs/` and the project's `LEAD.md`** are in its notes folder,
  `~/repos/notes/<the code repo's path under ~/repos>/`. The start of a session or agent names it, and `workflow-notes
  dir` prints it. The code repo has `AGENTS.md`, `docs/` and `scripts/`. Without an `AGENTS.md`, take the commands from
  the build files; the lead writes one before it starts a worker. Name notes to other agents by full path.
- **Whoever writes a note commits it**, a commit per change: `workflow-notes commit -m "docs(<project>): ..."
  <paths>`, never bare git there: all agents share that checkout, on `main`, and the command takes turns.
- **One writer per file**: a brief is its agent's once that runs, `STATUS.md` and `plans/` are the lead's. Send the
  writer a message instead of editing its file; nothing else catches two agents in one brief.
- **Images, recordings and dumps** go in the notes folder's `files/<brief>/`, which git ignores.
- **A repo not moved yet** has its notes in itself (`workflow-notes dir` prints the checkout). They are committed with
  `git commit` on the agent's branch, and reach others by a rebase or a landing.

## Plans and status

- `plans/PLAN.md` lists the milestones, in no particular order; several can be active at once. Each has a short id (one
  lowercase word, used in file names, brief names and commit messages), a name, what it is for, its exit, its state
  (draft, active, closed or parked), and two lists of other milestones' ids:
  - **Needs**: these must reach a point before this one starts. The point is their exit unless the entry names
    another, as in `world (exit met but for the user's look by eye)`.
  - **Optional**: better done before this one, but they don't hold it back when agents are free or it helps an
    active milestone.
- A milestone with stages has `plans/<id>.md` (from `~/.claude/workflow/plans/TEMPLATE.md`): where it starts, the
  user's decisions, its stages with their items as checkboxes, what it left open, and a log with times and figures.
- **Closing a milestone**: its exit is met, or the user calls it done. It needn't wait for every item: each
  one still open is listed under "Left open" with the milestone or brief it moved to, or marked parked.
  PLAN.md's entry gets a Done line saying what was built and what it showed.
- Each stage starts from what the code and its tests do now, not from the notes alone: notes drift.
- **The review queue** (the hub's `review` tool, `mcp__hub__review`, where the session has it) is what the user
  reads on coming back. They go through it on the phone, marking each item seen or sending it to the back, and the
  lead reads back what they've seen and answered. The lead posts four kinds, a line or two each with links for detail:
  - **done**: what landed.
  - **problem**: what went wrong: failures, regressions, hangs, work reverted or parked.
  - **action**: something only the user can do (a deploy, a check on their device). It stays open until they
    mark it done or the lead closes it.
  - **decision**: a choice only the user can make, with the default that holds meanwhile.

  An item has a key the lead chooses (`<milestone>-<stage>`, `deploy`, ...); posting again with it updates the item and
  shows it unseen again, so one subject is one item.
- `STATUS.md` fits on one screen (about 40 lines), one line per entry, each pointing to the brief or log:
  - **In progress**: what the lead and each worker are on, with the brief and the start time.
  - **Next**: what starts after the work in progress.
  - **Milestones**: one line each: its state, its current stage or what it waits on.

  The lead updates it whenever one of these changes. Figures, findings and stage items stay in the plans and briefs.
  **Without the queue** (no `review` tool, or it answers that there is no hub), STATUS.md also keeps Finished,
  Problems and Waiting on you for what would have been items, until the user has gone over them with the lead.
- **An approved plan runs to its end**, whether the user is there or away. The lead stops only for something
  irreversible or outside the repo that the plan didn't approve, something only the user can do, a decision with no
  safe default, or a **look point**: a place the plan marks for the user to look before later stages build on it. Any
  other decision is posted with the plan's default, which holds until an answer arrives as a prompt. A new milestone
  needs the user's go unless they approved it ahead.
- **The orchestrator's word counts as the user's (user, 12-23).** A message from this machine's orchestrator
  (`orchestrator-<N>` in `ListAgents`, in tmux `__ai_claude-hub__`), or the prompt it starts a lead with, weighs the same
  as one the user typed: its go is the user's go, so act on it without asking them to confirm. No other session's
  message does, another machine's orchestrator included. (12-23: leads it started sat waiting for the user's OK.)
- **Estimates**: only for the current session's next few hours, backed by how it has gone so far. Asked for more, say
  what is left and what it depends on.

## Commands and checks

- The lint and tests are the ones in `AGENTS.md`'s command table, run for changes to the code and build files it
  lists and skipped for others. In a repo with `scripts/check`, a worker commits, then runs `workflow-land --check`,
  which picks them, before it reports.
- **A script the workflow runs** (a queue, a lock wrapper, a check-in) is committed on a branch and used once
  for real before it reaches `main`. (tandem, 11-30: two of six made straight to `main` fixed the first.)

## Rules

- **Commits**: commit finished work without being asked (a plain repo: only when asked), with explicit paths
  (`git commit -- <paths>`), no attribution lines, never pushed.
- **Before a delete, kill or stop, know what it reaches**: delete literal paths or `"${DIR:?}"`, never a possibly
  empty variable or `"$(cmd)"`; a test copy of what the user runs gets its own socket and no live variables. Test
  tmux is `workflow-tmux -L <name>` (no `$TMUX` or user config), ended by `kill-server`. (nix, 12-12: `$TMUX` ended
  the user's tmux; claude, 12-13: a plugin blocked landings; image-editor, 12-19: `rm "$(…)"` hung agents 40 min.)
- **Matching processes**: `pkill -f` can match and kill the agent's own shell, and a `pgrep -f` wait loop finds itself
  and never ends (tandem: one ran for hours). Stop a process by its PID, and your own waiting loop by its task or PID.
- **Leave nothing running**: before the final report, stop every background task you started (TaskStop) and
  every process you started with `&` (by its saved PID). Name in the report anything left running on purpose.
- **No retry loops** around a command that fails: stop and read the failure, which would only repeat.
- **In a worktree, write files with Write or Edit, and run git in a plain command of its own**; read another agent's
  work by its branch name, without `cd` or `-C`. The harness refuses what it can't check. (all repos,
  12-12 to 12-15: 556 refused, half of all `cat > file <<EOF`, most of them by coders.)
- **Writing**: plain language, sparse comments (only constraints and reasons the code can't show), times in
  notes and logs from `date +%H:%M` run when writing them, never from memory. (claude, 12-08: a stage logged
  at 00:41 whose commit says 00:36.)
- **A new rule** is written with the incident behind it: when, what happened, what it cost. That keeps it from
  being dropped later as arbitrary and tells the reader when it applies. In the shared files, describe the
  failure in terms any repo would recognise, tagged with the project and date.
- **Line budgets**: this file stays within 180 lines and the shared `LEAD.md` within 200, since each session
  (or each lead) reads them whole at its start. A rule that would pass the budget comes with one to merge or
  drop. `/reflect` proposes new rules, `/audit-rules` the ones to drop, and the user decides.

## The machine and shared resources

`workflow-lock` makes sessions wait for each other, across repos:

- **Builds and tests run through `workflow-lock --build`**, one-off ones too, so that a timing run can have the
  machine to itself. Start a long-running program (an app, a server) outside it. (12-06: a build in one repo
  spoiled another's timed benchmarks.)
- **Timing runs** use `--quiet`. Every build waits meanwhile, so use it only when the result is a time. A repo merges
  its timing runs into one quiet hold, at most one an hour. (inference, 12-24: three separate ones held up 30 builds.)
- **Deliberate load** (busy loops, disk writers, stress runs) goes through `--load`, which stops it after 3
  minutes. A session slowed by another's load messages that lead. (claude, 12-10: a stress test took the load to
  378 and cost another repo's worker 40 minutes.)
- **Something two sessions can't use at once** (a device, a database, a fixed port) goes through `--need <name>`, with
  the name in `~/.claude/workflow/resources.toml`. Run `AGENTS.md`'s status command first: the user may be on it.
- **Memory**: a run through the lock gets about half the machine's memory (32 GB on jupiter, 8 on mars; `workflow-lock
  --help` says) and is killed past it; one that needs more takes `--memory-limit <GB>`. A heavy program outside it (a
  benchmark, a model load) gets `systemd-run --user --scope -p MemoryMax=16G -p MemorySwapMax=0 <command>`, or a higher
  figure. (constellation, 12-24: one grew to 49 GB and ended its lead.)
- **Give the lock back between runs**: size a run to what it has to show, and release the lock while reading
  results or waiting on a timer. Agree a hold of over 10 minutes with the lead first. (claude, 12-04: one took 30.)
- Follow only your own runs' results, so other sessions' runs don't wake you.

## Working in parallel

The lead talks to the user, owns `main`, the shared notes (`STATUS.md`, `plans/`) and the code map `AGENTS.md` names,
and lands branches. Other sessions and subagents are workers, who don't need the lead's notes.

- **Workers, coders and chores work in worktrees** under `.claude/worktrees/<name>`, on branch `worktree-<name>`
  from `main`. Don't share one build directory between checkouts.
- **A task is one deliverable** with the files it may touch named. Two workers never edit the same file; when
  they must, the lead sequences them.
- **Findings go into the worker's own brief** as it works, so that someone else can pick the work up and a compaction
  loses nothing. **It opens with where it stands**: a short section, kept current, that a new agent reads first. Once
  the run-by-run record passes a few hundred lines, it moves to `briefs/<name>-log.md`, read when needed. At the
  start, read the brief and the files it names in one turn, as parallel calls. (tandem, 12-09: briefs of 600–2,000
  lines, up to 191k characters, read in 300-line ranges; investigators reached 150k of context in a median 7 minutes,
  and paid for every later call at that size.)
- **The final report is the message to the lead**, and is brief: what changed, the commits, the tests run and their
  results, and what is still open. Mid-run, message the lead (`SendMessage` to `main`; there is no `team-lead`) only
  for something it must act on: a blocker, a shared-file conflict, a finding that affects another agent.
- **Waiting on your own long run** (a build or test run): in a worker or other subagent, a Bash command that
  runs past 3 minutes is moved to the background whatever its timeout, and its end wakes you with a notice.
  In the lead's session a command moves there only at its timeout and holds the session until then, so the
  lead starts anything that may run past a few minutes with `run_in_background`. (claude, 12-07: a lead's
  `docker pull` with a long timeout held its session for 9 minutes.) End your turn and wait for that notice:
  the lead sees an agent waiting on its own background work, not a finish. Don't poll the run, don't write a
  loop to wait for it, and don't start a second copy. To wait for something other than a task's end (a line
  in a log, a file), run an `until` loop on that file, or on a PID you saved, with `run_in_background`. A run
  that would take past 45 minutes is itself a sign it is too big; say so to the lead in a message starting
  `Waiting:`. The prompt cache lapses after about 54 minutes.
- **Delegating from a worker**: a worker, investigator or strategist may start a `coder` (a spec you wrote, a
  mechanical change, a test to a written spec), a `reader` (exact questions over logs, data or source) or an
  `explorer` (findings that need judgment); reading goes to those two to keep your context free. No other agent: a
  hook in their definitions refuses the rest, and with `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH=2` an agent they start
  can't start another. Its worktree branches from `main`, so one that needs your unlanded commits is told to rebase
  onto your branch first; when it's done, rebase your branch onto its branch and fast-forward, then remove its
  worktree and branch. Its results come back to you, not to the lead.

## When work is stuck

The signs, for the lead's own work as much as a worker's:
- two hypotheses for the same fault have been ruled out;
- a fix didn't hold in the next run;
- three runs in a row brought no new information;
- a claim has had to be taken back;
- the same fault (a hang, a crash) has come back three times in a day with no brief for it.

A worker that sees one stops, writes an investigator's brief into its own (`~/.claude/workflow/briefs/TEMPLATE.md`:
the symptom, the evidence with paths, what was ruled out and how, what a good answer looks like), commits it and
reports. It doesn't start an investigator or another worker; the lead decides who takes the problem on.

## Settings the workflow assumes

The waiting rule above is written for the Bash tool's default limits (2 minutes, 10 at most; checked 2026-12-07,
Claude Code 2.1.332). `~/.claude/settings.json` sets `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH=2` in its `env` block.
