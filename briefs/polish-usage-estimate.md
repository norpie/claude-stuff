# Brief: an estimated headline percent, and session shares at 0.001 again

Role: worker. Branch: `worktree-usage-estimate` from `main`. Files it may touch: `crates/claude-usage/`,
`crates/claude-hub/src/watch.rs` and `protocol.rs` (`pct`), `crates/claude-tui/` (`usage_text.rs`, `usage_ui.rs`,
tests), `crates/claude-app/ui/` and its tests, `crates/claude-usage-app/ui/`, `docs/code.md`, this brief. `plans/polish.md`
items 41 and 42.

## Where it stands

All three steps are done and checked, on the Note20 too. Open, for the lead: the headline changes only once the daemon
on the user's machines is updated, since `current` is worked out there.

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

### Step 1

- `level_at_last` and `shown_range` in `predict.rs`; nine tests in `tests/predict_current.rs`. The fake APIs in `predict_resets.rs`,
  `predict_backtest.rs` and `synthetic_readings` rounded down; they now round up (`backtest::shown_percent`).
- `elsewhere` and `unattributed` are capped at `current`, since they are measured against whole percents that can be above it.
- The current window from the database copy, with `scoped_replay` (API's reading, estimate): Thu 00:00 UTC 3, 2.4; 14:00 6, 5.4;
  18:00 8, 7.7; 21:00 11, 10.6; Fri 00:00 to 10:00 idle at 11, 10.8; 11:00 12, 11.0; 15:00 14, 13.6; 15:30 15, 14.4.
- **`db_backtest`**, mean error over 549 hourly points (`before.txt`, `after.txt`, `cmp.py`):

  | | before | after | after, rounded up as the API would show it |
  |---|---|---|---|
  | `weekly_all` at reset (238) | 11.21 | 11.56 | 11.24 |
  | Fable at reset (231) | 24.20 | 23.98 | 24.18 |
  | `weekly_all` +6 h (262) | 2.20 | 2.24 | 2.18 |
  | Fable +6 h (260) | 2.85 | 2.53 | 2.82 |
  | `weekly_all` +24 h (208) | 5.73 | 5.55 | 5.70 |
  | Fable +24 h (208) | 9.44 | 9.07 | 9.40 |

  The outcomes are the API's rounded-up readings, so an exact estimate of the level scores as half a percent too low. The
  third column is the like-for-like one: level with before within 0.03. The raw rise for `weekly_all` at reset is that
  half percent added to a forecast that was already 10 too low on average.
- Left alone: the calibration still takes the rounded-up readings as they are. On the recorded data that is about 1% of the scale.

### Step 2

`share_pct` (`protocol.rs`) and `fmtShare` (`percent.js`) have the format from before item 33. `watch` printed the hub's three
significant figures as they came before; it now takes the same format as the TUI, so it ends at `<0.001%` too.
1212 workspace tests and the app's 34 node tests pass.

### Step 3

Temp hub `est-hub` (`/tmp/usage-est/hub/`, `127.0.0.1:47991`, PIDs in `hub.pid` and `keep.pid`), its usage dir a copy refitted by the new
code (`view_export --refit`), and one made-up session on a copy of a real transcript with nine agents.

- The API's 15 (Fri 15:44 UTC): `current` 14.83, was 15.0; forecast 73.8, was 74.1. Fable's 0 stays 0.
- `usage_now`: `percent` 15.0, `current` 14.83. Waybar: `14.8% → 73.8%`. TUI: `14.8%` in the left column and on the usage screen.
- Shares: `watch` `spend 1.6% (own 0.693%)`, agents from `0.009%` to `0.224%`; TUI `0.693% own`, `1.6% with agents`.
- **Note20**, 16:53 to 16:54, APK of `6f4d872`, paired with `est-hub` through `adb reverse`. Home and usage screen `14.8% → 73.8%`
  (`polish-usage-estimate/home.png`, `usage.png`); agent shares `0.009%` to `0.224%`, the session's 1.6% (`tree.png`). Unpaired, the port
  forward removed, no setting changed (screen timeout 600000, night mode on). Another hub, `narr`, was paired and left alone.
- The temp hub and its sender were stopped by PID, and the transcript copies deleted.
- The desktop window wasn't run: its page already shows `current` and wasn't changed.
