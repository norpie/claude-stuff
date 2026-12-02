# <project>: working notes for agents

<One paragraph: what the project is and does.>

Read first, in this order: `STATUS.md` (where things stand), the current milestone's file in `plans/` (its
stages and log), and `<docs/code.md>` (where things are in the code). `README.md` is the design. Briefs and the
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
- **Before asking the user to look at or try something**, build it in the main checkout and check the build's
  time against the merge. <Incident: a user checked a fix on a build older than the fix and saw the bug still there.>
- **Estimates**: none beyond "the next few hours", and only for work in the current session, backed by how it
  has gone so far. Asked for more, say what is left and what it depends on.

## Commands

| What | Command |
| --- | --- |
| Lint (before every commit) | `<command>` |
| Tests | `<command>` |
| Build | `<command>` |
| Run | `<command>` |

From a worktree under `.claude/worktrees/`, relative paths that leave the repo don't reach what they do from
the main checkout: write them in full (`<absolute path>`).

The tests pass with no failures; any failure is real. <Name known skips and why.>

## Rules

- **Commits**: commit finished work without being asked, with explicit paths (`git commit -- <paths>`), no
  attribution lines, never pushed. Never a bare `git stash`.
- **Never let a deletion depend on a possibly empty variable**: delete literal paths, or write `"${DIR:?}"`.
- **Matching processes**: `pgrep -f` and `pkill -f` match their own shell's command line when the pattern is in
  it, and `pkill -f` can kill the agent's own shell that way. Stop a process by its PID.
- **Writing**: plain language, sparse comments (only constraints and reasons the code can't show), times from
  `date +%H:%M`.
- <Project rules. Write each with the incident behind it: "On <date>, <what happened>, <what it cost>.">

## Shared resources (optional)

<Keep this section if there is something two sessions can't use at once: a device, a database, a fixed port,
an integration environment. Delete it otherwise.>

- Anything that uses `<resource>` goes through `tools/lock.sh`, which waits for the lock, so sessions and
  worktrees queue instead of colliding. The user's own use doesn't take the lock, so check
  `<pgrep pattern or status command>` first too.
- Runs are sized to what they have to show and ended once the answer is in.
- A session follows only its own runs' results. A lead that watches the whole results file is woken by other
  sessions' runs for nothing.
- **Waiting on your own pending run**: block on it in a foreground loop of calls, each under the tool's time
  limit (`timeout 540 <wait command>`; a wait with no timeout of its own prints nothing when `timeout` ends it,
  exit 124). Stop with a message starting `Waiting:` only if the wait would go past about 45 minutes: a stop
  sends the lead a completion notice that can be mistaken for the end of the work, and the prompt cache lapses
  after about 54 minutes.
- A tool that acts on the shared resource itself (a profiler, a dump, a probe) gets an A/B check, a few runs
  with it and without, before the queue or the lock wrapper uses it by default. <Incident: a default-on probe
  caused hours of hangs that were taken for the code's.>

## Working in parallel

One session is the lead: it talks to the user, owns `main` and the shared notes (`STATUS.md`, `plans/`,
`<docs/code.md>`), and merges. Other sessions and subagents are workers.

- **Workers and chores work in worktrees** under `.claude/worktrees/<name>`, on branch `worktree-<name>` from
  `main`. <If builds are large: their first step is `tools/seed-build.sh`. Don't share one build directory
  between checkouts.>
- **A task is one deliverable** with the files it may touch named. Two workers never edit the same file; when
  they must, the lead sequences them. While agents run, the lead looks every 20 minutes or so, without
  interrupting them, at the files each worktree has changed (`git -C <worktree> diff --name-only main...HEAD`,
  plus `diff --name-only HEAD` for uncommitted work), so two never drift onto the same file.
- **Check-ins**: while agents run, the lead checks on them on a timer (about every 20 minutes), not only when a
  notice comes, and acts on what `tools/checkin.sh` flags (it prints nothing when all is well). Use one timer,
  list existing ones before making another, and delete it as the last step once no agents run and nothing of the
  lead's is queued, before any compaction. The timer's prompt says to check the running agents and names none:
  a prompt naming agents keeps firing after they finish.
- **Clearing what finished agents left**: a worktree whose agent is done goes, with its branch when that is in
  `main` (`git cherry` for one merged under other commits); ask about worktrees the user made by hand. A branch
  parked on purpose is listed in `.claude/parked-branches.txt` (one per line, `#` comments), which `checkin.sh`
  skips; add it when parking, remove it when it is taken up or deleted.
- **A message to a finished agent resumes it** in its worktree, so don't message one whose branch is about to go.
  An agent's `Waiting:` notice gets no reply unless it reports something new.
- **Workers write findings into their brief file** or the commit messages, and report back briefly: what
  changed, the commits, the tests run and their results, and what is still open. The lead updates the shared
  notes.
- **Read-only analysis** (logs, large files, dependency source) goes to `triage` with exact questions, so the
  lead's context keeps room for the work in hand.
- **Merging**: workers commit on their branch, and the lead reviews, merges into `main` and runs the tests there.
  Where the tests are slow or use a shared resource, the lead merges onto a branch `merge-<item>` made from
  `main` instead, a `chore` checks it out in its worktree, runs the lint and the tests and commits the follow-up
  notes (status, the milestone's log, the brief moved to `briefs/done/`), and the lead fast-forwards `main`
  once they pass.
- **Nothing reaches `main` without the lint and the full tests**, the lead's own commits included (scripts and
  notes too: bundle them into the next merge branch): nobody reviews those. <Incident: script commits made
  straight to `main`, two of them fixing the first.>
- **After each merge, tell the running agents it could affect**: compare what it fixed or changed with each
  one's symptom and files. <Incident: an agent wasn't told that a merge held its fix and found the same bug
  half an hour later.>
- **A change of defaults** (a new default that changes what the program loads, keeps or caches) gets one
  end-to-end run from a saved starting point beside the suites before it merges: the suites don't cover it.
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

- **Work goes to a role by its kind**, not by which model has usage left: spending the strongest model on
  scoped work leaves none for the hard faults later.
- **Routine goes to `triage` and `chore`**: the lead's check-ins, status polls for the user ("what is each agent
  up to"), log reading, and the tests and notes on a merge branch. A lead that runs hundreds of shell commands
  itself gets its context summarized over and over.
- **Measurement series go to a `chore`** in its own worktree, so the lead's own runs stay few.
- **Small items get two measurement series.** An item worth under a threshold the plan names, with two
  inconclusive series (results within each other's spread, or a series spoilt by a build or a hang), is parked
  with its numbers in its brief.

Hand a problem to the `investigator` when it is stuck. The signs:
- two hypotheses for the same fault have been ruled out;
- a fix didn't hold in the next run;
- three runs in a row brought no new information;
- the lead has had to take back a claim;
- the same fault (a hang, a crash) has come back three times in a day with no brief for it.

These apply to the lead's own work as much as to a worker's. When the lead sees one in its own work, it writes
the brief then instead of trying one more run or fix. A worker that sees them stops, writes the investigator's
brief into its brief file and reports; it doesn't start agents itself.

A brief is a file in `briefs/` (`briefs/TEMPLATE.md`): the symptom, the evidence with paths, what was ruled out
and how, and what a good answer looks like. Its result comes back as a write-up in the same file and commits
on its branch, which the lead checks before acting on. Once the work is finished and merged, the lead moves it
to `briefs/done/` with `git mv` and fixes the paths that point to it. A parked brief stays in `briefs/`.

Keep it small: one or two workers beside the lead; <the user may prefer a judgement over a fixed number>. More
agents cost more than their own tokens:
- an agent's context stays cached about 54 minutes after its last turn, and one that wakes later reads it all
  again uncached at several times the cost, so keep waits under about 45 minutes or give the agent something
  to do;
- each agent's notices are turns of the lead's;
- agents that wait on a shared resource add nothing once it is saturated: add one when the resource sits idle
  between runs, hold when its queue is long;
- code-only work doesn't compete for it, and gets a worker whenever the files don't overlap another's.

Work that needs frequent back-and-forth with the user, or that the lead already has in context, stays with the
lead.

## Reaching the user, and compacting

- **The phone** (`claude-notify`: `notify`, `ask`, `answer`), if the repo has it: notify when a decision or the
  user's eyes are needed, or when something they would want to know happened (a milestone done, a regression).
  Not routine progress, and not at night: a question then is parked in `STATUS.md` and the lead goes on.
- **Compaction** (the `self-compact` plugin's `compact`): when the user likely won't be back within the hour the
  prompt cache lasts, such as at the end of a work session, compaction is the lead's last action of the turn.
  Not while the user is likely to reply.
