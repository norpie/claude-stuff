# Brief: the predictor counts a usage promotion's half-rate spans

Role: worker. Branch: `worktree-usage-promo` from `main`. Files it may touch: `crates/claude-usage/` (mainly `src/predict.rs`, `src/spend.rs`, `src/daemon.rs`, their tests and fixtures), `plans/usage.md` (log line only).

## Where it stands

Started 21:30 on 2026-12-21. Nothing built yet.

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

<The worker writes these before any code.>

## Findings

<The worker fills this in.>
