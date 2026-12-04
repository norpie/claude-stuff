# Status (2026-12-04 11:55)

## Finished

- 12-04 11:41 `polish` items 3, 5, 7: projects and resume on the new-session screen, images in a prompt, the `/` menu; checked on the Note20 (`briefs/done/polish-sessions.md`).
- 12-04 11:01 Reflection on the hub and app session landed with its rules: workers spec stages and hand three or more coding steps to a Sonnet `coder`; usage is held back only against the headroom, not the forecast alone (`reflections/2026-12-03-hub-and-app.md`).
- 12-04 02:44 `notify2` stage 1: the app holds its hub links in the background with a foreground service and the battery exemption; an hour screen-off on the Note20 with events within a second (`briefs/done/notify2-s1-background.md`).
- 12-04 01:41 `polish` items 2, 6: the agent tree screen, every agent's context, tokens and run time, the lead's context against autocompact (`briefs/done/polish-agents.md`). Your sessions pick up mod 0.4.0 from this checkout; the hub service needs the nix update to show the figures.
- 12-04 01:10 `polish` items 1, 4, 8: hint text out, no scrollbars, queued prompt shown once (`briefs/done/polish-quick.md`).
- 12-03 23:50 `hub` and `app` closed: you prefer the app to Remote Control (`plans/hub.md`, `plans/app.md`).
- 12-03 16:52–22:13 `hub` stages 1–8 and `app` stages 1–4: the hub, pairing, transcripts, questions, actions, history, starting sessions and usage on the phone (briefs in `briefs/done/hub-s*.md`, `app-s*.md`).
- 12-03 10:02 Forecast after a reset: the spread's past-week errors bounded (±1370 → ±52 on tonight's data); the app's forecast stops at 100%.
- 12-02 `desktop` stages 1–3: the usage window as a Tauri app in the `claude-usage` package, the waybar click, the Hyprland rule (`plans/desktop.md`).
- 12-02 Workflow: notes synced from tandem, milestones by id with needs; workers may start only `chore` and `triage`; global config kept in `claude-config/`.
- 12-01 Investigation written up: a phone app hub over the mod API (`investigations/`).
- 11-30 `notify` closed; no automatic notifications by default; the self-compact plugin installed on jupiter.

## In progress

- Lead: nothing running.
- Workers: `polish` items 9–11 (empty tree, agents' states, who is speaking), from 11:55 (`briefs/polish-agents2.md`).

## Problems

- 12-03 19:03 `main` didn't build for a minute: app stage 2 landed after hub stage 3 added a field its tests build by hand; fixed in `881ccdf`.
- 12-02 The disk filled during the stage 2 landing; you cleared space, and the tests then passed on `main`.

## Next

- `usage` stage 4: the backtest, once the readings are in (about 12-06).
- `desktop` stage 4: whatever you want changed once you've used the window.

## Waiting on you

- Deploy the hub: push this repo, `nix flake update claude-stuff` in `~/repos/nix`, switch both machines. Until then your hub service lacks the context and token figures, projects and resume, images and the `/` list. Sessions pick up mod 0.5.0 from this checkout when they start or reload plugins.
- Install the APK built from `main` at 11:41 on the S24 (unplug the Note20 first so adb doesn't pick it, then `nix develop .#android -c claude-app-install`). Check: the polish items, and the notify2 checks in `briefs/done/notify2-s1-background.md` ("What the user should check on the S24": the battery prompt, no crash on start, a while screen-off). notify2 stage 2 waits on those.
- `notify2` decisions 1, 3–5 (the exit, what notifies, withdrawal, `claude-notify`'s fate) are defaults.
- Decision 9 in `plans/usage.md` is a default you may change.
- `desktop`: Tauri with a web frontend, and Claude's palette (decisions 9–11 in `plans/desktop.md`) are defaults.

## Milestones

- `usage` usage monitor and waybar: active; only stage 4's backtest is left, waiting on readings (`plans/usage.md`)
- `desktop` usage window: active; stages 1–3 done, stage 4 (polish from use) next (`plans/desktop.md`)
- `hub` session hub: closed 12-03 (`plans/hub.md`)
- `app` phone app: closed 12-03 (`plans/app.md`)
- `notify2` notifications through the app: active; stage 1 done on the Note20, the S24 checks wait on you (`plans/notify2.md`)
- `polish` the app from use: active; items 1–8 done; 9–11 in progress (`plans/polish.md`)
- `tui` orchestrating TUI: draft, ready to plan now `hub` is closed (`plans/PLAN.md`)
- `notify` notifications to the phone: closed 11-30 (`plans/notify.md`)
- `setup` workflow and workspace: closed 11-29
