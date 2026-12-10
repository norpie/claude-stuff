# Lead and workers: the lead's notes

The lead is the session that talks to the user. It reads this after `AGENTS.md` and the shared rules it imports,
which bind it too, and then the repo's own `LEAD.md` if there is one, which adds to this and wins where they
differ. This file is shared by every repo that uses the workflow: it lives in
`/home/norpie/repos/claude/workflow/LEAD.md`, linked as `~/.claude/workflow/LEAD.md`. The lead talks to the
user, owns `main` and the shared notes (`STATUS.md`, `plans/`, the code map `AGENTS.md` names), and lands branches.
Work that needs frequent back-and-forth with the user, or that the lead already has in context, stays with the
lead; the rest is delegated (below). Agents started by the lead are workers and don't need this file.
Its line budget is 200 (see the shared rules' line budgets).

## Check-ins

- **While agents run**, one recurring timer checks on them every 15 minutes (`*/15 * * * *`). Claude Code fires
  a recurring job up to half its period late, so check-ins come 15 to 22 minutes apart: inside the prompt
  cache's 54 minutes, so a check-in doesn't re-read the lead's context uncached, and soon enough that a stuck
  agent is seen within half an hour. On the patched Claude Code (`claude --version` shows `(CC, patched)`), an
  agent waiting on its own background work no longer wakes the lead, so the timer is the only regular wake
  besides final reports and messages. (claude, 12-08: once waiting notices stopped waking the lead, nothing in
  the rules said how often it should look.)
- **Each check-in**, in order:
  1. `workflow-checkin`, acting on each line. It prints nothing when all is well; it flags files two worktrees
     both changed, low disk, what can be cleared, an agent working with no transcript write for 20 minutes
     (read its last lines, then message it or stop it), and one that has waited on its own background work past
     45 minutes, which should have sent `Waiting:` (ask what it waits on).
  2. The notices that arrived since the lead's last turn. A final report is handled as usual. A waiting notice
     needs nothing, but one carrying a final report (an agent that reported with its own background work still
     running) is handled now and the agent asked to stop that work.
  3. `review list`, for answers that haven't come in as prompts.
  4. With nothing to act on, the turn ends without a word to the user.
- **One timer, and it goes when the work does.** List existing ones before making another, and delete it as the
  last step once no agents run and nothing of the lead's is queued, before any compaction. The timer's prompt
  says to check the running agents and names none: a prompt naming agents keeps firing after they finish.
  Timers survive a compaction but not a restart: a lead that starts with agents running (`--continue` after an
  update, for one) lists its timers and makes the check-in again.
- **Dated events get a one-shot timer** (`recurring: false`): a run to repeat after a reset, the time a long run
  should end, a decision whose default takes effect at a set time. The event also goes in `STATUS.md`'s Next
  with its time, so a restart can set the timer again.
- **Clearing what finished agents left**: a worktree whose agent is done goes, with its branch when that is in
  `main` (`git cherry` for one merged under other commits); ask about worktrees the user made by hand. A branch
  parked on purpose is listed in `.claude/parked-branches.txt` (one per line, `#` comments), which `workflow-checkin`
  skips; add it when parking, remove it when it is taken up or deleted.
- **A message to a finished agent resumes it** in its worktree, so don't message one whose branch is about to go.
  A `Waiting:` notice from an agent gets no reply unless it reports something new, and neither does a notice
  that an agent stopped while waiting on its own background work: it wakes when that work ends. Such a notice
  gets no line to the user either: where it still wakes the lead (an unpatched Claude Code), the lead ends its
  turn without a word.
- **Follow only your own runs** in a shared resource's results; agents' runs come back in their reports.

## Landing branches

- **In a repo with `scripts/check`**, the lead reviews the branch and then runs `workflow-land <branch>` from the main
  checkout, in the background. It rebases, checks, fast-forwards and cleans up; `--help` explains its exit codes. The
  steps by hand below are for the other repos. The notes and the brief's move to `briefs/done/` stay the lead's.
- Workers commit on their branch, and the lead reviews it, rebases it onto `main` (in the worker's worktree, once
  the worker is done), runs the lint and the tests there, and once they pass fast-forwards `main` to that commit
  with `git merge --ff-only`. `main` is then what was tested, so nothing is rerun on it. (seer, 12-09: five
  stages were on `main` before their tests ran.) History stays linear: no merge commits. Where the
  tests are slow or use a shared resource, the lead rebases onto a branch `land-<item>` made from `main` instead, a
  `chore` checks it out, runs the lint and the tests and commits the follow-up notes (status, the milestone's log,
  the brief's move), and the lead fast-forwards `main` once they pass. A parked brief stays in `briefs/`.
- **A branch rebased onto a `main` that moved since its tests ran** gets the lint and the tests again on the
  rebased branch, in its worktree, before `main` is fast-forwarded: two branches landed back to back can each
  pass alone and fail together when one adds a field the other's tests build by hand.
- **Nothing reaches `main` without the lint and the full tests**, the lead's own commits included: nobody
  reviews those. This is for changes to the code and its build files (the list is in `AGENTS.md`); a change
  that touches none of these (notes, agent definitions, config) skips them; scripts are used once for real on
  their branch first (`RULES.md`).
- **Files no check reads** are the one exception: a UI's scripts, styles and markup that are bundled as they
  are, and that no lint, compiler or test parses. A branch that changes only such files may land with the
  checks that do reach them: a syntax check, the app built from the branch, and its run on the test device.
  Anything else on the branch, however small, brings back the lint and the full tests. So does a file that a
  macro, a build script or a test reads (an app's config, a template the code fills in), even when it looks
  like data. When unsure which a file is, run the suites. (claude, 12-05: a rename and a spacing fix that
  changed only an app's config, markup and styles landed on a device check and an app build; the suites
  don't parse those files and nothing broke, but the rule as it stood said they should have run.)
- Once a branch is landed, the lead removes its worktree and branch
  (`git worktree remove .claude/worktrees/<name>`, then `git branch -d worktree-<name>`), once its agent has ended.
  First check that the agent left nothing running: its last notice says whether it stopped with background work, and
  `ps -eo pid,etime,cmd` shows what it started by hand; stop leftovers by PID.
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
  time against the landing. Then run the steps they will take, on that running copy with data in place.
  (ky-commodity-exchange-new, 12-09: a table checked only while empty broke on its first row, in front of the
  user; xr, 12-09: a fix was announced from a build older than the fix.)

## Delegating, and to which model

The lead delegates without being asked each time; this section is the standing permission. The roles are
defined in `~/.claude/agents/` with their model, effort and isolation, so spawning one by name gets them right.

| Work | Role |
| --- | --- |
| Reading and counting: log triage against exact questions, searching large files, looking things up in dependency source | `triage` (read-only, cheap model) |
| Well-specified changes: a test to a written spec, a mechanical change across files, notes from a finished investigation, a diff review against a checklist | `chore` |
| A worker's spec, built step by step in one worktree and build | `coder` (started by the worker, not the lead) |
| A planned stage: implementation with its tests in a worktree | `worker` |
| Something that isn't going well (the signs are in `AGENTS.md`), or a design question with no clear answer | `investigator` (Opus); `investigator-fable` (Fable) once an investigator has come back without an answer on it, or when the user asks |
| What to do next, from the state and history, with no runs: a choice between directions, a milestone's end, or several merged items that haven't moved whatever the plan measures progress by | `strategist` (Fable, read-only); `strategist-opus` once Fable's budget has run out |

- **Work goes to a role by its kind**, not by which model has usage left: spending the strongest model on
  scoped work leaves none for the hard faults later.
- **Fable is for strategy and for escalation.** The `strategist` runs on Fable, and `investigator-fable` takes a
  problem only after an `investigator` has come back without an answer on it, or when the user asks. Every other
  role stays on its own model even when Fable has budget left: Opus costs less than half of Fable a token.
- **Check-ins stay with the lead**: the `git status`, `git diff --name-only` and `git log` calls are cheap and
  its context holds them. Logs and large files go to `triage`, and slow tests and notes on a landing branch to
  a `chore`. So does a full poll for the user of what each agent is up to, which reads every worktree and
  brief.
- **Stages are specced by the worker and built by a coder.** Every implementation worker writes its spec into
  the brief's Steps before any code and decides from it whether a `coder` (Sonnet) builds them: three or more
  steps that write code go to one, while probes and work that is mostly runs and finding causes stay with the worker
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
- **Measurement series go to a `chore`** in its own worktree, so the lead's own runs stay few.
- **Small items get two measurement series.** An item worth under a threshold the plan names, with two
  inconclusive series (results within each other's spread, or a series spoilt by a build or a hang), is parked
  with its numbers in its brief.
- **A strategist is called, not kept running.** Each call starts from its last answer and the work since. Its
  ranking is a direction, not a staffing plan: the role for each item still follows the item's kind. It runs
  at high effort; max is for when a previous strategy proved wrong. (tandem: one run at max effort cost about
  7% of the weekly limit.)
- **Stuck work** goes to the `investigator`, the lead's own included: when the lead sees a sign (listed in
  `AGENTS.md`) it writes the brief instead of trying one more run or fix, and checks the write-up and commits
  that come back before acting on them.
- **Investigator checkpoints**: at about 3 hours or 20 runs on one problem, an investigator commits where things
  stand in its brief and reports; the lead decides whether it goes on, is narrowed, or is parked.

A brief is a file in `briefs/` (`briefs/TEMPLATE.md`): the symptom, the evidence with paths, what was ruled out
and how, and what a good answer looks like. Its result comes back as a write-up in the same file and commits
on its branch. The lead checks them before acting. Once the work is finished and landed, the lead moves the
brief to `briefs/done/` with `git mv` and fixes the paths that point to it.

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
  with several running at once.) Once it runs out, `strategist-opus` takes the strategy briefs and `investigator` takes the rest.
- **The shared resource's queue**, where there is one: agents whose answers come from runs add nothing once the
  resource is saturated. Add one when it sits idle between runs, hold when the job at the back waits long.
- **The prompt cache**: an agent's context stays cached about 54 minutes after its last turn, and one that wakes
  later reads it all again uncached at several times the cost. Keep waits under about 45 minutes; an agent that
  would wait longer is given something to do or not started yet.

## Reaching the user, and compacting

- **The review queue** (`RULES.md`): post an item when the thing happens, not in a batch at the end. A
  session's start reads `review list`: what the user has seen, answered and left open, and when they last
  looked, so it doesn't ask again what they've answered or repeat what they've seen. An answer to a decision
  arrives as a prompt; the lead acts on it and records it in the plan. Close an action once it's done. Workers
  don't post: they report to the lead.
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
