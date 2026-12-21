# Brief: the predictor counts a usage promotion's half-rate spans

Role: worker. Branch: `worktree-usage-promo` from `main`. Files it may touch: `crates/claude-usage/` (mainly `src/predict.rs`, `src/spend.rs`, `src/daemon.rs`, their tests and fixtures), `plans/usage.md` (log line only).

## Where it stands

Started 21:30 on 2026-12-21. Done at 21:43, waiting to land. Steps 1–3 built by a coder and on the branch (`f0ccca2`, `c0043d5`,
`62af50e`, `15aee74`; 1480 tests pass), step 4's check in Findings: `weekly_all` at 20:28Z is 87.8% at
reset with the span, 102.4% without. Open: the readings' pace lags the span by up to 6 h (Findings);
`docs/code.md` needs a line for `predict/promo.rs` (the lead's file).

## The symptom

Anthropic's holiday promotion ([page](https://support.claude.com/en/articles/19096155-holiday-2026-usage-promotion)) runs from 2026-12-21 11:00 PT (19:00Z) to 2027-01-03 16:00 PT (2027-01-04 00:00Z). In that span, usage counts half as much toward the five-hour and weekly limits (Fable too, on Max). The caps don't change; usage already on the bar stays. The predictor converts logged tokens to percent with one scale per limit and window, fitted from past percent gains (`fit_blocks`, `predict.rs`), so it doesn't know a token is worth half the percent during the span. Forecasts overshoot by up to 2x until the fit catches up, which takes days (the median block is dominated by full-rate blocks), and the half-rate blocks then skew the first windows after the span the other way. At 20:28Z the weekly forecast said 102.2% at reset (73.8% now) and `advice` said `normal`.

## What a good answer looks like

A list of promotion spans, each with a start, an end and a factor (0.5), applied where logged tokens become weighted usage, so that a token inside a span weighs `factor` times what it would outside it. The fit, the profile, the pace, `spend.rs` and the backtest all see the weighted usage, so the scale stays one number across the span's edges.

- The span list is one place in the code (a const or a small module), with this promotion as its only entry and the page above in a comment. It must be easy to add the next one.
- Weighting is by the bucket's minute (`Usage::from_buckets` has it; `Weights::weigh` doesn't, so decide where the factor goes, keeping `Weights::list` and `Weights::limits` meanings clear). `spend::Rates` and `Tally` must use the same rule, or a session's spend disagrees with the daemon's.
- Profile/intensity: the profile compares past windows' usage to the current one. Decide whether it should see weighted usage (the promotion's half rate lowers the demand it expects) or unweighted. A reset returns percent and not demand (see `plans/usage.md` 23:30 on 2026-11-30); the same reasoning probably says intensity should count what the user does, i.e. unweighted tokens, with only the scale conversion halved. Check what the code does and pick one, with the reason in the findings.
- Tests: a fixture or unit test in which a window's blocks straddle a span's edge; the fitted scale is the same before and after the edge, and the projection at reset in the span is about half the unweighted projection for the same tokens. Also a test with no span in range, giving the old numbers exactly (existing tests unchanged).
- Check on a copy of the real database (`examples/scoped_replay` or `db_backtest`): the forecast for `weekly_all` at 2026-12-21 20:28Z with the span applied, against 102.2% without it. Report both. The first reading in the span is around 19:00Z; few blocks fall in it yet, so the change will be small today.
- `workflow-land --check` passes before the report.

## Not in scope

The one-time limit reset the promotion grants (it is a normal reset, handled by `resets.rs`). Fetching promotions from the web.

## Steps

Written 21:33. Branch `worktree-usage-promo`, built in the worktree `.claude/worktrees/agent-a7a5ab90ccff5d464`.

The model: a limit's percent is `scale × counted`, where `counted` is a token's weight times the
promotion factor at its minute. The user's demand is the unweighted weight (`counted / factor`). The
calibration, the current level, the resets' given-back usage, the pace from usage and `spend.rs` work in
counted units, since they turn usage into percent now. The profile and the intensity measure demand,
like a reset (`plans/usage.md`, 2026-11-30 23:30: a reset returns percent, not demand), and the
projection turns each future step's expected demand into percent with that step's mean factor, so a
window running into or out of a span is projected at the rate each part of it counts at.

1. **The span list and counted weights.** New `src/predict/promo.rs`: `pub struct Promotion { start: i64, end:
   i64, factor: f64 }` (Unix seconds, the RFC 3339 times beside them in the entry's comment), `pub const PROMOTIONS: &[Promotion]` with the holiday one (2026-12-21
   19:00Z to 2027-01-04 00:00Z, 0.5, the page's URL in a comment), `pub fn factor_at(t: Timestamp) -> f64`
   (1.0 outside every span), `pub fn counted_seconds(from: i64, to: i64) -> f64` (the integral of the factor
   over `[from, to)`; exactly `(to - from) as f64` when no span overlaps), and `pub fn overlaps(from, to) ->
   bool`. `Weights::weigh_at(model, counts, minute: Timestamp)` = `weigh × factor_at(minute)`; `weigh` keeps
   its meaning (full-rate units). Use `weigh_at` in `Usage::from_buckets`, `limits.rs` `given_back` and
   `moved_demand` (both the rest's and the substitute's points), `spend::Rates::spend`, `mcp.rs`
   `Pricing::models` (the `percent` only: weigh each bucket with its minute; `list_usd` and the sort key
   stay full-rate), `view.rs`'s `value` when it is percent (the `usd` branch stays list price).
   `list_price_scale` stays on `weigh` for both sides (percent per list dollar at full rate). Files:
   `src/predict.rs`, `src/predict/promo.rs`, `src/predict/limits.rs`, `src/spend.rs`, `src/mcp.rs`,
   `src/view.rs`. Check: lint, and the whole test suite passes unchanged.
2. **Demand in the profile and intensity, factors in the projection.** In `src/predict.rs`:
   `Usage::demand_between_s(from, to)`: `between_s` when no span overlaps, else the sum over the pieces of
   `[from, to)` cut at span edges of `between_s(piece) / factor`. `Profile::build` and `weighted_sums`
   (the `actual` side) use it. In `project`, each step's `pace.between(t, next)` is multiplied by
   `counted_seconds(start+t, start+next) / (next - t)`. `Pace::Linear`'s rate (in `Pace::measured`) is
   `current / counted_seconds(level_from, now)` (keeping the `.max(1)` floor), and `linear()` likewise:
   rate = `current / counted_seconds(from, now)` (floored at 1), expected = `current + rate ×
   counted_seconds(now, end)`, with a path point at each span edge inside `(now, end)`. `residual_spread`
   needs no change (its current and actual are counted percent, the projection is now factor-aware).
   Without an overlapping span every number must be bit-identical to before. Files: `src/predict.rs`.
   Check: lint, whole suite passes unchanged.
3. **Tests.** New `tests/predict_promo.rs`: `factor_at` and `counted_seconds` at and across the edges;
   `weigh_at` in and out of the span; a synthetic series (steady hourly use, readings at a true scale with
   the half rate applied in the span) whose window straddles 2026-12-21 19:00Z: the calibrated scale equals
   the true one (and the same series without the half rate in the readings, fitted with no span, gives the
   same scale); a window wholly inside the span (e.g. ending 2026-12-29) whose projected rise from now to
   reset is about half (0.45–0.55) of the same token pattern four weeks earlier; a window running out of
   the span (ending 2027-01-06) projects the part after 01-04 00:00Z at full rate. In `tests/spend.rs`, a
   case with buckets inside the span counting half. Files: `tests/predict_promo.rs`, `tests/spend.rs`.
   Check: lint, suite passes.
4. **The check on the real database** (me): a copy of `$XDG_STATE_HOME/claude-usage/usage.db`, run
   `examples/forecast_db` at 2026-12-21T20:28Z on `main`'s code and on the branch; the two `weekly_all`
   numbers into Findings, and a log line in `plans/usage.md`. Check: both numbers recorded.
5. `workflow-land --check`, report.

Who builds: steps 1–3 go to a `coder` (code to a written spec); step 4 is runs and stays with me.

## Findings

- 21:36 Baseline on `main`'s code (`fe028b0`): a copy of `~/.local/state/claude-usage/usage.db` and its
  WAL taken 21:33 into `/tmp/usage-promo/`, `target/release/examples/forecast_db <copy>
  2026-12-21T20:28:00Z`: `weekly_all` now 74.0%, at reset 102.4% ± 10.3 (scale 0.0482, profile of 6
  windows, intensity 0.995), crossing Wed 23 Dec 20:39. The live daemon said 102.2% at 20:28; the copy
  has buckets ingested since. Fable 4.7%.
- 21:40 The branch (`c0043d5`, steps 1–2) on a second copy of the same snapshot, same command:
  `weekly_all` now 73.5%, at reset **87.8% ± 5.2** (was 102.4% ± 10.3), crosses never (was Wed 23 Dec
  20:39); scale 0.0483 (was 0.0482), intensity 0.996, 6 windows. The rise to reset is 14.3 points against
  28.4, half, since the rest of the window lies in the span. Fable 2.4% (was 4.7%). The change is large
  today, not small as the brief expected: the brief counted only the fit, but the future part of the
  window is projected at the half rate, and that is most of the change. The fit barely moves (0.0482 to
  0.0483) with 1.5 h of the span in the data.
- The pace (`pace_per_hour`, 1.00%/h, crossing Tue 22 Dec 23:56) still runs at the full rate for a few
  hours: it is the larger of the counted usage's pace (halved) and the readings' pace, which spans up to
  6 h of readings, mostly from before 19:00Z. It catches up within those 6 h; `advice` doesn't read it
  (only `expected_at_reset` and `crosses_at`), so it was left alone.
- Decisions:
  - Profile and intensity see demand (unweighted), as the brief suggested: the profile is the user's
    expected work per hour, which the promotion doesn't change, and the intensity compares this window's
    work with it. Weighted usage there would read the span as a quiet week (intensity about 0.5), and the
    windows after the span would then expect half the work. The factor is applied once, when a future
    step's expected demand becomes percent (`project`), and in the linear fallback (`linear`,
    `Pace::Linear` over counted seconds).
  - `Weights::weigh` and `Weights::list`/`limits` keep their meaning (full-rate units); `weigh_at(model,
    counts, minute)` adds the factor and is what every turn of tokens into usage or percent calls:
    `Usage::from_buckets` (so the fit, the share factors, the elsewhere series, the level), `given_back`,
    `moved_demand`, `spend::Rates::spend`, `mcp` `usage_by_model`'s percent, `view`'s percent series.
    `list_price_scale` stays on `weigh` on both sides: percent per list dollar at full rate, and the
    MCP's `list_usd` stays list price.
  - Usage elsewhere (`Elsewhere::added_to`) is added in counted units, so the profile reads it as demand
    at twice its percent inside the span; claude.ai usage gets the same half rate, so that is right.
  - With no span overlapping a range, every path takes the old code (`promo::overlaps`), so numbers are
    bit-identical; the 1471 existing tests pass unchanged.
