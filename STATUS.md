# Status (2026-12-10 01:25)

<!-- Finished, Problems and Waiting on you are items in the review queue (RULES.md). -->

## In progress

- `polish` 31, 33, 37: the chart on the tablet, 0.1% precision, Enter to send (`briefs/polish-app-tablet.md`), since 12-10 01:25.
- `polish` 34, 35: the app's part of what the lead has running and cron jobs (`briefs/session-running.md`); 32 and the hub and TUI landed 01:59, not deployed.
- `polish` 36 landed 01:33: self-compact 0.3.0 with `rename`, and the rule in `workflow/LEAD.md`; running sessions pick it up on restart (`briefs/done/self-rename.md`).
- The `usage` scale fix and cache-read weight landed 01:14, not deployed (`briefs/done/usage-scale-low.md`).
- Landed 12-09 17:53: self-compact 0.2.0, the `context` tool and the lead's nudge past 150k (`briefs/done/self-context.md`); running sessions pick it up on restart.

## Next

- `usage` stage 4: the spread, too narrow in both windows; the 12 h prior is tested on window C after 12-16 23:00Z (`briefs/usage-backtest.md`).
- `timing-tests` follow-up: the 300–500 ms login timeout in the other test hubs, and the dropped-login race that may force a client to pair again, and two `claude-tui::git` paging tests that take about a minute and time out at 120 s under load (`briefs/done/timing-tests.md`).

## Milestones

- `polish` the app, TUI, notifications and usage window from use: active; items 31–37 in progress (`plans/polish.md`)
- `usage` usage monitor: active; stage 4: beats linear at +6 h and +24 h, not at reset (`plans/usage.md`)
- `dictation` closed 12-10; `tui`, `notify2`, `global`, `desktop` closed 12-09; `patch`, `queue` closed 12-08; `git`, `spend` closed 12-06; `hub`, `app` closed 12-03; `notify` closed 11-30; `setup` closed 11-29
