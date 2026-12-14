# Status (2026-12-14 19:39)

<!-- Finished, Problems and Waiting on you are items in the review queue (RULES.md). -->

## In progress

- `lockview` stages 1–4 landed (1d88a68); stage 5's live run waits on your deploy (review item `deploy`).
- `usage` stage 9 landed: `usage_now`'s spend/normal/hold answer, on jupiter since 12-10 (`briefs/done/usage-advice.md`).
- `polish` 31–39 landed, on jupiter since 12-10 14:18; mars unchecked; 40–42 landed, 41 and 42 not deployed (`plans/polish.md`).

## Next

- `land` stage 2's last step: run ky-legal's `scripts/up` after 01:18 on 12-12, when its 48 unattended hours end.
- `locks`: on 12-17, count the timing runs a build spoiled since 12-10 and the repo each came from, then close it (`plans/locks.md`, stage 3).
- `usage` stage 4: the spread, too narrow in both windows; the 12 h prior is tested on window C after 12-16 23:00Z (`briefs/usage-backtest.md`).
- `timing-tests` follow-up: `claude-app::hubs a_hub_restart_neither_reposts_nor_cancels_a_standing_review` failed once under load (`plans/parity.md` 16:03), the 300–500 ms login timeout in the other test hubs, and the dropped-login race that may force a client to pair again, and two `claude-tui::git` paging tests that take about a minute and time out at 120 s under load (`briefs/done/timing-tests.md`).
- `polish` 43 to a worker, 20:36: done agents folded, working ones first at every level of the tree (`briefs/polish-43.md`).
- `polish` 44 to a worker, 20:51: no client can connect, the hub's snapshot is 17.2 MB against a 16 MiB frame limit (`briefs/polish-44.md`).
- `polish`: focus jumping to Back when a keyboard connects, and the small desktop usage window (`plans/polish.md`, Left open).

## Milestones

- `redesign` one integrated TUI: active; all six stages landed (4f1abf3); waits on your day of use (`plans/redesign.md`)
- `lockview` locks and landings in the app and TUI: active; stages 1–4 landed, waits on your deploy for the live run (`plans/lockview.md`)
- `locks` one lock for the whole machine: active; its exit is met, the week's count is left (`plans/locks.md`)
- `land` the same landing steps in every repo: active; only ky-legal's `scripts/up` run is left, after 01:18 on 12-12 (`plans/land.md`)
- `polish` the app, TUI, notifications and usage window from use: active; items 1–42 done, 43 and 44 running (`plans/polish.md`)
- `usage` usage monitor: active; stages 4 and 9; stage 4: beats linear at +6 h and +24 h, not at reset (`plans/usage.md`)
- `parity` closed 12-13; `dictation` closed 12-10; `tui`, `notify2`, `global`, `desktop` closed 12-09; `patch`, `queue` closed 12-08; `git`, `spend` closed 12-06; `hub`, `app` closed 12-03; `notify` closed 11-30; `setup` closed 11-29
