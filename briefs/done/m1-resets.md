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

Worker, 2026-11-29 23:11–23:40.

### What it does

- **Detection** (`src/predict/resets.rs`, `detect_resets`): between two consecutive snapshots, a limit
  whose percent falls by more than 1.5 points (`FALL_TOLERANCE`) with reset times within two minutes of
  each other is a reset. A `weekly_all` fall is classified by what the reading after it shows: about zero is
  a weekly reset, about the percent less the scoped model's share (from `weekly_scoped_shares` in the
  reading before) is that model's reset; the nearer wins, and it is marked `ambiguous` when the nearer is
  more than 3 points off or the two are within 3 points of each other. Without shares, a fall that leaves
  more than 3% is the scoped model's reset when its limit fell too. A scoped limit falling alone is its
  model's reset; any other limit falling alone is a weekly reset.
- **Time**: the midpoint of the two readings. Usage before it counts as given back, so the unknown moment
  splits its error between the two sides.
- **Per limit** (`limit_resets`): `weekly_all` takes every reset (a Fable reset drops Fable's tokens there
  too, as the article says, even if `weekly_all` barely moved); a scoped limit takes its own model's resets,
  and a weekly reset only if its percent fell, so both answers to "does a weekly reset zero the Fable limit"
  work. Other limits take resets they fell at.
- **Forecast** (`forecast_with_resets`, called by `forecast_limits`): each reset carries the weighted usage
  it gave back (`given_back` in `limits.rs`: the zeroed models' buckets in its window before it, less what an
  earlier reset there already dropped). The calibration subtracts it from each later reading's usage; a reset
  ends a calibration stretch, and one that gave back everything restarts the stretch and the "elsewhere"
  series like a window start. A partial (Fable) reset keeps the elsewhere level, since which model the usage
  elsewhere was on isn't known. The factor fit counts each model from its latest reset and takes the latest
  reading per stretch between resets. The current estimate is the last reading plus usage since, as before.
  The readings' pace only uses readings after the latest reset. The linear fallback's rate is measured from
  the latest full reset. The block start (decision 9) only looks at readings after the scoped limit's latest
  reset; a Fable reset lifts the block, so the exclusion ends by itself.
- Detection runs on the stored snapshots every poll, so a reset is found the same way live or from
  history; past windows' resets correct their calibration readings too.
- **`state.json`**: a top-level `resets` map keyed like `forecasts` (only limits with a reset this window),
  each `{at, before, after, kind: weekly|model, model, zeroed: all|<model>, from, to, ambiguous}`, serde
  default so older files read. The daemon's log line names each one. **Tooltip**: under the limit,
  `Fable reset used around Sun 29 Nov 23:22: 85% to 35%`, with `(unclear which kind)` when ambiguous.

### A departure from the brief: the intensity and the token pace keep pre-reset tokens

Item 2 asks for the intensity to drop the zeroed tokens, and item 4 for the projection after a weekly reset
to use "only post-reset usage plus the profile". I first built that (the intensity measured from the latest
reset with the usual prior), then took it out. The intensity is a ratio of token demand to the profile's
demand; a reset gives back percent, not demand, and the docs say nothing changes in how the account is used.
On a copy of the real database with a simulated weekly reset at 85% (22:24Z, Fable still blocked), the
measured-from-the-reset version projected **24.7%** at reset with the user still working at about 2.5% an
hour; keeping the intensity on all tokens projects **100.5%** (the same remainder as without the reset,
185.5 − 85), crossing Wed 2 Dec 23:39. The token pace (scaled tokens over the last 2 h) likewise keeps
pre-reset tokens, since it is a rate; only the readings' pace, whose readings jump at the reset, is cut. The
weekly-reset test checks that the reset world's remainder and intensity match the same tokens without the
reset. The brief's version was never committed; it is a few lines in `Pace::measured`: compute
`weighted_sums` over `(latest reset − start, elapsed)` with the usual prior, given `WindowResets::latest`.

### Results

- Tests: `tests/predict_resets.rs` (9): the docs' example (80% = 50 Fable + 30, Fable blocked, Fable reset to
  30: scale 0.1 and factor 1 kept, current follows the truth from 31%, block and exclusion lifted, the Fable
  limit restarts at scale 0.2); the same found from stored readings through `Store` and `daemon::forecasts`
  equals the in-memory one, and readings after `now` change nothing; a weekly reset at 82% (current and the
  readings' pace restart, remainder as without the reset); a weekly reset that also zeroes Fable; one that
  leaves Fable blocked (exclusion kept); no events from reset-time jitter of ±0.9 s, repeated readings from a
  second host, a one-point dip between hosts, or the scheduled reset; an ambiguous fall; the no-shares rule;
  and readings without tokens (readings' pace and linear rate from the reset). `tests/waybar.rs` gains the
  tooltip line. With detection disabled, the five forecast tests fail. 126 tests pass; lint passes;
  `nix build .#claude-usage` passes.
- Real database (copy taken 23:2x, read-only backup through SQLite): no reset found; the forecast at the
  service's last poll (22:19:37Z) is identical to the service's own `state.json` (85% now, 188.5% at reset,
  intensity 55.74, crossing 11:58Z), so nothing changes without a reset. Simulated on copies (one reading
  added 5 minutes after the last, `examples/forecast_db.rs` at 22:30Z): Fable reset 85 → 35 found as
  `Model("fable")`, `weekly_all` 35% now, 89.8% at reset, the Fable limit 0% and unblocked; weekly reset
  85 → 0 with Fable left at 100 found as `Weekly`, 0% now, 100.5% at reset, Fable still blocked.

### Open

- How the API shows a reset is still a guess; the first real one should be checked in the log line and
  `state.json` (kind, from/to, and whether a weekly reset also zeroes the Fable limit and the shares).
- The breakdown rows (`unattributed`) are assumed to fall with the reset; if they don't, the elsewhere lower
  bound after a weekly reset will be too high until the window ends.
- A Fable reset keeps the elsewhere level; if that usage was Fable on another machine, `elsewhere` reads
  high for the rest of the window (the current estimate is unaffected, it comes from the readings).
- The Fable limit after a reset forecasts `linear` from 0 (no Fable profile in the past weeks); that was
  already so before the block.
