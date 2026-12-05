# Status (2026-12-05 04:26)

## Finished

- 12-05 04:25 Follow-ups to `queue` and `git`: review notifications survive a hub restart without repeats, the quiet-hours count survives an app restart, the git log refreshes on coming back, the graph's lanes close up (`briefs/done/queue-git-followups.md`).
- 12-05 03:55 `git` stage 2: swipe left from a chat (or the branch button) to the repo: the log drawn as a graph, commits and their diffs, the uncommitted changes; from an agent's transcript, its worktree; checked on the Note20 (`briefs/done/git-s2-app.md`, `briefs/done/git-s2-app/31-log-fixed.png`).
- 12-05 03:30 `git` stage 1: the hub reads a session's or agent's repo read-only (log as a graph, commits, uncommitted changes, diffs); mod 0.11.0 sends agents' folders (`briefs/done/git-s1-hub.md`).
- 12-05 03:20 `polish` 24–25: End + new ends a session and starts a new one in its folder; a new logo (nine rays and two necked worker splotches, white on terracotta) for the launcher and the home title; yours to accept by eye (`briefs/done/polish-end-logo/7-launcher-icon.png`).
- 12-05 02:57 `queue` stage 2: the app's home has a review section under the questions (swipe right seen, left to the back), an Open list, 48 h history, answers to decisions, review notifications and quiet hours on the phone (23:00–08:00); checked on the Note20 (`briefs/done/queue-s2-app.md`).
- 12-05 02:23 `queue` stage 1: the hub keeps a review queue per project (git remote) on disk; sessions post and read it with the `review` tool (mod 0.10.0), clients mark, reorder and answer; checked on a temp hub (`briefs/done/queue-s1-hub.md`).
- 12-05 01:15 `global`: Fable is for the strategist and for escalation; `investigator` runs on Opus, `investigator-fable` takes what it can't finish, `strategist-opus` replaces `strategist-fallback` (`plans/global.md`).
- 12-05 00:15 `global` stage 1: the roles, the spawn hook and `/reflect` are user-level, linked from `claude-config/`; `strategist-fallback` added; `workflow-checkin` and `workflow-lock` packaged (`plans/global.md`).
- 12-04 20:56 `usage`: the daemon's elsewhere fit walked its scales down; Fable's had reached 1/100 of the right value, so its limit read 99% "elsewhere" and a session's Fable share near 0. Fixed; your forecasts move after the deploy (Fable at reset 56% → 70%) (`briefs/done/usage-fable-scale.md`).
- 12-04 20:28–20:43 `spend` stages 1–2: the hub works out each session's and agent's share of the weekly limits; the app's session header shows Context and Plan side by side (B), the tree each agent's share, and the usage bars here and in the window an even-pace mark (`briefs/done/spend-s1-data.md`, `spend-s2-app.md`).
- 12-04 20:27 `notify2` stage 3: Android notifications for questions (answer buttons and a reply field), turn ends and `notify`, with the screen off on the Note20; a bell in the session header watches it (`briefs/done/notify2-s3-app.md`).
- 12-04 19:43 `notify2` stage 2: the hub sends notifications (questions, turn ends in watched or phone-prompted sessions, Claude's `notify`) and withdraws them when settled (`briefs/done/notify2-s2-hub.md`).
- 12-04 18:23–19:52 `polish` items 14–23: images as thumbnails, repeats show, unreachable hubs, sent commands as events, finished agents fold, busy after a reconnect, `/clear`, thumbnails, abort stops its Bash, End a session; `/compact`'s summary (`briefs/done/polish-app.md`, `polish-hub.md`).
- 12-04 01:10–12:21 `polish` items 1–13: the agent tree with context and tokens, projects and resume, images in a prompt, the `/` menu, who each message is from, and smaller fixes (`plans/polish.md`).
- 12-04 11:01 Reflection on the hub and app session landed with its rules: workers spec stages and hand three or more coding steps to a Sonnet `coder`; usage is held back only against the headroom, not the forecast alone (`reflections/2026-12-03-hub-and-app.md`).
- 12-04 02:44 `notify2` stage 1: the app holds its hub links in the background with a foreground service and the battery exemption; an hour screen-off on the Note20 with events within a second (`briefs/done/notify2-s1-background.md`).
- 12-03 16:52–23:50 `hub` and `app` built and closed: you prefer the app to Remote Control (`plans/hub.md`, `plans/app.md`).
- 12-03 10:02 Forecast after a reset: the spread's past-week errors bounded (±1370 → ±52 on tonight's data); the app's forecast stops at 100%.
- 12-02 `desktop` stages 1–3: the usage window as a Tauri app in the `claude-usage` package, the waybar click, the Hyprland rule (`plans/desktop.md`).
- 11-30–12-02 `notify` closed; the hub investigation; workflow notes synced from tandem, global config in `claude-config/`.

## In progress

- Lead: nothing running.
- Workers: none.

## Problems

- 12-03 19:03 `main` didn't build for a minute: app stage 2 landed after hub stage 3 added a field its tests build by hand; fixed in `881ccdf`.
- 12-02 The disk filled during the stage 2 landing; you cleared space, and the tests then passed on `main`.

## Next

- `global` stage 4: converting tandem and keyboard with `/install-workflow`, with you going through their local rules.
- `notify2` stage 4, switching over from `claude-notify`, once you've had the notifications on the S24 a while.
- `usage` stage 4: the backtest, once the readings are in (about 12-06).
- `desktop` stage 4: whatever you want changed once you've used the window.

## Waiting on you

- Deploy the hub and the usage daemon again for polish 9–23, notify2 stage 2, spend, the scale fix, the queue's hub and git reading (push, `nix flake update claude-stuff` in `~/repos/nix`, switch both machines); your service runs 3, 5 and 7. Sessions pick up mod 0.11.0 from this checkout when they start or reload plugins. Until then the app's new parts (thumbnails, End, busy after reconnect, notifications) aren't offered by your hubs, and the usage window has no even-pace mark.
- The APK from `main` at 04:27 (the review queue, End + new, the new logo, the git page, the follow-ups; before them, notifications and header B) is on your S24 (installed over Wi-Fi). The queue and the git page show once your hubs are deployed. Check: the polish items, notification permission and Do Not Disturb (DND hid them on the Note20), and the notify2 checks in `briefs/done/notify2-s1-background.md` ("What the user should check on the S24": the battery prompt, no crash on start, a while screen-off).
- `notify2` decisions 1, 3–5 (the exit, what notifies, withdrawal, `claude-notify`'s fate) are defaults.
- Decision 9 in `plans/usage.md` is a default you may change.
- Restart Claude sessions in this repo that started before 12-05 00:11: they hold the old agent definitions, so their workers aren't limited to coder, chore and triage.
- `desktop`: Tauri with a web frontend, and Claude's palette (decisions 9–11 in `plans/desktop.md`) are defaults.

- The worktree `.claude/worktrees/approve-import` has uncommitted changes to the install-workflow skill (`approve.py` new); left as it is until you say.

- `queue` stage 3 is written on the parked branch `worktree-queue-notes` (RULES.md, LEAD.md and STATUS.md report through the queue). It lands once your hubs run the queue (the deploy above); then STATUS.md is cut to In progress, Next and Milestones, and everything else becomes queue items.

## Milestones

- `usage` usage monitor and waybar: active; only stage 4's backtest is left, waiting on readings (`plans/usage.md`)
- `desktop` usage window: active; stages 1–3 done, stage 4 (polish from use) next (`plans/desktop.md`)
- `hub` session hub: closed 12-03 (`plans/hub.md`)
- `app` phone app: closed 12-03 (`plans/app.md`)
- `notify2` notifications through the app: active; stages 1–3 done (S24 checks wait on you), stage 4 next (`plans/notify2.md`)
- `polish` the app from use: active; items 1–23 done; open bits in its log; items 1–25 done; the logo waits on your look; waits on you to call it done or add more (`plans/polish.md`)
- `spend` expected usage and per-session cost: active; stages 1–2 done; its exit is you reading the figures on the phone and in the window after the deploy (`plans/spend.md`)
- `queue` review queue in the hub and app: active, stages 1–2 (hub, app) done; stage 3 (notes) waits on the deploy (`plans/queue.md`)
- `git` read-only git log and diffs in the app: active, stages 1–2 done; its exit is you on the S24 after the deploy; decisions 5–7 defaults (`plans/git.md`)
- `global` one workflow for every repo: active; stages 1–3 done (user-level roles, shared rules by import, `/install-workflow`); stage 4 (tandem and keyboard) needs you (`plans/global.md`)
- `tui` orchestrating TUI: draft, ready to plan now `hub` is closed (`plans/PLAN.md`)
- `notify` notifications to the phone: closed 11-30 (`plans/notify.md`)
- `setup` workflow and workspace: closed 11-29
