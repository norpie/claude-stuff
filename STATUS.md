# Status (2026-12-03 23:50)

## Finished

- 12-04 02:44 `notify2` stage 1: the app holds its hub links in the background with a foreground service and the battery exemption; an hour screen-off on the Note20 with events within a second (`briefs/done/notify2-s1-background.md`).
- 12-04 01:41 `polish` items 2, 6: the agent tree screen, every agent's context, tokens and run time, the lead's context against autocompact (`briefs/done/polish-agents.md`). Your sessions pick up mod 0.4.0 from this checkout; the hub service needs the nix update to show the figures.
- 12-04 01:10 `polish` items 1, 4, 8: hint text out, no scrollbars, queued prompt shown once (`briefs/done/polish-quick.md`).
- 12-03 23:50 `hub` and `app` closed: you prefer the app to Remote Control (`plans/hub.md`, `plans/app.md`).
- 12-03 22:13 `app` stage 4 done with the usage screen: the home line and the desktop window's figures and chart on the phone (`briefs/done/app-s4-usage.md`).
- 12-03 21:55 `app` stage 4's new-session screen: browse or make a folder, pick model and agent, start from the phone (`briefs/done/app-s4-start.md`).
- 12-03 21:49 `hub` stage 8: usage figures to clients; the hub accepts the trust dialog for its own starts (`briefs/done/hub-s8-usage.md`).
- 12-03 21:28 `hub` stage 7: list and create folders under roots, start `claude` with a model and agent in the hub's tmux session (`briefs/done/hub-s7-start.md`).
- 12-03 21:18 `app` stage 4's history: transcripts scroll back to their first row, subagents too (`briefs/done/app-s4-history.md`).
- 12-03 20:54 `hub` stage 6: older transcript pages read from the session files on request (`briefs/done/hub-s6-history.md`).
- 12-03 20:32 `app` stage 4's actions: prompt, stop and notes to subagents from the phone, with each command's state (`briefs/done/app-s4-actions.md`).
- 12-03 20:14 `hub` stage 5: prompt, abort and a note to a subagent from a client; abort leaves a running tool going in the background (`briefs/done/hub-s5-actions.md`).
- 12-03 19:42 `app` stage 3, the first usable version: transcripts, the inbox, answering in the transcript, notification taps opening the session (`briefs/done/app-s3-transcripts.md`).
- 12-03 19:26 `hub` stage 4: the nix package and `services.claude-hub`; clients learn the hub's current addresses on login and notice a dead link in ~25 s (`briefs/done/hub-s4-packaging.md`). The mod is enabled in `claude-config/settings.json` (`12a5fad`); `~/repos/nix` runs the service on both machines (`63b3a66` there).
- 12-03 19:04 `app` stage 2: pairing by QR or paste and the live board of sessions and agents, checked on your phone but for a camera scan (`briefs/done/app-s2-board.md`).
- 12-03 19:04 `hub` stage 3: questions answered from any client, raced against the terminal, late answers refused (`briefs/done/hub-s3-questions.md`).
- 12-03 18:39 `hub` stage 2: clients over pinned TLS, `claude-hub pair` with a QR code, rotating tokens, revoke, catch-up; the client library builds for Android (`briefs/done/hub-s2-clients.md`).
- 12-03 18:06 `hub` stage 1: `claude-hub serve` and `watch`, and the mod in `plugins/hub/`; sessions and subagents show live and survive a mod reload (`briefs/done/hub-s1-read-side.md`).
- 12-03 17:48 `app` stage 1: a signed APK from `nix develop .#android -c claude-app-apk`, running on your phone (`briefs/done/app-s1-android.md`).
- 12-03 16:52 Hub probe: all four mod API questions answered yes, with a 30 s cap on every fetch; folded into `investigations/APP_HUB.md` (`briefs/done/hub-probe.md`).
- 12-03 10:02 Forecast after a reset: the spread's past-week errors bounded (±1370 → ±52 on tonight's data); the app's forecast stops at 100%.
- 12-02 `desktop` stages 1–3: the usage window as a Tauri app in the `claude-usage` package, the waybar click, the Hyprland rule (`plans/desktop.md`).
- 12-02 Workflow: notes synced from tandem, milestones by id with needs; workers may start only `chore` and `triage`; global config kept in `claude-config/`.
- 12-01 Investigation written up: a phone app hub over the mod API (`investigations/`).
- 11-30 `notify` closed; no automatic notifications by default; the self-compact plugin installed on jupiter.

## In progress

- Lead: nothing running.
- Workers: none.

## Problems

- 12-03 19:03 `main` didn't build for a minute: app stage 2 landed after hub stage 3 added a field its tests build by hand; fixed in `881ccdf`.
- 12-02 The disk filled during the stage 2 landing; you cleared space, and the tests then passed on `main`.

## Next

- `usage` stage 4: the backtest, once the readings are in (about 12-06).
- `desktop` stage 4: whatever you want changed once you've used the window.

## Waiting on you

- Install the APK built from `main` at 02:45 on the S24 (`adb disconnect 192.168.1.19:5555` first so the Note20 isn't picked, then `nix develop .#android -c claude-app-install`) and run the checks in `briefs/done/notify2-s1-background.md` ("What the user should check on the S24"): allow the battery prompt, no crash on start, a while screen-off. Stage 2 waits on that.
- `notify2` decisions 1, 3–5 (the exit, what notifies, withdrawal, `claude-notify`'s fate) are defaults.
- Decision 9 in `plans/usage.md` is a default you may change.
- `desktop`: Tauri with a web frontend, and Claude's palette (decisions 9–11 in `plans/desktop.md`) are defaults.

## Milestones

- `usage` usage monitor and waybar: active; only stage 4's backtest is left, waiting on readings (`plans/usage.md`)
- `desktop` usage window: active; stages 1–3 done, stage 4 (polish from use) next (`plans/desktop.md`)
- `hub` session hub: closed 12-03 (`plans/hub.md`)
- `app` phone app: closed 12-03 (`plans/app.md`)
- `notify2` notifications through the app: active; stage 1 done on the Note20, the S24 checks wait on you (`plans/notify2.md`)
- `polish` the app from use: active; items 1, 2, 4, 6, 8 done; 3, 5, 7 held while usage runs above pace (107% expected at the 12-10 reset) (`plans/polish.md`)
- `tui` orchestrating TUI: draft, ready to plan now `hub` is closed (`plans/PLAN.md`)
- `notify` notifications to the phone: closed 11-30 (`plans/notify.md`)
- `setup` workflow and workspace: closed 11-29
