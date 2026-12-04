# Status (2026-12-04 20:28)

## Finished

- 12-04 20:28 `spend` stage 1: the hub sends each session's and agent's share of the weekly limits (own and with everything under it); the usage window's weekly bars have an even-pace mark (`briefs/done/spend-s1-data.md`).
- 12-04 20:27 `notify2` stage 3: Android notifications for questions (answer buttons and a reply field), turn ends and `notify`, with the screen off on the Note20; a bell in the session header watches it (`briefs/done/notify2-s3-app.md`).
- 12-04 19:52 `polish` item 23: images Claude reads or sends show as thumbnails in the app (`briefs/done/polish-images.md`).
- 12-04 19:43 `notify2` stage 2: the hub sends notifications (questions, turn ends in watched or phone-prompted sessions, Claude's `notify`) and withdraws them when settled (`briefs/done/notify2-s2-hub.md`).
- 12-04 18:23–19:15 `polish` items 14–22: repeats show, unreachable hubs, sent commands as events, finished agents fold, busy after a reconnect, `/clear`, thumbnails, abort stops its Bash, End a session; `/compact`'s summary (`briefs/done/polish-app.md`, `polish-hub.md`).
- 12-04 12:21 `polish` items 9–13: no `null`, resumed agents show running, who each message is from, one back chain, an agent's own compaction point; image chips (`briefs/done/polish-agents2.md`).
- 12-04 01:10–11:41 `polish` items 1–8: hint text out, no scrollbars, the queued prompt once, the agent tree with context and tokens, the lead's context, projects and resume, images in a prompt, the `/` menu (`briefs/done/polish-quick.md`, `polish-agents.md`, `polish-sessions.md`).
- 12-04 11:01 Reflection on the hub and app session landed with its rules: workers spec stages and hand three or more coding steps to a Sonnet `coder`; usage is held back only against the headroom, not the forecast alone (`reflections/2026-12-03-hub-and-app.md`).
- 12-04 02:44 `notify2` stage 1: the app holds its hub links in the background with a foreground service and the battery exemption; an hour screen-off on the Note20 with events within a second (`briefs/done/notify2-s1-background.md`).
- 12-03 23:50 `hub` and `app` closed: you prefer the app to Remote Control (`plans/hub.md`, `plans/app.md`).
- 12-03 16:52–22:13 `hub` stages 1–8 and `app` stages 1–4: the hub, pairing, transcripts, questions, actions, history, starting sessions and usage on the phone (briefs in `briefs/done/hub-s*.md`, `app-s*.md`).
- 12-03 10:02 Forecast after a reset: the spread's past-week errors bounded (±1370 → ±52 on tonight's data); the app's forecast stops at 100%.
- 12-02 `desktop` stages 1–3: the usage window as a Tauri app in the `claude-usage` package, the waybar click, the Hyprland rule (`plans/desktop.md`).
- 12-02 Workflow: notes synced from tandem, milestones by id with needs; workers may start only `chore` and `triage`; global config kept in `claude-config/`.
- 12-01 Investigation written up: a phone app hub over the mod API (`investigations/`).
- 11-30 `notify` closed; no automatic notifications by default; the self-compact plugin installed on jupiter.

## In progress

- Lead: nothing running.
- Workers: `spend` stage 2, the app (`briefs/spend-s2-app.md`), from 20:31.

## Problems

- 12-03 19:03 `main` didn't build for a minute: app stage 2 landed after hub stage 3 added a field its tests build by hand; fixed in `881ccdf`.
- 12-02 The disk filled during the stage 2 landing; you cleared space, and the tests then passed on `main`.

## Next

- `notify2` stage 4, switching over from `claude-notify`, once you've had the notifications on the S24 a while.
- `usage` stage 4: the backtest, once the readings are in (about 12-06).
- `desktop` stage 4: whatever you want changed once you've used the window.

## Waiting on you

- Deploy the hub again for polish 9–23, notify2 stage 2 and spend stage 1 (push, `nix flake update claude-stuff` in `~/repos/nix`, switch both machines); your service runs 3, 5 and 7. Sessions pick up mod 0.9.0 from this checkout when they start or reload plugins. Until then the app's new parts (thumbnails, End, busy after reconnect, notifications) aren't offered by your hubs, and the usage window has no even-pace mark.
- The APK from `main` at 20:28 (notifications) is on your S24 (installed over Wi-Fi). Check: the polish items, notification permission and Do Not Disturb (DND hid them on the Note20), and the notify2 checks in `briefs/done/notify2-s1-background.md` ("What the user should check on the S24": the battery prompt, no crash on start, a while screen-off).
- `notify2` decisions 1, 3–5 (the exit, what notifies, withdrawal, `claude-notify`'s fate) are defaults.
- Decision 9 in `plans/usage.md` is a default you may change.
- `desktop`: Tauri with a web frontend, and Claude's palette (decisions 9–11 in `plans/desktop.md`) are defaults.

## Milestones

- `usage` usage monitor and waybar: active; only stage 4's backtest is left, waiting on readings (`plans/usage.md`)
- `desktop` usage window: active; stages 1–3 done, stage 4 (polish from use) next (`plans/desktop.md`)
- `hub` session hub: closed 12-03 (`plans/hub.md`)
- `app` phone app: closed 12-03 (`plans/app.md`)
- `notify2` notifications through the app: active; stages 1–3 done (S24 checks wait on you), stage 4 next (`plans/notify2.md`)
- `polish` the app from use: active; items 1–23 done; open bits in its log; waits on you to call it done or add more (`plans/polish.md`)
- `spend` expected usage and per-session cost: active; stage 1 done, stage 2 (the app) in progress (`plans/PLAN.md`)
- `tui` orchestrating TUI: draft, ready to plan now `hub` is closed (`plans/PLAN.md`)
- `notify` notifications to the phone: closed 11-30 (`plans/notify.md`)
- `setup` workflow and workspace: closed 11-29
