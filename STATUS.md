# Status (2026-12-10 00:08)

<!-- Finished, Problems and Waiting on you are items in the review queue (RULES.md). -->

## In progress

- `timing-tests`: a worker on the timing-bound tests that fail under load, since 12-10 00:10 (`briefs/timing-tests.md`).
- `usage`: a worker on the scale fit that runs low and reports local usage as "elsewhere" (`briefs/usage-scale-low.md`), then the cache-read weight (decision 11), since 12-10 00:16.
- Landed 12-09 17:53: self-compact 0.2.0, the `context` tool and the lead's nudge past 150k (`briefs/done/self-context.md`); running sessions pick it up on restart.

## Next

- `usage` stage 4: the spread, too narrow in both windows; the 12 h prior is tested on window C after 12-16 23:00Z (`briefs/usage-backtest.md`).

## Milestones

- `dictation` speech to text in the composer: active; built and landed, waiting on your check on the S24 (`plans/dictation.md`)
- `polish` the app, TUI, notifications and usage window from use: active; items 1–30 done, the list empty until your next ones (`plans/polish.md`)
- `usage` usage monitor: active; stage 4: beats linear at +6 h and +24 h, not at reset (`plans/usage.md`)
- `tui`, `notify2`, `global`, `desktop` closed 12-09; `patch`, `queue` closed 12-08; `git`, `spend` closed 12-06; `hub`, `app` closed 12-03; `notify` closed 11-30; `setup` closed 11-29
