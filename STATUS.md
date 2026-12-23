# Status (2026-12-23 14:50)

<!-- Finished, Problems and Waiting on you are items in the review queue (RULES.md). -->

## In progress

- `tui-start-nix` landed 14:40 (7871d1e, `briefs/done/tui-start-nix.md`): the start form lost its focus when tuidom reran a block on an unchanged value; `nav::steady` fixes the form, other views unchecked (a tuidom fix would cover them).
- Started 14:50: `orchestrator` stage 7, the pinned orchestrator row in the app and TUI (`briefs/orchestrator-row.md`); a look point for you.
- `orchestrator` stage 6 landed 14:50 (dac9fe5, `briefs/done/orchestrator-hub.md`): the hub starts one orchestrator per machine and marks it; needs the deploy.
- `orchestrator` stage 4 landed 14:26 (ac064ef, `briefs/done/orchestrator-lead.md`): `workflow-lead start <repo>`, one live start in a scratch repo; needs your switch.
- `notes` stage 2 landed 14:26 (ac064ef, `briefs/done/notes-layout.md`): `workflow-notes`, the global rules import and start hooks; stage 3, the migration, waits for your switch.
- `polish` app leftovers landed 06:40 (2aee0b1, `briefs/done/polish-leftovers.md`): keyboard focus, Back after a display change, SendMessage rows, the desktop usage window's scroll, the queue files cache; needs your deploy of the app, TUI and desktop app.
- `heredoc` patches A-C landed 04:15 (3c290b2, `briefs/done/heredoc-patch.md`), B kept; needs your switch.
- `orchestrator` stages 2-3 landed 04:17 (8e93ba2, `briefs/done/orchestrator-table.md`): the table in `~/.claude/orchestrator/` agreed 14:00; `workflow-projects` needs the nix rebuild.
- `aihub` stage 1 landed 04:26 (2bc44d8, `crates/agent-codex`); stage 3 landed 05:12 (3355ef7, `crates/agent-pi`, `briefs/done/aihub-little-coder.md`).
- `flakes` landed 04:29 (d003fba, `briefs/done/flakes.md`): the hub's restart and login fixes need the hub redeployed; the week's count runs to 12-30.
- `commands` stages 1-2 landed 04:36 (cce2a4a, `briefs/done/commands.md`): `/model`, `/effort`, `/goal` and 9 more from the clients; needs your deploy of the hub, plugin 0.17.0, TUI and app.
- `aihub` stage 2 landed 06:23 (8b9aaa7, `briefs/done/aihub-backend.md`): Codex and little-coder sessions from the TUI and app; needs your deploy with `codex`/`littleCoder` set.
- `attach` landed 21:42 and closed (de8c5a0, `plans/attach.md`): needs the deploy, then the first real post; the APK for your devices is building.
- `polish`: the image viewer landed 21:29 (7fbca1a, `briefs/done/viewer.md`); left open: save on Android needs a native command. Needs your deploy of the app.
- `usage` stage 9 landed: `usage_now`'s spend/normal/hold answer, on jupiter since 12-10 (`briefs/done/usage-advice.md`).
- `polish` 31–39 landed, on jupiter since 12-10 14:18; mars unchecked; 40–42 landed, 41 and 42 not deployed (`plans/polish.md`).

- `usage` promotion spans landed (35efb81): the holiday half-rate span to 2027-01-04 00:00Z is in the predictor; needs the daemon rebuilt and restarted (`briefs/done/usage-promo.md`).

- Workflow automation from the 12-15 to 12-21 reflection (23:05): `land-wait`, `bash-hook` (warn mode), `checkin-holder` landed (`briefs/done/`); deployed and registered in `settings.json` 12-22 (warn mode); next: report `workflow-hook-stats` after a few days, then shorten the `RULES.md` rules the hook replaces.

- `orchestrator` started 14:07: stage 1 `workflow-slots` landed (763a2e5, needs the nix rebuild; `briefs/done/slots.md`); stage 2 next, changed 12-23: the table and project notes in the orchestrator's own data directory, each repo's `STATUS.md` as its ready signal (`plans/orchestrator.md`).

- `locks` stage 4, FIFO waiters, landed (d932629; needs the nix rebuild, `briefs/done/lock-fifo.md`).

- `lockview` stage 6 landed (756bbbb): the queue order in the hub, TUI and app; needs your deploy of the hub and both clients (`briefs/done/lockview-order.md`).

## Next

- `midturn` row faults landed 06:48 (9136e89, mod 0.18.0, `briefs/done/midturn-rows.md`): no doubled typed prompts, folded prompts in history; needs the hub and mod deployed. Left open: a resumed session's last 20 rows lack folded prompts (fill in `fill_bare_rows`?).
- `usage` stage 4: the spread landed 04:00 (8d1db2f, `briefs/usage-spread.md`), needs the daemon rebuilt; the 12 h prior lost; rerun after D ends 12-23 23:00Z.
- (in `flakes`) `timing-tests` follow-up: `claude-app::hubs a_hub_restart_neither_reposts_nor_cancels_a_standing_review` failed once under load (`plans/parity.md` 16:03), the 300–500 ms login timeout in the other test hubs, and the dropped-login race that may force a client to pair again, and two `claude-tui::git` paging tests that take about a minute and time out at 120 s under load (`briefs/done/timing-tests.md`).
- `polish` 43 and 44 landed (8a01bd8): 44 caps the hub's login snapshot at 2 MiB of rows; needs your switch (`briefs/done/polish-44.md`).
- Reflection 12-12 to 12-15 landed (86b9067): new rules, `workflow-tmux`, the checkin wait fix and the hub's shared-session end fix; `workflow-tmux` and the hub fix need your switch. Left open: naming the process on each batch, a mod change (`briefs/done/hub-shared-session-end.md`).

- `workflow-checkin` prints `No such file` for each new `cpu.<pid>.<ticks>` file: in `read -r … <"$sfile" 2>/dev/null` (checkin.sh, near line 240) the redirect error prints before `2>/dev/null` applies; write `2>/dev/null <"$sfile"` or test `-e` first. Harmless; fix next.

## Milestones

- `attach` closed 12-22 (`plans/attach.md`)
- `commands`, `flakes`, `aihub`, `notes`: active 12-23 (`plans/<id>.md`); `rules` draft
- `orchestrator` slots across repos and a session that hands them out: active; stages 1-4 and 6 landed; 7 (the pinned row) building, a look point (`plans/orchestrator.md`)
- `redesign` closed 12-22 (`plans/redesign.md`)
- `lockview` locks and landings in the app and TUI: active; stages 1–4 landed, deployed 12-22, the live run is left (`plans/lockview.md`)
- `locks` one lock for the whole machine: active; its exit is met, the week's count is left (`plans/locks.md`)
- `land` the same landing steps in every repo: active; only ky-legal's `scripts/up` run is left, waits on ky-legal's other work (`plans/land.md`)
- `polish` the app, TUI, notifications and usage window from use: active; items 1–44 done (`plans/polish.md`)
- `usage` usage monitor: active; stages 4 and 9; stage 4: beats linear at +6 h and +24 h, not at reset (`plans/usage.md`)
- `parity` closed 12-13; `dictation` closed 12-10; `tui`, `notify2`, `global`, `desktop` closed 12-09; `patch`, `queue` closed 12-08; `git`, `spend` closed 12-06; `hub`, `app` closed 12-03; `notify` closed 11-30; `setup` closed 11-29
