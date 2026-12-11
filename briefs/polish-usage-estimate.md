# Brief: an estimated headline percent, and session shares at 0.001 again

Role: worker. Branch: `worktree-usage-estimate` from `main`. Files it may touch: `crates/claude-usage/`,
`crates/claude-hub/src/watch.rs` and `protocol.rs` (`pct`), `crates/claude-tui/` (`usage_text.rs`, `usage_ui.rs`,
tests), `crates/claude-app/ui/` and its tests, `crates/claude-usage-app/ui/`, `docs/code.md`, this brief. `plans/polish.md`
items 41 and 42.

## The symptom

From the user, 2026-12-11. Item 33 put every percent at one decimal. That was meant for the large headline usage.

1. **Session and agent shares** lost detail: they should read as they did before item 33.
2. **The headline always ends in `.0`**: the API gives whole percents. The user wants the tenth estimated.

## The evidence

- Before item 33, shares used `fmtShare` (`agents.js`, removed in 235b550) and `share_text` (`usage_text.rs`,
  removed in 733a9bc): one decimal from 1%, up to three below it, `<0.001%` under that. `watch.rs`'s `spend_text`
  printed the hub's figures as they came (three significant figures, `spend.rs`'s `round`).
- `Projection.current` (`predict.rs`, `forecast_with_resets`) is the last reading plus the scaled usage since it. The
  daemon computes it at that reading's own poll, so the addition is about zero: `usage_now` said 15.0 for a 15.
- Measured on this machine's recorded readings by the lead (`/tmp/usage-estimate-analysis.py`, a read-only look at
  `usage.db` with the daemon's present weights and scale):
  - The scaled local usage between one whole-percent step and the next is 1.00 in the median, with a standard
    deviation of 0.13 to 0.18 (200 steps of `weekly_all`, three windows).
  - **The API seems to round up.** 2→3 comes at a modelled 1.6 to 2.3, 3→4 at 2.7 to 3.6, 4→5 at 3.9 to 4.1, 5→6 at
    5.0 to 5.3, after all three window starts or resets. Fable used about another 1% after its limit first read 100. Only
    0→1 is late: at about 0.5, not just above 0. So a shown 15 is between 14 and 15.
  - Estimating inside a percent as the scaled usage since its step was seen, against the same usage interpolated
    between the steps on both sides: off by 0.04 on average, 0.08 to 0.10 at the 90th percentile, 0.4 to 0.6 at worst.
    The interpolation is itself built on local usage, so this says how well the scale holds, no more.

## What was ruled out, and how

- A finer figure from the API: no reading, breakdown row or scoped share in the database (3,250 snapshots) has a
  fraction.
- Scaling all usage since the window's start: its error drifts to about a percent over a window. Start again at each step.

## What a good answer looks like

- `current` is an estimate with a fraction: the level at the last step (the shown percent less one, at the time
  between the two polls around it) plus the scaled local usage since, kept within the shown percent's range, so
  it never contradicts the API. Check the rounding-up finding yourself first, as everything rests on it, and decide
  how 0 and 1 are handled. Cover: no step seen in the window yet, jumps of more than one, resets, a reading of 100
  (stays blocked), no scale (falls back to the API's percent), usage elsewhere, and a window that ended.
- `percent` stays the API's own reading everywhere it is exposed. `usage_now`'s notes say what `current` now is.
- The forecast starts from `current`. Run `db_backtest` before and after and record both: it must not get worse.
- Every headline (app, TUI, desktop window, waybar) shows `current`, where a projected forecast exists, at one decimal.
- Session and agent shares have their earlier format back in the app, the TUI and `claude-hub watch`. Limits, forecasts,
  projects and models stay at one decimal.
- Tests for both. Run the daemon's code on a copy of the database, never on the live one, and show the estimates over the
  current window beside the API's readings. The app is checked on the Note20 (`workflow-lock --need note20`), with
  screenshots. `workflow-land --check` passes.

## Steps

## Findings
