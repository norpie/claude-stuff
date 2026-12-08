# Plan: `spend`, expected usage and what each session costs (2026-12-04)

PLAN.md's `spend`: a mark on the usage bars for where usage would be now at an even pace, and how much of the
plan each session and each agent under it has used, in the app's session header and agent tree.

## Where it starts

- The daemon (`crates/claude-usage`) records token buckets per minute, host, project and model, and weighs
  them per model into percent of each limit (`predict.rs` `Weights`, the by-project figures). It keeps no
  session or agent dimension.
- The hub forwards the daemon's figures (`server/usage.rs`, `UsageInfo`); the app shows them on its usage
  screen and home line (`ui/usage.js`), and the desktop window in `crates/claude-usage-app/ui/`.
- Each session's transcript and its agents' (`<session>/subagents/agent-<id>.jsonl`) record every
  request's tokens and model.

## Decisions

1. **The exit (default, 12-04).** The user reads both on the phone and in the window, and the session
   figures agree with the daemon's per-project figures for the same window.
2. **The expected mark (user, 12-04).** Even pace: the share of the limit's window that has passed, so a
   bar left of the mark is under budget. On the all-models and the Fable bar alike.
3. **The header (user, 12-04).** Option B of the mockups (`design/spend-header/header.png`, `mock.html`):
   Context and Plan side by side with small labels above, the Plan bar the whole week with all use so far in
   grey, this session's part (with its agents) in the accent colour and the expected tick; the Fable share
   beside the figure only when the session used Fable. The agent tree's lead card the same; each agent row
   shows its own share and, with subagents, its share with them.
4. **Only the current window counts (default).** A session that spans a weekly reset shows what it used
   since the reset.

## Stages

1. **Data and the window's mark** (done 12-04). Each session's and agent's weighted usage in the current window, as
   percent of the weekly limits (all models, Fable), with the daemon's weights; the hub sends it with the
   session and its agents, at any depth, own and with subagents. The desktop window's bars get the expected
   mark. No app UI, so it runs beside `notify2` stage 3. Exit: a live session's figures from `watch` match
   the daemon's per-project figure for a project with one session; the window shows the mark.
2. **The app** (done 12-04 on the Note20). Header B, the tree's lead card and agent shares, the expected mark on the app's usage
   screen and home line. After `notify2` stage 3 lands (both change the session header). Exit: decision 1.

## Left open

Parked at the close.

- From stage 2 (`briefs/done/spend-s2-app.md`): the Fable share reads under 0.001% for a Fable agent that is 0.005% of the all-models limit (about 0.012% expected); the hub's scoped calculation, not the app. Not run against an older hub (the old code path).
- From stage 1 (`briefs/done/spend-s1-data.md`): figures under 0.001% show as 0; an ended session is read once after its end; `usage_by_project`'s default `from` misses the window's first minute.

## Log

- 2026-12-04 Drafted from the user's request with a screenshot of the window; decisions 2 and 3 from the
  user the same evening.
- 2026-12-04 20:05 Stage 1 started (`briefs/done/spend-s1-data.md`).
- 2026-12-04 20:28 Stage 1 landed (`briefs/done/spend-s1-data.md`). The hub computes each session's and agent's share with the daemon's rules (moved into `claude_usage::spend`), every 10 s on new bytes only: the user's 16.5 MB lead session with 37 agents took 322 ms the first time, 0.13 ms after. Exit met on a temp hub: 75,438 tokens, the same as `usage_by_project`; 0.002% against the daemon's 0.003% (0.0025% at two scales). The user's lead session read once: 6.54% of the weekly limit, the project 6.60%. The window's even-pace mark seen in the design study only, not the live window. 625 tests pass on `main`.
- 2026-12-04 20:31 Stage 2 started (`briefs/done/spend-s2-app.md`); the mockups moved to `design/spend-header/`.
- 2026-12-04 20:43 Stage 2 landed (`briefs/done/spend-s2-app.md`), on the Note20 against a temp hub: header B (Context and Plan, the week in grey, the session's part in the accent, the even-pace tick, `· F` only with Fable), the tree's lead card and each agent's own and with-agents share, the even-pace mark on the usage screen and home line. Every figure matched `watch` (session 0.009%, an agent 0.004% with own 0.002%). Two faults seen only on the phone were fixed: an empty `scoped` left out of the JSON blanked the header; rows with children overlapped their figures. 626 tests pass on `main`.
- 2026-12-06 23:20 Closed: the user read the figures after the deploy.
- 2026-12-08 16:46 The left-open items fixed (`briefs/done/spend-fixes.md`): the low Fable share was the daemon's calibration on 12-04, fixed by `f312d88` that evening (a test added); shares sent to three significant figures, 0 shown as `0%`; ended sessions read for 60 s after their end; the default `from` rounded to the minute. 1099 tests pass. The app's `0%` is to be seen on the Note20 with the next APK.
