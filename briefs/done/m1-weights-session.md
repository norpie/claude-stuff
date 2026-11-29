# Brief: milestone 1, per-model weights, a blocked model's usage, and the session limit

Role: worker. Branch: `worktree-m1-weights` from `main`. Files it may touch: `crates/claude-usage/src/api.rs`,
`src/predict.rs` and `src/predict/`, `tests/api*.rs`, `tests/predict*.rs`, `tests/fixtures/` (new files),
and `examples/backtest*.rs`. Another worker is on `src/store.rs`, `src/daemon.rs`, `src/main.rs` and the
Cargo files at the same time; don't touch those, nor `src/jsonl.rs`.

## The symptom

Three changes, from the log in `plans/MILESTONE1.md` (20:19 and 20:33 entries) and the findings in
`briefs/done/m1-s4-predictor.md`:

1. Fable is under-weighted: at list-price ratios Fable is 34% of `weekly_all`, but `weekly_scoped_shares`
   says 50% (`used_percent_of_weekly`), so the plan weighs Fable about 2.3x its list price relative to
   Opus. Every non-Fable forecast is scaled wrong because of it.
2. Decision 9: while a scoped limit is blocked (at 100%), the forecast of `weekly_all` leaves that model's
   usage out until the reset.
3. The session limit's `kind` is unknown (this plan has none). Map an unknown kind whose `group` isn't
   `weekly` to the session limit as well, as hamed-elfayome/Claude-Usage-Tracker does.

## The evidence

- The fixture `crates/claude-usage/tests/fixtures/usage-2026-11-29.json` has `weekly_scoped_shares`:
  `[{"limit_index": 1, "used_percent_of_weekly": 50, "allowance_percent_of_weekly": 50}]`, where
  `limit_index` points into `limits`. Live readings since 20:23 are in the stage 2 brief and in the daemon's
  database `~/.local/state/claude-usage/usage.db` (read-only for you: open it with `?mode=ro` or copy it).
- The other worker will call `forecast` from one function in `daemon.rs`; if you change its signature or
  add inputs, keep it to what the daemon has (snapshots, buckets, now) and say exactly what changed in
  Findings, so the lead can adjust that function at merge.

## What was ruled out, and how

The stage 4 worker checked that list cache-read prices don't explain the gap (see its Findings).

## What a good answer looks like

- `api.rs`: `weekly_scoped_shares` parsed onto the snapshot (the share per scoped limit), and the session
  fallback by `group`. Tests on the fixture and on a hand-written response with a session entry.
- `predict.rs`: a per-model factor fitted from the scoped shares (Fable's factor relative to the others,
  refit as readings come in, kept to the models a share covers), on top of the fixed kind weights, with the
  single scale per limit as before. Decision 9 in the projection. Tests: a known factor is recovered from
  synthetic shares; with Fable blocked, `weekly_all`'s forecast excludes Fable's usage after the block.
- The backtest example rerun with the new weights; paste the before and after in Findings, with the
  current forecast for both limits.
- Lint and `nix develop -c cargo nextest run --workspace` pass.

## Findings

Worked on branch `worktree-agent-a76f15378b4e35fde` (the harness named it; the brief said
`worktree-m1-weights`), 20:42–20:55. Commits: `a66f035` (api), `5ddfe38` (predictor), `982ace6` (backtest
example). Only the files the brief lists were touched.

### What changed in the public API

`src/api.rs` (additive; `parse_snapshot` and `fetch` keep their signatures and results):

- New `ScopedShare { kind, model, used_percent_of_weekly, allowance_percent_of_weekly }`, with `limit_index`
  resolved to the scoped limit's kind and model (an index past the end is dropped).
- New `Response { snapshot: Snapshot, scoped_shares: Vec<ScopedShare> }`, `parse_response(body, at)` and
  `fetch_response(base_url, creds)`. `parse_snapshot` and `fetch` now call these and drop the shares.
- **Not on `Snapshot`, unlike the brief asked**: `store.rs` and `tests/store.rs` build `Snapshot` (and
  `Limit`) with struct literals, so a new field breaks their build, and those files belong to the other
  worker. At merge the lead can either move `scoped_shares` onto `Snapshot` (one line in `store.rs::latest`
  and in `tests/store.rs`, plus a table if the store should keep them) or keep `Response`. Either way the
  store doesn't keep shares today, so the daemon has only the shares of the responses it fetched since it
  started.
- The session fallback: an unknown `kind` whose `group` is present and isn't `weekly` parses as
  `LimitKind::Session`. A missing group stays `Other`. The old test of an unknown kind used group `monthly`,
  which now means session; it uses `weekly` now.

`src/predict.rs` and `src/predict/`:

- `Weights` has a new pub field `factors: Vec<(Scope, f64)>` (default empty), plus `factor(model)` and
  `with_factors(&[ModelFactor])`; `weigh` multiplies by the factor. Code building `Weights` with a literal
  needs the field (none outside `predict.rs` does).
- `Scope::Except(Vec<String>)`: every model none of the substrings matches. A `match` on `Scope` needs the
  arm.
- `ShareReading { at, resets_at, weekly, unattributed, shares: Vec<(Scope, f64)> }` and
  `share_reading(&Snapshot, &[ScopedShare]) -> Option<ShareReading>`.
- `ModelFactor { scope, factor, readings_used }` and
  `fit_factors(&[ShareReading], &[Bucket], &Weights, &LimitSpec, now) -> Vec<ModelFactor>`.
- `Exclusion<'a> { rest: &'a Usage, until }` and
  `forecast_excluding(now, spec, readings, usage, Option<Exclusion>, params)`. `forecast` keeps its
  signature and is `forecast_excluding` with `None`.
- `Projection` has a new field `excluded_until: Option<Timestamp>`.
- `readings()` rounds `resets_at` to the minute. The API jitters it by about a second, and the calibration
  and the replay group readings by exact reset time, so real readings would have split into several
  "windows".
- New one-stop `forecast_limits(now, &[Snapshot], &[ShareReading], &[Bucket], coverage_start:
  Option<Timestamp>, &Weights, &Params) -> Forecasts { factors, limits: Vec<LimitForecast { kind, model,
  forecast: Option<Forecast>, excluded: Vec<String> }> }`, one entry per limit of the latest snapshot at
  or before `now`, in its order. This is what the daemon's predictor function should call: it takes only
  what the daemon has (snapshots, the shares of the fetched responses, buckets, now, and the coverage
  start the stage 4 findings asked for). `Other` kinds get `forecast: None`.

### How it works

- **The factor.** A share reading splits `weekly_all` into the scoped model (`used_percent_of_weekly`)
  and the rest (`weekly - unattributed - shares`). The factor is the scoped model's percent per list-price
  dollar over the rest's, from the latest reading of each window (whole percents make the rest's part, a
  difference of two of them, coarse early in a window), pooled over windows by sums. It is relative to
  list prices: the weights' own factors are ignored in the fit. Readings with `weekly_all` at 100 are left
  out. No scoped usage, a zero share, or no rest usage gives no factor (1.0). The single scale per limit
  is fitted on top as before.
- **Decision 9.** `forecast_limits` forecasts the scoped limits first; for each `weekly_scoped` that is
  `Blocked { until }`, `weekly_all` is projected with `Exclusion { rest: usage of Scope::Except(those
  models), until: the earliest such reset }`. The usage so far, `current` and the calibration still use
  every model. From `now` to `until` the remainder goes at the rest's pace (its own profile and intensity,
  or, with no history, the linear rate of `current` minus the blocked model's calibrated usage); after
  `until`, at the full pace. With several scoped limits blocked until different resets, all are excluded
  until the earliest; this plan has one scoped limit.
- **Session.** Projected with a fixed 5-hour `LimitSpec`, which is still rough for a window that starts at
  first use (stage 4's open item 5).

### Tests

`tests/api.rs` (+5): the fixture's share; a share whose `limit_index` counts a limit dropped for having no
percent, and one past the end; no shares; unknown kinds in `session` and `rolling` groups become the
session, while `weekly` and missing groups don't; `fetch_response` carries the shares.
`tests/predict_weights.rs` (9): a factor applied in `weigh`, and `Scope::Except`; a known factor (2.3)
recovered within 5% from floored weekly and rounded share readings over two windows; the fit ignores the
weights' own factors and capped readings (exactly 1.5); no factor without scoped usage or shares; share
readings from the fixture; with Fable blocked the remainder is the Opus third of the unexcluded one; a
block ending halfway lands between the two, and one already over changes nothing; `forecast_limits` end
to end (factor 2.0 recovered, the scoped limit blocked, `Other` gives `None`, `weekly_all`'s remainder
within 10% of Opus alone at the calibrated scale); reset jitter rounded away. Lint passes;
`nix develop -c cargo nextest run --workspace`: 71 passed, 0 skipped.

### The backtest, before and after (`cargo run --release --example backtest`)

Before (`main` at a398faf, run 20:44 CET, list prices, calibrated on 77 at 19:16Z):

```
weekly_all: $2290 at list price since 2026-11-25T22:59:59Z -> 1% = $29.74
Fable tokens at the weekly_all scale: 34.2% of the weekly limit (API weekly_scoped_shares says 50)
  past windows: 2.2%, 12.7%, 8.4%
== weekly_all: replay of 3 complete windows ==
  all: MAE predictor 2.8  linear 3.4  (81 points)
  day 1: 5.7/6.6  day 2: 4.6/4.7  day 3: 3.3/3.8  day 4: 1.9/2.7  day 5: 2.0/2.6  day 6: 1.0/1.4  day 7: 1.0/1.0
== Forecasts now (2026-11-29T19:44Z) ==
  weekly_all: now 80.1%, at reset 133.7% ± 24.9 (2 residuals), crosses 2026-12-01T00:27Z, budget 6.4%/day, intensity 17.4
  weekly_scoped (Fable): blocked until 2026-12-02T22:59:59Z
```

After (run 20:52 CET, calibrated on the fixture, 77 at 19:13:45Z with Fable's share 50):

```
Factors from the fixture's weekly_scoped_shares: Fable 2.302 (1 reading)

######## list prices ########
weekly_all: $2282 weighted since 2026-11-25T23:00:00Z -> 1% = $29.64
Fable at the weekly_all scale: 34.3% of the weekly limit (weekly_scoped_shares says 50)
  all: MAE predictor 2.85  linear 3.36  (81 points)
  by day (predictor/linear): d1 5.7/6.6  d2 4.6/4.7  d3 3.3/3.8  d4 1.9/2.7  d5 2.0/2.6  d6 1.0/1.4  d7 1.0/1.0

######## with the fitted factor ########
weekly_all: $3607 weighted since 2026-11-25T23:00:00Z -> 1% = $46.84
weekly_scoped (Fable): $2342 weighted -> 1% = $23.42 (at 100%: scale is a lower bound)
  claude-fable-5-1 14.4%   claude-fable-5-2 35.6%   claude-opus-5-5 27.0%   (of weekly_all)
Fable at the weekly_all scale: 50.0% of the weekly limit (weekly_scoped_shares says 50)
Weekly windows: this one 79.5% (in progress); past ones 1.4%, 8.1%, 5.3% (were 2.2, 12.8, 8.4)
== weekly_all: replay of 3 complete windows ==
  window ending 2026-11-11: actual 5.0%  MAE predictor 2.8  linear 2.8
  window ending 2026-11-18: actual 8.0%  MAE predictor 1.1  linear 2.2
  window ending 2026-11-25: actual 1.0%  MAE predictor 0.9  linear 0.9
  all: MAE predictor 1.62  linear 1.97  (81 points)
  by day (predictor/linear): d1 3.5/3.9  d2 2.6/2.9  d3 1.9/2.2  d4 1.0/1.4  d5 1.0/1.5  d6 0.6/0.9  d7 0.5/0.5

== Forecasts now (2026-11-29T19:52Z), from the fixture and 6 later readings ==
  list prices (no shares), decision 9:
    Weekly, all models: now 79.1%, at reset 107.8% ± 13.3, crosses 2026-12-02T06:15Z, 1% = $30.00, intensity 9.44, excluding fable
    Weekly, Fable: blocked until 2026-12-02T23:00:00Z
  fitted factor, decision 9:
    Weekly, all models: now 79.1%, at reset 97.5% ± 7.7 (2 residuals), crosses never, budget 6.7%/day, 1% = $46.89, intensity 9.44, excluding fable
    Weekly, Fable: blocked until 2026-12-02T23:00:00Z
  fitted factor, without decision 9:
    Weekly, all models: now 79.1%, at reset 133.9% ± 22.9, crosses 2026-12-01T01:28Z, intensity 28.1

  weighted usage 19:13:45Z to 19:37:45Z (77 -> 79), no Fable: $79.73 = 1.70% at the fitted scale
  weekly_all calibration on all 7 readings: 1% = $46.89, rms 0.33
```

The six later readings are hardcoded in the example (`READINGS`) from the stage 2 live run and a copy of
the daemon's database (three readings at 79 from 19:41Z, all with Fable at 100). The store has no shares.

What it says:

- The fitted factor makes Fable 2.30x its list-price ratio relative to Opus, so 1% of `weekly_all` is
  $46.84 of Opus at list price rather than $29.64. That comes from one share reading; whole percents
  (50 of 77, so the rest is 27 ± 1) put about ±4% on the factor.
- The replay MAE falls (2.85 to 1.62) only because the past weeks, all Opus, now read as smaller
  percents. The predictor-to-linear ratio barely moves (0.85 to 0.82), and with three light weeks the
  replay still doesn't rank the methods (stage 4's caveat stands).
- One independent check: from 19:13:45Z to 19:37:45Z, with Fable blocked, the API went from 77 to 79 (the
  79 within a minute of 19:37:45Z) on $79.73 of Opus. The fitted scale gives 1.70%, list prices 2.66%.
  Whole percents at both ends put the true change between 1 and 3, so both fit and it doesn't separate
  them yet. Each further percent step while Fable is blocked is a direct Opus-only reading of the scale.
- **The current forecast for `weekly_all` drops from about 134% to 97.5% ± 7.7**, and it no longer
  crosses 100%. Most of the drop is decision 9: this week's recent usage was half Fable, which can't go on
  until the reset (list prices with decision 9 give 107.8%). The factor then makes each percent cost more
  Opus. The intensity (9.4 for Opus alone) still compares a heavy week with three light ones, so the
  spread matters as much as the number. Fable: blocked until 2026-12-02T23:00Z.

### Open

1. Where the shares live: `Response` or a field on `Snapshot` (above), and a store table for them so the
   factor survives restarts and pools over weeks. Until then the daemon can keep the share readings of
   the responses it fetched in memory.
2. The daemon wiring at merge: call `forecast_limits(now, &snapshots, &share_readings, &buckets,
   coverage_start, &Weights::default(), &Params::default())` from the one predictor function in
   `daemon.rs`, with `share_reading(&r.snapshot, &r.scoped_shares)` per `fetch_response` result, and
   write `LimitForecast.excluded` and `Projection.excluded_until` into `state.json` so the tooltip can say
   "excluding Fable until ...".
3. The factor is Fable against everything else. If the plan gains a second scoped limit, each gets its own
   factor against the unscoped rest, and the exclusion uses the earliest reset of the blocked ones.
4. Unchanged from stage 4: the session window's shape, the damping after a quiet start, and the exit (a
   week of API readings for the replay).
