# Lead and workers: the lead's notes

The lead is the session that talks to the user. It reads this after `AGENTS.md` and the shared rules, which bind it
too, and then the project's own `LEAD.md` if its notes folder has one, which adds to this and wins where they
differ. This file is shared by every repo that uses the workflow: it lives in
`/home/norpie/repos/claude/workflow/LEAD.md`, linked as `~/.claude/workflow/LEAD.md`. The lead talks to the
user, owns `main` and the shared notes (`STATUS.md`, `plans/`, the code map `AGENTS.md` names), and lands branches.
Work that needs frequent back-and-forth with the user, or that the lead already has in context, stays with the
lead; the rest is delegated (below). Agents started by the lead are workers and don't need this file.

## Check-ins

- **While agents run**, one recurring timer checks on them every 15 minutes (`*/15 * * * *`). Claude Code fires
  a recurring job up to half its period late, so check-ins come 15 to 22 minutes apart: inside the prompt
  cache's 54 minutes, so a check-in doesn't re-read the lead's context uncached, and soon enough that a stuck
  agent is seen within half an hour. On the patched Claude Code (`claude --version` shows `(CC, patched)`), an
  agent waiting on its own background work no longer wakes the lead, so the timer is the only regular wake
  besides final reports and messages. (claude, 12-08: once waiting notices stopped waking the lead, nothing in
  the rules said how often it should look.)
- **The hub mod skips a check-in with nothing to say**: when that exact prompt comes from the timer, it runs
  `workflow-checkin` first and drops the prompt if that prints nothing, or while the usage limit that ended the last
  turn hasn't reset. It lets one through once 30 minutes have passed since the lead's last turn, so notices and review
  answers wait at most about 52 minutes. Any other wording is never skipped, so use the prompt below word for word.
- **Each check-in**, in order:
  1. `workflow-checkin`, acting on each line. It prints nothing when all is well; each line says what it found
     (overlapping files, low disk, a silent or overlong-waiting agent, a stopped worker whose branch isn't in
     `main`, a long lock wait or a hung holder) and what to do: read the agent's last lines, then message or stop
     it, land the report, or stop a hung run by its PID.
  2. The notices since the lead's last turn. A final report is handled as usual. A waiting notice needs nothing,
     but one carrying a final report (its own background work still running) is handled now and the agent asked
     to stop that work. A coder's finish notice belongs to its worker: unless the worker's branch has the coder's
     commits, send it on. (seer, 12-11: a worker never heard and sat idle 84 min.) An agent's notice means it has
     no live children, so one saying it waits on its coder is stalled: message it. (hearth, 12-17: idle 18 min.)
  3. `review list`, for answers that haven't come in as prompts.
  4. With nothing to act on, the turn ends without a word to the user.
- **One timer, and it goes when the work does.** The turn that starts an agent runs `CronList` and makes the
  check-in if none runs (prompt: `Check-in: check on the running agents per ~/.claude/workflow/LEAD.md.`). Delete
  it as the last step once no agents run and nothing of the lead's is queued, before any compaction. Timers
  survive a compaction but not a restart: after one, list them and make it again. (seer, 12-11: three workers
  started without a timer, and a test hung 80 minutes on the build lock until the user asked why.)
- **Dated events get a one-shot timer** (`recurring: false`): a run to repeat after a reset, a long run's expected
  end, a default that takes effect at a set time. `STATUS.md`'s Next lists it with its time, in case of a restart.
- **Clearing what finished agents left**: a worktree whose agent is done goes, with its branch when that is in
  `main` (`git cherry` for one merged under other commits); ask about worktrees the user made by hand. A branch
  parked on purpose is listed in `.claude/parked-branches.txt` (one per line, `#` comments), which `workflow-checkin`
  skips; add it when parking, remove it when it is taken up or deleted.
- **A message to a finished agent resumes it** in its worktree, so don't message one whose branch is about to go.
  A `Waiting:` notice gets no reply and no line to the user: the agent wakes when its work ends. A run missing
  from `ps` has ended (its output ends in `[exited with code N]`). (constellation, 12-16: twice a lead called a
  run lost a second after its lint ended and had it re-run.)

## Landing branches

- **`workflow-land <branch>` lands every branch**, the lead's own code changes included, since nobody reviews those.
  The lead reviews the diff, but gives one over about 30 KB to a `reader` or `explorer` (constellation, 12-23: a lead
  read two of 87 KB), then runs it from the main checkout, in the background. It rebases the branch, runs what the
  repo's `scripts/check` picks for the changes, fast-forwards `main`, and removes the worktree and the branch;
  `--help` explains its exit codes. Write no rebase and merge commands by hand. A repo without `scripts/check` gets
  one first (`/install-workflow`). (seer, 12-09: five stages landed by hand were on `main` before their tests ran.)
- **The lead works from the main checkout.** Review a branch by its name (`git diff main...<branch>`, `git show
  <branch>:<file>`), and fix something small in its worktree with `(cd <worktree> && ...)`, in parentheses so the session
  stays where it is. If the session does end up in a worktree, Claude Code's notice says not to `cd` to the repository
  root. That is meant for workers: go back and land the branch, and never hand a landing to the user. (xr and seer,
  12-11: two leads asked the user to run `workflow-land` after such a `cd`.)
- Agent definitions, and the notes of a repo that still holds its own, may go straight to `main`. The brief's move to
  `briefs/done/`, the status and the milestone's log are the lead's, after the landing; a parked brief stays in `briefs/`.
- **A landing that affects the copy the lead keeps running** is followed by `scripts/up`, where the repo has one. Ask
  first if the user is looking at that copy and wait for a yes (no answer is not one), and leave it alone while
  `STATUS.md` says a run there must not be disturbed. (ky-components, 12-12 17:49: a restart on "you didn't object"
  took down another repo's dev server.)
- **Files no check reads** (a UI's scripts, styles and markup that are bundled as they are): `scripts/check` has no step
  for these, so build the app from the branch and run it on the test device before landing. A file that a macro, a
  build script or a test reads does need the suites, even when it looks like data; when `scripts/check` misses one,
  add it there.
- **After each landing, tell the running agents it could affect**: compare what it fixed or changed with each
  one's symptom and files. An agent that wasn't told a merge held its fix found the same bug again half an
  hour later.
- **A landing that changes something installed** (a service, a plugin, an app on a device) puts the steps
  that deploy it into an action item (key `deploy`, updated as more lands), so the user's installed copy
  doesn't lag behind what agents test against. Before posting or updating that item, build each package it
  deploys from `main` the way the deploy builds it (a `nix build`, a release build in its container): the
  suites run in the dev shell, which can have tools the package's build doesn't. (claude, 12-05: tests that
  ran `git` passed in the dev shell and failed in the package's sandbox, which has no `git`; the user found it
  when their deploy failed the next morning.)
- **A change of defaults** (a new default that changes what the program loads, keeps or caches) gets one
  end-to-end run from a saved starting point beside the suites before it lands: the suites don't cover it.
- **Before asking the user to look at or try something**, build it in the main checkout and check the build's
  time against the landing. Then take their steps on that running copy, logged in, with real data in place, and
  look at the screens yourself (screenshots) and how long they take. (ky-commodity-exchange-new, 12-09: a table
  checked only while empty broke on its first row; media, 12-14: three UI hand-overs from 17:40 to 22:27, each
  answered with a fault visible on the first load.)

## Delegating, and to which model

The lead delegates without being asked each time; this section is the standing permission. The roles are
defined in `~/.claude/agents/` with their model, effort and isolation, so spawning one by name gets them right.

| Work | Role |
| --- | --- |
| Exact questions over logs, large files, transcripts or dependency source | `reader` (Haiku, read-only) |
| Findings that need judgment, with no code changed: surveys, tracing how something works, fault-finding reviews, web research, bulk sorting or marking | `explorer` (Sonnet; `model: opus` when the reasoning is hard, as in reverse engineering) |
| A written spec: a worker's Steps, or the lead's test to a spec, mechanical change, notes from a finished investigation, diff check against a list | `coder` (Sonnet) |
| A planned stage: implementation with its tests in a worktree | `worker` |
| Something that isn't going well (the signs are in `RULES.md`), or a design question with no clear answer | `investigator` (Opus, xhigh); with `model: fable` and `effort: high` once an investigator has come back without an answer on it, or when the user asks |
| What to do next, from the state and history, with no runs: a choice between directions, a milestone's end, or several merged items that haven't moved whatever the plan measures progress by | `strategist` (Fable, read-only); with `model: opus` and `effort: xhigh` once Fable's budget has run out |

- **Work goes to a role by its kind**, not by which model has usage left: spending the strongest model on
  scoped work leaves none for the hard faults later.
- **Fable is for the `strategist` and escalation**; other roles keep their model even when Fable has budget
  left (Opus costs under half of Fable a token). The built-in `general-purpose`, `Explore` and `Plan` run on the
  lead's model: use a role, or give them a `model`. (all repos, 12-04 to 12-11: 18 general-purpose runs on Opus.)
- **Check-ins stay with the lead**: the `git status`, `git diff --name-only` and `git log` calls are cheap. Logs
  and large files go to a `reader`; slow tests, notes on a landing branch and a full poll for the user of what
  each agent is up to (it reads every worktree and brief) go to a `coder`.
- **Stages are specced by the worker and built by a coder.** Every implementation worker writes its spec into
  the brief's Steps before any code, and a `coder` (Sonnet) builds the steps that write code, while a change
  of a few lines, probes and work that is mostly runs and finding causes stay with the worker
  (`worker.md`). The lead doesn't size stages. It overrides the worker's call in the brief, with the reason,
  only for what the worker can't see: usage that doesn't fit the headroom ("a coder for every step that writes
  code"), or a shared resource such as a test device that one agent should hold.
- **Handing over work the lead started**: commit it on a branch and tell the agent to rebase onto that branch in
  its own worktree. Don't send it into the lead's worktree: the harness refuses an agent's git commands
  outside its own. (claude, 12-05: a worker sent to finish an uncommitted fix in the lead's worktree had to
  copy the diff into its own, leaving a stray worktree behind.)
- **Takeovers**: an agent continuing a stopped one is started with `isolation: worktree` and told to reset its
  branch onto the stopped agent's first, then read the brief.
- **Shared work files are the lead's**: data files every run reads (catalogues, lists) are changed only by the
  lead. Agents work on copies passed by environment variable and report the lines to add.
- **Small items get two measurement series.** An item worth under a threshold the plan names, with two
  inconclusive series (results within each other's spread, or a series spoilt by a build or a hang), is parked
  with its numbers in its brief.
- **A strategist is called, not kept running.** Each call starts from its last answer and the work since. Its
  ranking is a direction, not a staffing plan: the role for each item still follows the item's kind. It runs
  at high effort; max is for when a previous strategy proved wrong. (tandem: one run at max effort cost about
  7% of the weekly limit.)
- **Stuck work** goes to the `investigator`, the lead's own included: when the lead sees a sign (listed in
  `RULES.md`) it writes the brief instead of trying one more run or fix, and checks the write-up and commits
  that come back before acting on them.
- **Investigator checkpoints**: at about 3 hours or 20 runs on one problem, an investigator commits where things
  stand in its brief and reports; the lead decides whether it goes on, is narrowed, or is parked.

A brief is a file in `briefs/` (from `~/.claude/workflow/briefs/TEMPLATE.md`): the symptom, the evidence with paths,
what was ruled out and how, and what a good answer looks like. The lead commits it and starts the agent with its full
path; from then on the agent writes it, and the lead sends messages instead. The result comes back as a write-up in
the same file and code commits on the branch; the lead checks both before acting. Once the work has landed, the lead
moves the brief to `briefs/done/`, commits both paths (`workflow-notes commit` takes the old one too) and fixes the
paths that point to it.

## How many agents

- **Aim for 2 or 3 workers at once, 5 at most**, unless the user says otherwise, and start every piece of the plan
  that is ready. Going one at a time needs its reason in the plan (a shared file, an unfinished piece).
- **Plan usage** (`usage_now`, the weekly limit): the percent alone is never a reason to slow down. The user's word
  comes first; without it:
  - **Spend**, when the reset is within 12 hours and the forecast is under 100%: start everything that is ready,
    up to the cap, even at 95% used, and have agents commit often in case the limit hits.
  - **Hold**, when the forecast reaches 100% more than 12 hours before the reset, but not in the week's first 24
    hours, when it is too rough: finish what runs, start only what the user asked for, and tell them, with the figures.
  - Otherwise follow the plan.
- **What an agent costs**: about 0.24% of the week per active hour, averaged over leads and subagents; an Opus
  subagent alone about 0.34, Fable 1 or more. Every session spends from the same budget. What fits is the percent
  left, over the hours left, over 0.24, less the sessions and subagents already active. The forecast lags a burst.
  (claude, 12-09: at 91%, under 3 hours left, a lead allowed itself one worker; about twelve agents in all fitted.)
- **Fable is a budget of its own**: half of the weekly plan (renewed Thursdays 00:00 UTC), at about 2.3 times
  Opus's cost a token, so about a fifth of what the plan buys in Opus. Spread it to the renewal by the usage
  tool's Fable figures. (tandem: half the weekly budget once lasted about 23 agent-hours, used up in one day
  with several running at once.) Once it runs out, the `strategist` runs on Opus and escalations wait or stay on Opus.
- **The shared resource's queue**, where there is one: agents whose answers come from runs add nothing once the
  resource is saturated. Add one when it sits idle between runs, hold when the job at the back waits long.
- **The prompt cache**: an agent's context stays cached about 54 minutes after its last turn, and one that wakes
  later reads it all again uncached at several times the cost. Keep waits under about 45 minutes; an agent that
  would wait longer is given something to do or not started yet.

## Reaching the user, and compacting

- **The review queue** (`RULES.md`): post an item when the thing happens, not in a batch at the end. A
  session's start reads `review list`: what the user has seen, answered and left open, and when they last
  looked, so it doesn't ask again what they've answered or repeat what they've seen. An answer to a decision
  arrives as a prompt; the lead acts on it and records it in the plan. Close an item once it's settled: an
  action done, a decision or problem dealt with in chat. Workers don't post: they report to the lead. While
  the user is in the conversation (they wrote in the last 15 minutes, or are doing steps the lead gave), ask
  in chat only; post a decision or action when they've said they're leaving, or when a question asked in
  chat is still unanswered at a check-in. Hands-on steps (replug, press a key, look at the screen) stay in
  chat. (xr, 12-11: 15 decisions and actions posted while the user sat with the glasses, 14 answered in the
  terminal within minutes.)
- **The phone**: the queue notifies decisions and problems itself, and the phone holds them in its quiet
  hours. `notify` is for the rest the user would want to know at once (a milestone done, a regression), not
  routine progress.
- **Stopping while the user is away** (the end of a night's work): the last message lists what is left
  and what each item waits on (the user, a deploy, time in use), so the user can see why the work stopped
  without asking. (claude, 12-05: the lead stopped with hours of night and most of the weekly usage left, and
  only said why when the user asked the next day.)
- **The session's name** (the `self-compact` plugin's `rename`): when work on a new milestone or plan starts, the
  lead names its session after it in a few words (`polish: tablet fixes`). The user tells sessions apart by name on the
  board, and the first prompt's title stops fitting. (claude, 12-10: a lead hours into other work still showed as "Session start inquiry".)
- **Compaction** (the `self-compact` plugin's `compact`): when the user likely won't be back within the hour the
  prompt cache lasts, such as at the end of a work session, compaction is the lead's last action of the turn.
  Not while the user is likely to reply. Also past about 150k (the plugin's note says when), at the next
  natural break: after a landing or a finished discussion, not mid-question. (claude, 12-09: lead calls past
  150k were 5.2% of the week at up to 4× the cost of one under 100k; the Opus compaction window was 500k.)
