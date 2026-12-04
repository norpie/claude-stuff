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
3. **The header (user, 12-04).** Option B of the mockups (`/tmp/spend-mock/header.png`, `mock.html`):
   Context and Plan side by side with small labels above, the Plan bar the whole week with all use so far in
   grey, this session's part (with its agents) in the accent colour and the expected tick; the Fable share
   beside the figure only when the session used Fable. The agent tree's lead card the same; each agent row
   shows its own share and, with subagents, its share with them.
4. **Only the current window counts (default).** A session that spans a weekly reset shows what it used
   since the reset.

## Stages

1. **Data and the window's mark.** Each session's and agent's weighted usage in the current window, as
   percent of the weekly limits (all models, Fable), with the daemon's weights; the hub sends it with the
   session and its agents, at any depth, own and with subagents. The desktop window's bars get the expected
   mark. No app UI, so it runs beside `notify2` stage 3. Exit: a live session's figures from `watch` match
   the daemon's per-project figure for a project with one session; the window shows the mark.
2. **The app.** Header B, the tree's lead card and agent shares, the expected mark on the app's usage
   screen and home line. After `notify2` stage 3 lands (both change the session header). Exit: decision 1.

## Left open

## Log

- 2026-12-04 Drafted from the user's request with a screenshot of the window; decisions 2 and 3 from the
  user the same evening.
- 2026-12-04 20:05 Stage 1 started (`briefs/spend-s1-data.md`).
