# Status (2026-12-05 04:30)

## Finished

- 12-05 02:23–04:25 `queue` stages 1–2: a review queue per project (git remote) kept by the hub; sessions post with the `review` tool (mod 0.10.0); the app's home lists it under the questions (swipe right seen, left to the back), with an Open list, 48 h history, answers to decisions, review notifications and quiet hours (23:00–08:00); notifications and the quiet-hours count survive restarts (`briefs/done/queue-s1-hub.md`, `queue-s2-app.md`, `queue-git-followups.md`).
- 12-05 03:30–04:25 `git` stages 1–2: swipe left from a chat (or the branch button) to the repo, read-only: the log as a graph, commits and diffs, uncommitted changes; from an agent's transcript, its worktree (`briefs/done/git-s1-hub.md`, `git-s2-app.md`, screenshot `briefs/done/git-s2-app/31-log-fixed.png`).
- 12-05 03:20 `polish` 24–25: End + new starts a new session in the ended one's folder; a new logo, yours to accept by eye (`briefs/done/polish-end-logo/7-launcher-icon.png`).
- 12-05 00:15–01:15 `global` stages 1–3: roles, hook and skills user-level, shared rules by import, `/install-workflow`; Fable kept for the strategist and escalation (`plans/global.md`).
- 12-04 `notify2` stages 1–3, `spend` stages 1–2, `polish` 1–23, the usage scale fix, and the hub-and-app reflection (`plans/notify2.md`, `spend.md`, `polish.md`, `briefs/done/usage-fable-scale.md`, `reflections/2026-12-03-hub-and-app.md`).
- 11-30–12-03 `hub` and `app` closed, `notify` closed, `desktop` stages 1–3, the forecast after a reset (`plans/`).

## In progress

- Lead: nothing running.
- Workers: none.

## Problems

- 12-05 The Note20's screen timeout was set to 10 min during the queue's app run without its old value being read first; set it back by hand if it matters.
- 12-03 19:03 `main` didn't build for a minute (two landings back to back); fixed in `881ccdf`. 12-02 the disk filled during a landing.

## Next

- `queue` stage 3 after the deploy: the parked branch `worktree-queue-notes` lands (RULES.md, LEAD.md and STATUS.md report through the queue); STATUS.md is cut to In progress, Next and Milestones.
- `global` stage 4 (tandem and keyboard, with you); `notify2` stage 4 once you've had notifications a while; `usage` stage 4's backtest (about 12-06); `desktop` stage 4 from your use.

## Waiting on you

- **Deploy** the hub and usage daemon (push, `nix flake update claude-stuff` in `~/repos/nix`, switch both machines): brings polish 9–25, notify2, spend, the scale fix, the queue and git reading to your hubs. Sessions pick up mod 0.11.0 from this checkout on start or plugin reload. The first deploy posts each standing review notification once more (new ids).
- **The S24** has the APK from `main` at 04:25 (installed over Wi-Fi). Check the polish items, notifications (permission, DND), the notify2 checks in `briefs/done/notify2-s1-background.md`, and after the deploy the queue and the git page (`git`'s exit).
- **The logo** (`polish` 25): yours to accept; changes are numbers in `crates/claude-app/icons/logo.py`.
- Defaults you may change: `notify2` decisions 1, 3–5; `usage` 9; `desktop` 9–11; `git` 5–7; `queue` 17's reading (the morning count is every unseen item, posted only when something was held).
- The worktree `.claude/worktrees/approve-import` has uncommitted changes to the install-workflow skill (`approve.py` new); left as it is.
- Restart Claude sessions in this repo that started before 12-05 00:11 (old agent definitions).

## Milestones

- `queue` review queue: active; stages 1–2 done, stage 3 (notes) waits on the deploy (`plans/queue.md`)
- `git` repo view in the app: active; stages 1–2 done; exit is you on the S24 after the deploy (`plans/git.md`)
- `polish` the app from use: active; items 1–25 done; waits on you (the logo, more items, or done) (`plans/polish.md`)
- `notify2` notifications through the app: active; stages 1–3 done, stage 4 next (`plans/notify2.md`)
- `spend` per-session cost: active; exit is you reading the figures after the deploy (`plans/spend.md`)
- `global` one workflow: active; stages 1–3 done, stage 4 needs you (`plans/global.md`)
- `usage` usage monitor: active; stage 4's backtest waits on readings (`plans/usage.md`)
- `desktop` usage window: active; stage 4 from your use (`plans/desktop.md`)
- `tui` orchestrating TUI: draft, ready to plan with you (`plans/PLAN.md`)
- `hub`, `app` closed 12-03; `notify` closed 11-30; `setup` closed 11-29
