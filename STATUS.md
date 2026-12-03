# Status (2026-12-03 18:40)

## Finished

- 12-03 18:39 `hub` stage 2: clients over pinned TLS, `claude-hub pair` with a QR code, rotating tokens, revoke, catch-up; the client library builds for Android (`briefs/done/hub-s2-clients.md`).
- 12-03 18:06 `hub` stage 1: `claude-hub serve` and `watch`, and the mod in `plugins/hub/`; sessions and subagents show live and survive a mod reload (`briefs/done/hub-s1-read-side.md`).
- 12-03 17:48 `app` stage 1: a signed APK from `nix develop .#android -c claude-app-apk`, running on your phone (`briefs/done/app-s1-android.md`).
- 12-03 16:52 Hub probe: all four mod API questions answered yes, with a 30 s cap on every fetch; folded into `investigations/APP_HUB.md` (`briefs/done/hub-probe.md`).
- 12-03 10:02 Forecast after a reset: the spread's past-week errors bounded (±1370 → ±52 on tonight's data); the app's forecast stops at 100%.
- 12-02 22:32 `desktop` stage 3 in the repo: the app in the `claude-usage` package, the waybar click, the Hyprland rule (`briefs/done/desktop-s3-packaging.md`).
- 12-02 22:20 `desktop` stage 2: `claude-usage-app`, the window as a Tauri app, live updates, `--toggle` (`briefs/done/desktop-s2-app.md`).
- 12-02 21:42 `desktop` stage 1: the window's data (`claude_usage::view`) and the design page (`design/usage-window/`).
- 12-02 21:31 `desktop` planned with the user (`plans/desktop.md`); `usage` stages 5 and 8 closed.
- 12-02 Workflow: notes synced from tandem; milestones by id with needs instead of an order; this file reshaped.
- 12-02 13:54 Workers, investigators and strategists may start only `chore` and `triage` (checked live); worktrees from local HEAD.
- 12-02 13:42 Global `settings.json`, `CLAUDE.md` (now with commit rules) and output styles kept in `claude-config/`.
- 12-01 15:28 Investigation written up: a phone app hub over the mod API (`investigations/`).
- 11-30 17:02 `claude-notify` sends no automatic notifications by default.
- 11-30 16:51 The self-compact plugin replaces the old `claude-compact` scripts; installed on jupiter.
- 11-30 16:40 `notify` closed: questions on the phone, answers back into working and idle sessions.

## In progress

- Lead: nothing running; `desktop` stage 3 waits on your switch.
- 18:40 Worker: `app` stage 2, pairing and the board (`briefs/app-s2-board.md`).
- 18:40 Worker: `hub` stage 3, questions answered from a client (`briefs/hub-s3-questions.md`).

## Problems

- 12-02 The disk filled during the stage 2 landing; you cleared space, and the tests then passed on `main`.

## Next

- `app` stage 3 (transcripts and the inbox), after both.
- `usage` stage 4: the backtest, once the readings are in (about 12-06).
- `desktop` stage 4: whatever you want changed once you've used the window.

## Waiting on you

- Push this repo; in `~/repos/nix` update the `claude-stuff` input and switch mars and jupiter (the window
  rule, `1006a0a`, and dark GTK for every host, `09c4ce5`, are committed there). Then reload waybar; on jupiter add `"on-click": "claude-usage-app --toggle"`
  to `custom/claude` in `~/.config/waybar/config.jsonc` (done on mars).
- Decision 9 in `plans/usage.md` is a default you may change.
- `desktop`: Tauri with a web frontend, and Claude's palette (decisions 9–11 in `plans/desktop.md`) are defaults.

## Milestones

- `usage` usage monitor and waybar: active; only stage 4's backtest is left, waiting on readings (`plans/usage.md`)
- `desktop` usage window: active; stage 3 waits on your switch, then stage 4 (polish from use) (`plans/desktop.md`)
- `hub` session hub: active; stage 3, questions (`plans/hub.md`)
- `app` phone app: active; stage 2, pairing and the board (`plans/app.md`)
- `tui` orchestrating TUI: draft, needs `hub` (`plans/PLAN.md`)
- `notify` notifications to the phone: closed 11-30 (`plans/notify.md`)
- `setup` workflow and workspace: closed 11-29
