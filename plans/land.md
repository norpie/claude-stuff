# Plan: `land`, the same landing steps in every repo (2026-12-10)

PLAN.md's `land`: every lead lands work with the same command, and only the contents of each repo's scripts differ.

## Where it starts

- Each lead writes its own chain of rebase, test, merge and cleanup. From another session's reading of recent
  sessions: seer mostly fast-forwards and then tests on `main`; ky-legal tests in `land-*` worktrees but landed some
  branches without a rerun; tandem gives landing to a chore, since its tests need the graphics card.
- The user finds switching between repos hard because each lead works differently.
- ky-bi and ky-legal already have `scripts/up.sh`.
- Full test commands had medians of about 10 s to 4 min when leads ran them, and up to 12 min here.

## Decisions

1. **The exit (user, 2026-12-10).** Every active repo lands through `workflow-land`, and leads no longer write their
   own rebase and merge commands.
2. **Workers run the full check once before they report, and landing checks too** (user, 2026-12-10, passed on by the
   other session).
3. **After a landing that affects the running copy the lead runs `scripts/up`**, and asks first if it knows the user is
   looking at that copy (user, 2026-12-10, passed on by the other session).
4. **After `locks` (user, 2026-12-10)**, as a milestone of its own.
5. **Order (user, 2026-12-10)**: this repo, ky-legal, tandem, then the rest.

## Design

- **`scripts/check`** (per repo): everything a landing needs. Each step takes only the locks it needs, so tandem's
  lint doesn't hold the card and `workflow-land` needs to know nothing about locks. It skips what the changed files
  can't affect, such as the tests for a change to notes (default).
- **`scripts/up`** (per repo, where something runs): rebuilds, restarts, and checks that it answers.
- **`workflow-land <branch>`** (shared, run in the background by the lead):
  1. Wait for any other landing in the repo.
  2. Rebase the branch onto `main` in its own worktree, which keeps its build.
  3. Run `scripts/check` there and save the log. It is told the branch's last commit that passed
     (or the merge base) and checks only what changed since, so notes landing on `main` don't repeat the tests.
  4. Fast-forward `main` to the tested commit. If `main` has moved, go back to step 2 once, then stop and report.
  5. Remove the worktree and the branch.
- It stops and leaves everything in place on a conflict, a failed check, uncommitted changes, or an agent still
  running in the worktree. Its last lines give the result and the log's path, and its exit code says which it was.

## Stages

1. **The command, in this repo.** Exit: three real branches landed with it here.
   - [x] `scripts/check` from `AGENTS.md`'s lint and tests; `workflow-land`, packaged beside `workflow-lock`.
   - [x] Checked in a scratch repo: each case it stops on, `main` moving once and twice, two landings at once, and
     a result reused and not reused.
   - [x] Three real landings (9746a0a, 530a860, f89d4c7).
   - [x] Deployed by the user.
2. **ky-legal**, which has `up.sh` and lands often. Exit: its lead lands and brings the copy up with the two commands.
   - [x] `up.sh` renamed to `scripts/up`, in ky-bi too. Needs `postgres` from `locks` stage 3.
   - [x] ky-legal's `scripts/check`, and a branch landed there with `workflow-land` (f08a139).
   - [ ] ky-legal's `scripts/up` run for real, after 01:18 on 12-12: it restarts the service, whose 48 unattended hours
     end then.
3. **Tandem**, the hardest case. Exit: a branch with GPU tests lands through it.
   - [x] `scripts/check` takes the card only for its GPU tests (tandem's 9c72aeb).
   - [x] Who writes the follow-up notes the landing chore commits today: the lead, on `main` after the landing (the lead's
     default; a commit of notes repeats no check).
4. **The rest.** Exit: the plan's exit.
   - [x] The other 11 repos have `scripts/check`, and `scripts/up` where a copy runs; one real landing in each
     (`briefs/done/land-s4-repos.md`).
   - [x] `/install-workflow` writes the scripts, and its `check.py` reports repos without them.
   - [x] `LEAD.md`'s landing section cut to the command and what the lead still decides.

## Left open

- Tandem's checks don't compile `apps/tandem`, so a change that breaks only the release build still lands, as before. A
  `cargo xwin check -p tandem` step would close it; tandem's to decide.
- ky-bi's check doesn't run `kybi-api`'s 6 database tests, which its notes didn't list either; ky-bi's to decide.
- dc-utils-extended builds against the dc-utils checkout, and neither check sees a change in the other repo. Its notes
  say to run the build by hand after one.

## Log

- 2026-12-10 15:59 Plan written with the user from another session's proposal.
- 2026-12-10 17:45 Started, at the user's go; stage 1 is in `briefs/done/land-s1.md`. Workers record their own full check with
  `workflow-land --check`, which the landing builds on.
- 2026-12-10 18:07 Stage 1's branch landed with its own `workflow-land` (9746a0a), reusing the worker's recorded pass, so it
  took 3 s. Review had found that Claude Code's lock on a worktree stays after its agent ends, which would have refused
  every finished worker; the command now reads the agent's transcript. An agent stopped by an interruption or a usage
  limit counts as working, so its branch is refused until the agent ends its turn or the lead's session ends.
- 2026-12-10 18:08 `workflow-checkin` still reads quoted text and expired Monitors as background work; `briefs/done/checkin-fields.md`
  has it read the recorded fields as `workflow-land` does. It goes into the same deploy.
- 2026-12-10 18:09 The check-in fix landed (530a860), the second real landing. The third is the notes that name the command,
  with the installed one after the deploy.
- 2026-12-10 18:13 Deployed on jupiter by the user.
- 2026-12-10 18:13 Third real landing (f89d4c7), with the installed command and a rebase onto a `main` that had moved. Stage 1's exit
  is met; stage 2 starts. `AGENTS.md`, `RULES.md` and `LEAD.md` name the command.
- 2026-12-10 18:16 Stage 2 done but for one run. ky-legal's `scripts/check` passed in full in 1 min 35 s (its tests, 159
  frontend tests, the build) and the branch landed with `workflow-land`. `scripts/up` now takes the build lock itself,
  refuses a worktree and waits until both services answer. It ran for real in ky-bi (2fd7375): 28 s, with nothing to
  rebuild. Stage 3 doesn't wait for ky-legal's run.
- 2026-12-10 18:16 Stage 3 started: `briefs/done/land-s3.md`.
- 2026-12-10 18:23 Stage 3 landed in tandem (9c72aeb, its `briefs/done/LAND.md`): the full check took 3 min 34 s and held the card
  for about 3 min in two turns, with 422 native and 482 Wine tests. A game that started without the card's lock makes
  the check fail with its process listed. The lead writes the notes after a landing.
- 2026-12-10 18:24 Stage 4 started: two workers on the repos (`briefs/done/land-s4-repos.md`), a chore on the install skill
  (`briefs/done/land-s4-install.md`). `LEAD.md`'s landing section is cut by the lead once the repos have landed.
- 2026-12-10 18:48 Stage 4 done. All 11 repos landed their `scripts/check` with `workflow-land`; full checks took 22 s (ky-auth)
  to 7 min 22 s (ky-bi). New `scripts/up` in ky-auth, ky-notify, ky-asset-management, ky-commodity-exchange-new and
  ky-components, each run once for real. seer's check failed first: a browser test filled a field before the page had
  changed, which a label added in ky-components that day exposed; fixed in the test (ac37e55).
- 2026-12-10 18:48 ky-components' first `scripts/up` (18:36) broke the running Vite servers of the repos that link it: pages
  failed with `missing_context` while the servers still answered 200, for about 7 minutes. The exchange's notes
  described the fault, but neither the worker nor the lead had read them for this repo. The servers were restarted with
  `node_modules/.vite` deleted, and the script now does that itself (aafbf34). Its search for the servers was tried
  alone; the whole script runs next at that repo's next landing, or when the user says so (review item
  `land-s4-components-up`). After a `scripts/up` on a web app, a 200 isn't enough: open a page.
- 2026-12-10 19:00 ky-components' fixed `scripts/up` ran for real at the user's go (18:58). It restarted the servers of ky-legal,
  ky-bi and the asset console, and named the exchange's, which was started by hand and was restarted by hand. A page
  opened in a headless browser on each of the four without `missing_context`.
- 2026-12-21 22:47 `workflow-land` waits up to 5 min for an agent still ending its turn (`--no-wait`, `WORKFLOW_LAND_WAIT_SECONDS`)
  and ends on a verdict line (`LANDED`, `NOT LANDED (exit N)`, `CHECK PASSED`, `CHECK FAILED`); `briefs/land-wait.md`.
