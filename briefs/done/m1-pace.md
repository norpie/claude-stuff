# Brief: the forecast misses a switch to Opus after Fable blocks, and the tooltip has no current-pace run-out

Role: worker. Branch: `worktree-m1-pace` from `main`. Files it may touch: `crates/claude-usage/src/predict.rs`,
`src/predict/`, `src/daemon.rs` (only the `state.json` forecast fields and their conversion),
`src/waybar.rs`, `tests/predict*.rs`, `tests/daemon.rs`, `tests/waybar.rs`, fixtures under `tests/fixtures/`.
No other worker is running.

## The symptom

On 2026-11-29 at about 21:58 the tooltip said `weekly_all` 82% now, 102% ± 9 at reset, reaching 100% on
Wed 2 Dec 17:35. The user, watching their usage, expects to run out in about 8–9 hours at the current pace.

## The evidence

- Readings in `~/.local/state/claude-usage/usage.db` (read-only; open with `?mode=ro` or copy it):
  `weekly_all` 79% at 20:41, 80% at 21:08, 81% at 21:28, 82% at 21:43 local (CET): about 2.7–3% an hour,
  so the 18% left lasts 6–7 hours of use like this. Fable (`weekly_scoped`) has been at 100% all evening.
- `state.json` at that time: `intensity` 10.4, `profile_windows` 3, `excluded: ["fable"]` until the
  reset, `factors: {"fable": 2.27}`. `Params::default()` has `intensity_half_life` 48 h and
  `intensity_prior_hours` 24.
- Cause, as the lead reads it: decision 9 projects the remainder from the non-Fable models, and their
  intensity is measured with a 48 h half-life. The user's non-Fable (Opus) usage was low until Fable
  blocked, then took over Fable's work, so the 48 h average dilutes the new rate to about 6.6% a day.
  Check this against the code before relying on it.

## What was ruled out, and how

- The Fable factor isn't the cause: it is fitted (2.27) and `scale` 0.0215 matches the stage 4 worker's
  fitted figure (1% ≈ $46.8 of Opus).

## What a good answer looks like

1. Substitution: while a scoped limit is blocked, the remaining models' intensity is measured from usage
   since the block began (when that span is long enough to say anything, say an hour or more of data;
   otherwise fall back to treating the blocked model's earlier usage as demand that moves to the rest, in
   the rest's weighting). Find the block's start from the readings (the first reading at 100%).
2. A shorter half-life for intensity in general, chosen with the JSONL replay (`examples/backtest.rs`) and
   kept a parameter; report the replay numbers before and after. Don't overfit three light weeks: prefer a
   value that is defensible over the best-scoring one, and say why.
3. Current pace: per projected limit, the percent per hour over the last 2 hours (from the scaled tokens of
   the limit's usable scope, anchored to the readings) and the time 100% is reached at that pace, or none
   if it isn't before the reset. New fields in `state.json` (`pace_per_hour`, `pace_crosses_at`, both
   optional with serde defaults so old files still read).
4. Tooltip: a line like `at the last 2 h's pace: 100% Mon 30 Nov 04:30` (or `at the last 2 h's pace:
   stays under 100%`), and when the main forecast doesn't cross but its upper spread does, `could reach
   100% around <time>`; when neither, `stays under 100% at the expected pace`.
5. Tests: a synthetic week where one model blocks and the rest picks up its work projects at least the
   new rate; the pace fields; the tooltip lines. Lint and `nix develop -c cargo nextest run --workspace`
   pass. Run the predictor on a copy of the real database and paste the forecast and pace for now in
   Findings.
6. (Added by the lead, user-approved.) Usage the local JSONL can't see (Claude Code on other machines,
   claude.ai). `readings()` takes `unattributed` from the breakdown's non-`claude_code` rows, and the
   breakdown files Claude Code from other machines under `claude_code`, so remote Claude Code usage is
   treated as local: the scale fit absorbs it, the between-poll estimate drifts low, and the profile,
   intensity and pace miss it. Change it to:
   - Compare each reading-to-reading increase with what the local tokens explain at the current scale,
     and treat the excess as an "elsewhere" stream: kept out of the scale fit (intervals with a large
     unexplained excess don't pull the scale), with the breakdown's non-Claude-Code rows as a lower
     bound for it.
   - Include it in the pace and the projection's intensity: pace = max(rate from readings, rate from
     scaled local tokens + elsewhere) over the last 2 hours, roughly. Readings are whole percents: use a
     span long enough to see a few steps and say how quantization is handled.
   - `elsewhere` (percent this window, optional with a serde default) in `state.json`, and a tooltip
     line when it is non-zero.
   - Tests: a synthetic window where readings rise with no local tokens for a stretch: the scale stays
     right, pace and projection include the remote usage.
   Don't assume a single projects root in what is written: the daemon may later get several.

## Findings

Worked on branch `worktree-agent-aeb22caafe87d8b10` (the harness named it; the brief said
`worktree-m1-pace`), 22:05–22:25. Commits: `df809fe` (block intensity, pace, spread crossing), `b8d5936`
(state.json and tooltip), `10cff50` (examples), `77d97b2` (item 6, usage elsewhere). Outside the brief's
file list: `examples/backtest.rs` (the half-life sweep) and a new `examples/forecast_db.rs`, which runs
`forecast_limits` on a copy of `usage.db` at given times, with a few half-lives beside the default.

### The cause, checked against the code

The lead's reading holds. With Fable blocked, `forecast_limits` projected `weekly_all`'s remainder from
`Pace::of(rest)`, whose intensity averaged Opus over the whole window with a 48 h half-life and a 24-hour
prior toward 1. The JSONL shows Fable's last request at 19:06 local. Opus went from about 0.2–0.8% an hour
before that to 1.9, 3.6 and 2.2% in the 19:00, 20:00 and 21:00 hours, on 4–6 times the tokens Fable had
used an hour. The window average diluted that to intensity 10.4.

### What changed

1. **Intensity since the block** (`src/predict/limits.rs`, `Pace::measured` in `src/predict.rs`). The
   block starts just after the blocked model's last bucket before its first reading at 100%, and not
   before the reading below 100% that preceded it. With no use in that span, it starts at the first
   reading at 100%. On the real data that gives 19:07 local. The database's first reading, at 20:41, is
   already at 100%, so the readings alone would have said 20:41. While blocked, the rest's intensity is
   `(actual since the block + P * I0) / (expected since the block + P)`, unweighted by age. `I0` is the
   intensity of the moved demand over the window, and `P` is `block_prior_hours` (1) hours of average
   profile usage. The moved demand is the rest's usage plus the blocked model's tokens in the window,
   weighed at the price and factor of the rest's most used model (Opus), as the brief said. At the
   block's start this is the fallback. After an hour of data the prior counts as much as the data; after
   six hours it counts a seventh. I used a smooth prior instead of a hard one-hour switch so the forecast
   doesn't jump at the hour.
   A caveat on the fallback: here the moved demand underestimates by about 4×, because Opus ran on 4–6×
   the tokens after the block. It matters only for the first hour or so.
   `Exclusion` has two new fields, `since` and `demand`; with `since: None` it behaves as before.
2. **Half-life 24 h** (was 48). The JSONL replay at the fitted factor (`cargo run --release --example
   backtest`):

   ```
     6 h: MAE predictor 1.76  linear 1.97  (81 points)  d1 3.5 d2 2.8 d3 2.6 d4 1.5 d5 0.8 d6 0.4 d7 0.5
    12 h: MAE predictor 1.63  linear 1.97  (81 points)  d1 3.5 d2 2.5 d3 2.2 d4 1.2 d5 0.8 d6 0.4 d7 0.5
    24 h: MAE predictor 1.59  linear 1.97  (81 points)  d1 3.5 d2 2.5 d3 1.9 d4 1.0 d5 0.9 d6 0.5 d7 0.5
    48 h: MAE predictor 1.62  linear 1.97  (81 points)  d1 3.5 d2 2.6 d3 1.9 d4 1.0 d5 1.0 d6 0.6 d7 0.5
    96 h: MAE predictor 1.67  linear 1.97  (81 points)  d1 3.5 d2 2.6 d3 1.9 d4 1.1 d5 1.1 d6 0.7 d7 0.4
   ```

   The replay MAE went from 1.62 to 1.59 at the fitted factor and from 2.85 to 2.68 at list prices.
   12–48 h are within noise of each other on three light weeks, and 6 h is clearly worse. I took 24 h on
   grounds other than its score: one day evens out the day/night cycle, and the replay doesn't argue
   against it. During a block the since-block measure decides the forecast, and the half-life barely
   matters (182.0% at reset with either 24 or 48 h on the real data).
3. **Current pace.** `Projection.pace_per_hour` is the larger of two rates. One is the calibrated scale
   times the usable models' usage (the rest during a block, elsewhere included, item 6) over the last
   `pace_window` (2 h). The other is the readings' rate (below). `pace_crosses_at` is
   `now + (100 - current) / pace` when that falls before the reset. Also new is `upper_crosses_at`: when
   `current + (1 + relative spread) * (projected rise)` reaches 100%, from the projection's hourly
   path. All three are in `state.json` with serde defaults.
4. **Tooltip.** Under each projected limit comes `reaches 100% <time>`, else `could reach 100% around
   <time>`, else `stays under 100% at the expected pace`. Then comes
   `at the last 2 h's pace (2.9% an hour): 100% Mon 30 Nov 04:09` or `...: stays under 100%`, and
   `N% of it from elsewhere (claude.ai, other machines)` when that is 0.5% or more. A state file without
   the new fields shows no pace line. The "2 h" in the text is fixed, while `Params::pace_window` is a
   parameter; the daemon uses the default.
6. **Usage elsewhere** (`Elsewhere`, `calibrate_elsewhere` in `src/predict.rs`).
   - Per window, elsewhere is the smallest non-decreasing level that keeps each reading within 1%
     (`ELSEWHERE_TOLERANCE`) of `scale × local usage + level`. It is at least the breakdown's
     non-Claude-Code rows, or, with no breakdown, the old quiet-increment estimate. Once the level has
     risen, the reported value adds the tolerance back.
   - The scale is refitted on stretches where the level is flat. A window's first stretch is fitted from
     the window start, later ones from their first reading (rise in percent against rise in usage). The
     level's value never enters the fit, only the places where it rises. Scale and level are fitted in
     turn until the scale moves by less than 1e-4 (at most 50 rounds). Two simpler versions failed the
     tests. Subtracting the level from cumulative readings with the tolerance left in biased the scale
     about 10% high. Letting the level follow every excess once detected ran away: the scale fell to a
     fifth while the level soaked up local usage.
   - Each elsewhere increase is spread over the time since the previous reading and added, at the scale,
     to the usage that the profile, intensity, spread and token pace are measured from. `current` still
     uses local tokens since the last reading, since nothing else is known between readings.
   - Quantization: the readings' rate runs from the last reading back to the latest one that is at least
     2 h and 3 percent steps before it. Failing the steps, it goes up to 6 h back. With less than 2 h of
     readings there is no readings rate. A whole-percent reading is off by up to 1, so three steps keep
     that error to about a third of the rate, and the 1% tolerance keeps single steps out of elsewhere.
   - `elsewhere` is in `state.json` (serde default 0). Nothing here assumes one projects root. Elsewhere
     is only what the buckets passed in don't explain, so logs synced in from other machines would lower
     it.

### Tests

- New `tests/predict_pace.rs` (5 tests):
  - When Opus takes over at 4× after Fable blocks, the projection is at least 0.9× the new rate.
  - Half an hour after the block, the moved demand gives 1.5–2.5× Opus's old rate.
  - The pace is the last two hours of usable models, and its crossing time matches.
  - A slow pace doesn't cross.
  - The spread crossing comes before the expected one.
- New `tests/predict_elsewhere.rs` (3 tests):
  - 20 h of 1%/h on "another machine" (breakdown all Claude Code) leaves the scale within 3% and
    elsewhere at 19–22%.
  - Whole-percent steps alone give no elsewhere.
  - With 10 h of 2%/h elsewhere and this machine idle, the pace is 1.5–2.5%/h and the remainder is over
    1.3× what it is without it.
- `tests/waybar.rs` has 4 new tests (the new lines, and old files without them). `tests/daemon.rs` checks
  the new state fields. The existing tooltip test gains the "stays under" lines.
- Lint passes. `nix develop -c cargo nextest run --workspace`: 106 passed, 0 skipped.

### The forecast now, on a copy of the real database

`cargo run --release --example forecast_db -- <copy of usage.db> [times]`. The service has had 429s
since 21:58, so the last reading is 82% at 21:58.

```
at Sun 29 Nov 21:58 (the time of the symptom):
  before: 102% ± 9 at reset, reaches 100% Wed 2 Dec 17:29, intensity 10.4
  after:  182.0% ± 38.2, crosses Mon 30 Nov 13:39, could cross Mon 30 Nov 11:02,
          pace 2.91%/h crossing Mon 30 Nov 04:09, intensity 52.6, elsewhere 0.0%, 1% = $46.89
at Sun 29 Nov 22:23 (now):
  after:  82.6% now, 180.2% ± 38.9 at reset, crosses Mon 30 Nov 13:52, could cross Mon 30 Nov 11:16,
          pace 2.46%/h crossing Mon 30 Nov 05:27, intensity 51.7, elsewhere 0.0%
  weekly_scoped Fable: blocked until Thu 3 Dec 00:00
```

The pace says about 6–7 hours, as the user expected. It dropped from 2.9 to 2.5%/h because the user went
idle after 22:00 and the window now includes that. No usage elsewhere is detected: the readings 79→82
match the local tokens at the fitted scale.

### Open

1. The 182% at reset assumes the evening's Opus rate (about 50× the light past weeks) goes on for three
   days, shaped by the profile. That is likely too high. The crossing time is the more useful number, and
   the spread (± 38) reflects the uncertainty. A profile built from heavier weeks will fix this over time.
2. For the first hour of a block, the fallback re-prices the blocked model's tokens at Opus prices, which
   underestimated by about 4× this evening. If the lead prefers moving the blocked model's percent
   unchanged (no re-pricing), it is one line in `moved_demand`.
3. The tooltip's "2 h" is fixed text beside `Params::pace_window`.
4. Elsewhere below 1% per window isn't detected, and the first detection lags by up to the tolerance.
   While a scoped model is blocked, elsewhere is added to the rest, although before the block some of it
   may have been the blocked model's.
5. The daemon calls the predictor with `Params::default()` and `Weights::default()` as before, and no
   signature it uses changed. Merging needs nothing in `daemon.rs` beyond these commits.
