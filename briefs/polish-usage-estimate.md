# Brief: an estimated headline percent, and session shares at 0.001 again

Role: worker. Branch: `worktree-usage-estimate` from `main`. Files it may touch: `crates/claude-usage/`,
`crates/claude-hub/src/watch.rs` and `protocol.rs` (`pct`), `crates/claude-tui/` (`usage_text.rs`, `usage_ui.rs`,
tests), `crates/claude-app/ui/` and its tests, `crates/claude-usage-app/ui/`, `docs/code.md`, this brief. `plans/polish.md`
items 41 and 42.

## Where it stands

Rounding up is confirmed and the estimate designed (Findings). Steps 1 to 3 are below; nothing is open yet.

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

1. **The estimate** (`predict.rs`, its tests, `predict/backtest.rs`'s `synthetic_readings`, `daemon.rs` and `mcp.rs` notes,
   `examples/scoped_replay.rs`, `docs/code.md`). `current` starts from a level estimated at the last reading by going
   through the window's readings with the scaled local usage between them:
   - A reading of `p` means above `p - 1` and up to `p`; 1 means 0.5 to 1 and 0 means 0 to 0.5. The level is kept in that range.
   - A step of one puts the level at the bottom of the range midway between the two polls, plus the usage since. Any other
     reading adds the usage since the one before (a jump of more than one then ends inside its range, at the end
     nearest the model).
   - The window's first reading: the usage since the window's start if that falls in the range, else the range's middle.
   - A reset that gave back everything starts from 0 at the reset; a model's reset takes its given-back usage off.
   - Without a scale: the API's percent. At 100: blocked, as now. A window that ended: the usage since its end, as now.
   - Usage after the last reading is added. While the reading is under 15 minutes old the sum stays in its range; an older one
     (the API can't be reached) no longer bounds it.
   Ends with: the predictor's tests, and `db_backtest` before and after on a copy.
2. **The shares** (`claude-hub/src/protocol.rs`, `watch.rs`, `claude-tui/src/usage_text.rs`, `usage_ui.rs`,
   `claude-app/ui/percent.js`, `agents.js`, tests). `share_pct` in `protocol.rs`, next to `pct`, and `fmtShare` in `percent.js`: one
   decimal from 1%, up to three below, `<0.001%`. Ends with: the TUI, hub and node tests.
3. **The checks**: the daemon's code over the current window on a copy, the app on the Note20, `workflow-land --check`.

Two steps write code, so the worker builds them.

## Findings

Scripts and the database copy are in `/tmp/usage-est/` (`round.py`, `filt.py`, `before.txt`).

- **The API rounds up** (my own check, `round.py`). A line through each series' step times against local usage, with its own slope,
  says what is shown just after a step at zero usage: 1.2, 0.9 and 0.9 over steps 2 to 10 of `weekly_all` and 0.9, 0.8 for
  Fable (rounding up gives 1, to the nearest 0.5, down 0). The slopes are within 4% of the daemon's scale.
- The other explanation would be rounding to the nearest with logs that lag the API. Two checks speak against it: the
  steps are most regular with a lag of 0 to 2 minutes, worth 0.06% at most; and after 20 minutes without use, when the logs
  have caught up, the modelled level was 4.1 at a shown 5, 6.2 at 7, 7.8 at 8, 10.9 to 11.0 at 11 and 11.1 at 12: always just
  below the shown percent or up to one under it.
- 0 turns to 1 at about 0.5: the last 0 was at up to 0.44 and the first 1 at 0.68 or more, in three starts.
- **Anchoring at a step** midway between the polls against carrying the level on across it (`filt.py`, the error against usage
  interpolated between steps): mean 0.037 against 0.046 for `weekly_all`, 0.026 against 0.036 for Fable.
- Every headline already shows `current` with a projected forecast (app, TUI, desktop window, waybar), so step 1 needs no change there.
