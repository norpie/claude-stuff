# Brief: limit resets (weekly and Fable) used early, inside a window

Role: worker. Branch: `worktree-m1-resets` from `main`. Files it may touch: `crates/claude-usage/src/predict.rs`,
`src/predict/`, `src/daemon.rs` (only to pass data through or add `state.json` fields), `src/waybar.rs`
(a tooltip line), `tests/predict*.rs`, `tests/daemon.rs`, `tests/waybar.rs`, fixtures, and
`examples/forecast_db.rs`. No other worker is running. The user expects to use a weekly reset soon.

## The symptom

The predictor assumes each window is `[resets_at - 7d, resets_at)` and that usage only grows within it. A
limit reset breaks that: the percent falls mid-window and `resets_at` stays the same. Calibration then
compares low readings with all tokens since the window start and the scale collapses; intensity counts
pre-reset usage; the Fable factor fit breaks; the readings-based pace and the "elsewhere" detector see a
large negative step.

## The evidence

Anthropic's support articles (read 2026-11-29):
- https://support.claude.com/en/articles/17007452-what-is-a-limit-reset: a weekly reset: "your weekly usage
  limit goes back to full right away" and "Your weekly limits still reset on their usual day and time."
  A Fable reset "gives you back the usage you've spent on Fable models. Usage you've spent on other Claude
  models stays where it is." Example: at 80% weekly (50% Fable, 30% other), a Fable reset leaves 30%.
  Resets can be used before reaching a limit; they can't be undone; they don't change reset times.
- https://support.claude.com/en/articles/17506494-claude-fable-5-2-launch-offers: Max and Ultra get one to
  three Fable resets by tenure, expiring 2027-03-08.
- Not documented: how a reset appears in the usage API. Assume only what the readings show: percents fall,
  `resets_at` unchanged (within the jitter the predictor already rounds away), `weekly_scoped_shares`
  `used_percent_of_weekly` falls for a Fable reset. Whether a weekly reset also zeroes the Fable scoped
  limit isn't stated; handle either.
- Readings, shares and buckets are all in the store; `daemon::forecasts` passes them to
  `predict::forecast_limits` every poll, so detection from the stored readings applies retroactively.

## What was ruled out, and how

- Treating a reset as a new window: the docs say reset times don't change, so the window start stays.

## What a good answer looks like

1. Reset events detected from the readings: a limit's percent falling by more than a small tolerance with
   the same (rounded) `resets_at`. Each event has a time (between the two readings; use the later reading's
   time minus nothing clever, or the midpoint, and say which) and a set of models it zeroed: a fall of
   `weekly_all` to about its non-Fable part together with the Fable limit falling means a Fable reset (Fable
   models only); a fall of `weekly_all` to near zero means a weekly reset (all models). Use the shares when
   present to tell them apart. Ambiguous falls: pick the nearer reading, and log it in the forecast.
2. Every use of tokens within a window drops the zeroed models' tokens from before their latest event:
   calibration, the shares and factor fit, the current estimate, intensity, the "elsewhere" level, and the
   readings-based pace (which must only use readings after the event). Past windows in the profile and the
   spread keep all their tokens: they describe demand, not percent.
3. `state.json`: the events this window per limit (time, kind, models), optional with serde defaults; the
   tooltip notes a reset this window.
4. Tests, from the docs' example and the cases above: 80% (50 Fable, 30 other) and a Fable reset to 30%:
   the scale and factor stay where they were and the forecast continues from 30%; a weekly reset to 0% at
   82%: the scale stays, current and pace restart from the reset, the projection uses only post-reset usage
   plus the profile; a reset while Fable is blocked lifts the block and ends decision 9's exclusion; a reset
   found retroactively in stored readings gives the same forecast as one seen live; no false events from
   the jitter or from a reading that repeats.
5. Lint, `nix develop -c cargo nextest run --workspace` and `nix build .#claude-usage` pass. Stop any process
   you start; use temp dirs and never poll the API.

## Findings
