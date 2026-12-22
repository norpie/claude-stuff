# Status (2026-12-22 13:30)

<!-- Finished, Problems and Waiting on you are items in the review queue (RULES.md). -->

## In progress

- `attach` paused at the user's word (handover in the brief, branch `worktree-agent-a88f9d31a45aa85d6`): stage 1 (hub) done, its landing check left; stage 2 part A WIP on `worktree-agent-aa83ed3430797f35b` (5df2cd8; 11 app/hub test failures under load, unchecked); part B waits on the viewer; stage 3 not started (`briefs/attach.md`, `plans/attach.md`).
- `polish`: the image viewer with zoom and pan paused (branch `worktree-agent-a931a767c6b0fe345`, handover in `briefs/viewer.md`): built, landing check and the Note20 check left; the Note20 is unreachable (review item `note20`).
- `usage` stage 9 landed: `usage_now`'s spend/normal/hold answer, on jupiter since 12-10 (`briefs/done/usage-advice.md`).
- `polish` 31–39 landed, on jupiter since 12-10 14:18; mars unchecked; 40–42 landed, 41 and 42 not deployed (`plans/polish.md`).

- `usage` promotion spans landed (35efb81): the holiday half-rate span to 2027-01-04 00:00Z is in the predictor; needs the daemon rebuilt and restarted (`briefs/done/usage-promo.md`).

- Workflow automation from the 12-15 to 12-21 reflection (23:05): `land-wait`, `bash-hook` (warn mode), `checkin-holder` landed (`briefs/done/`); deployed and registered in `settings.json` 12-22 (warn mode); next: report `workflow-hook-stats` after a few days, then shorten the `RULES.md` rules the hook replaces.

- `orchestrator` started 14:07: stage 1 `workflow-slots` landed (763a2e5, needs the nix rebuild; `briefs/done/slots.md`); stage 2 next; the reset burn plan waits on your pass through the `reset-<repo>` review items (`plans/orchestrator.md`).

- `locks` stage 4, FIFO waiters, landed (d932629; needs the nix rebuild, `briefs/done/lock-fifo.md`).

- `lockview` stage 6 landed (756bbbb): the queue order in the hub, TUI and app; needs your deploy of the hub and both clients (`briefs/done/lockview-order.md`).

## Next

- `midturn` landed (31b1de5, mod 0.15.0): hub prompts reach a running turn. Left open: `history.rs` `row_from_line` skips the folded prompt's attachment row, and a typed prompt shows twice in the hub (`briefs/done/midturn-prompts.md`).
- `locks`: on 12-17, count the timing runs a build spoiled since 12-10 and the repo each came from, then close it (`plans/locks.md`, stage 3).
- `usage` stage 4: the spread, too narrow in both windows; the 12 h prior is tested on window C after 12-16 23:00Z (`briefs/usage-backtest.md`).
- `timing-tests` follow-up: `claude-app::hubs a_hub_restart_neither_reposts_nor_cancels_a_standing_review` failed once under load (`plans/parity.md` 16:03), the 300–500 ms login timeout in the other test hubs, and the dropped-login race that may force a client to pair again, and two `claude-tui::git` paging tests that take about a minute and time out at 120 s under load (`briefs/done/timing-tests.md`).
- `polish` 43 and 44 landed (8a01bd8): 44 caps the hub's login snapshot at 2 MiB of rows; needs your switch (`briefs/done/polish-44.md`).
- Reflection 12-12 to 12-15 landed (86b9067): new rules, `workflow-tmux`, the checkin wait fix and the hub's shared-session end fix; `workflow-tmux` and the hub fix need your switch. Left open: naming the process on each batch, a mod change (`briefs/done/hub-shared-session-end.md`).
- `polish`: focus jumping to Back when a keyboard connects, and the small desktop usage window (`plans/polish.md`, Left open).

- `workflow-checkin` prints `No such file` for each new `cpu.<pid>.<ticks>` file: in `read -r … <"$sfile" 2>/dev/null` (checkin.sh, near line 240) the redirect error prints before `2>/dev/null` applies; write `2>/dev/null <"$sfile"` or test `-e` first. Harmless; fix next.

## Milestones

- `attach` files on queue items: paused; stage 1 (hub) done on its branch (`plans/attach.md`)
- `orchestrator` slots across repos and a session that hands them out: active; stage 1 landed (`plans/orchestrator.md`)
- `redesign` closed 12-22 (`plans/redesign.md`)
- `lockview` locks and landings in the app and TUI: active; stages 1–4 landed, deployed 12-22, the live run is left (`plans/lockview.md`)
- `locks` one lock for the whole machine: active; its exit is met, the week's count is left (`plans/locks.md`)
- `land` the same landing steps in every repo: active; only ky-legal's `scripts/up` run is left, waits on ky-legal's other work (`plans/land.md`)
- `polish` the app, TUI, notifications and usage window from use: active; items 1–44 done (`plans/polish.md`)
- `usage` usage monitor: active; stages 4 and 9; stage 4: beats linear at +6 h and +24 h, not at reset (`plans/usage.md`)
- `parity` closed 12-13; `dictation` closed 12-10; `tui`, `notify2`, `global`, `desktop` closed 12-09; `patch`, `queue` closed 12-08; `git`, `spend` closed 12-06; `hub`, `app` closed 12-03; `notify` closed 11-30; `setup` closed 11-29
