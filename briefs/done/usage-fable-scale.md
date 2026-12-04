# Brief: the daemon's Fable-scoped scale is about 100 times too small

Role: worker. Branch: `worktree-fable-scale` from `main`. Files it may touch: `crates/claude-usage/` (its
`src/` and tests). Not `docs/code.md`, `STATUS.md`, `plans/` or other briefs: list what they should gain in
Findings and the lead adds it.

## The symptom

`spend` stage 2 (12-04 20:42, `briefs/done/spend-s2-app.md`): a test session's Fable agent came to 0.005% of
the all-models weekly limit but under 0.001% of the Fable-scoped weekly limit; about 0.012% was expected.
The hub reads its rates from the daemon's `state.json`, and the daemon's own figures agree with it:
`usage_now` at 20:29 gave the Fable limit 21% with `elsewhere` 20.835 (`elsewhere_share_of_current`
0.992), so the daemon attributes almost none of the Fable limit's use to the logged Fable tokens.

## The evidence

A read-only triage at 20:47 (no runs):
- The hub applies the stored scale correctly (`crates/claude-usage/src/spend.rs:67-72, 93, 124-142`), and
  the daemon uses the same value for `current` and `elsewhere` (`predict.rs:992-1009`), written by
  `daemon.rs:403-486`.
- The user's `state.json` (read-only; find its path from the daemon's config): `forecasts["weekly_scoped:Fable"].scale`
  = 0.0003767745259404444 (line ~109); all-models scale 0.0188209; Fable's share data (lines ~66-67) says
  Fable used 11% of weekly with a 50% allowance, which implies a Fable scale of about 2 × 0.0188209 =
  0.0376. The stored value is that divided by 100 within 0.1%, which points to a percent-versus-fraction
  units error somewhere in the scoped fit (`predict.rs:530-640`, fed by `predict/limits.rs:107-121`). Where
  it enters wasn't found.
- Window and model match were ruled out: the window start agrees with the daemon's (`predict/limits.rs:110`,
  `predict.rs:979-981`), and the factor fit yields a `fable` factor, so Fable tokens are matched.

## Testing

- Don't stop, replace or write to the user's running `claude-usage` daemon, its `state.json` or its
  `usage.db`. To look at the real inputs, copy `usage.db` with its `-wal` and `-shm` files (and
  `state.json`) into a new empty directory under `/tmp/fable-scale/` and work on the copy; a second daemon,
  if you run one, gets its own paths and is stopped by PID at the end.
- No phone needed.

## What a good answer looks like

The place where the factor of 100 enters, with the line, and a fix; a test that fails before it (a scoped
limit whose readings and buckets imply a known scale, fitted to that scale). Run the fixed fit on the copy
of the user's data: the Fable scale near 0.0376 (or whatever the data supports, with the reason), and the
Fable `elsewhere` falling to what logged use doesn't explain. Check the all-models fit is unchanged. Lint
and all tests pass. Findings: the cause, the before and after figures, whether stored state needs a refit
or migration once deployed, and lines for `docs/code.md` if any.

## Steps

The cause was found before any code (see Findings, 20:50): `fit_stretches` anchors each new flat stretch at
the reading whose excess raised the level, a reading high by selection, so the rises measured from it come
out low and the scale-and-level rounds walk the scale down until the level soaks up the local usage.

1. A failing test in `crates/claude-usage/tests/predict_elsewhere.rs`: bursty local usage (busy and idle
   hours, uneven amounts), readings every 5 minutes floored to whole percents, nothing elsewhere, over two
   windows; `calibrate` must come within 3% of the true scale and `forecast`'s `elsewhere` stay under 2%.
   Check: it fails on the current code.
2. The fix in `crates/claude-usage/src/predict.rs` (`fit_stretches` only): each later stretch gets its own
   intercept (its readings' percent and usage taken from their means over the stretch) instead of being
   measured from its first reading; a window's first stretch stays through the origin less its level.
   Check: the new test and the whole suite pass, lint passes; `forecast_db` on the copy in
   `/tmp/fable-scale/copy2/` gives a Fable scale near the data's 0.048 and `elsewhere` near 0.

Built by me: two steps, one of them a probe-backed fix to one function, so no coder.

## Findings

- 20:50 Reproduced on a copy (`/tmp/fable-scale/copy1`, migrated copy in `copy2`) with
  `cargo run --release --example forecast_db -- /tmp/fable-scale/copy2/usage.db 2026-12-04T19:45:00Z`:
  Fable scale 0.000376, elsewhere 20.8%, as in `state.json`. Debug prints in `calibrate_elsewhere` (patch kept
  at `/tmp/fable-scale/debug.patch`, not committed) show the readings are plainly linear in Fable usage
  (98% at $2053 of factored Fable usage last window, 21% at $437 this one: about 0.048 per $), and the first
  fit (`fit` with elsewhere at its lower bound) gives 0.0483. The scale-and-level rounds then go
  0.0483, 0.0456, 0.0433, 0.0360, 0.0285, 0.000376 and stop there.
- There is no percent-versus-fraction error: the ratio to the brief's 0.0376 being 100 is a coincidence. The
  0.0376 expectation was itself low, since the all-models scale (0.0188) is pulled down by the same fault:
  its first fit is 0.0248 and the 50 rounds walk it to 0.0188 without converging. The share data agrees with
  the first fits: Fable 11 points of weekly on $447 factored Fable usage is 0.0246 per $, the rest 18 points
  on about $722 is 0.0249, and the Fable limit at 50% allowance is twice that, about 0.049.
- Cause: `fit_stretches` (`predict.rs`, the `match &anchor` arms) starts a new stretch at the reading where
  the level rose, and measures later readings' rise from it. That reading is where the percent ran ahead of
  `scale × usage` by more than the tolerance, so it is high by selection and the rises measured from it are
  low. A lower scale makes more level rises, each with a high anchor: the rounds feed on themselves.
  `briefs/done/m1-pace.md` item 6 records an earlier runaway of the same kind; the tests there have even
  usage, so quantization noise never triggers it.
- 20:53 Step 1: `uneven_usage_with_nothing_elsewhere_keeps_the_scale` in `tests/predict_elsewhere.rs`. Even
  bursty usage alone didn't trigger it (whole-percent floors stay within the 1% tolerance at the true
  scale); it takes the limit counting some hours faster than the weights do, as cache-heavy and
  output-heavy sessions do. With each busy hour counted at ±40% (seed 7; the initial fit's rms 0.61, near
  the real Fable limit's 0.57) the old code gave scale 0.0168 against 0.2 and elsewhere 41 of 45%.
- 20:54 Step 2, `f312d88`: later stretches in `fit_stretches` are demeaned (own offset) instead of measured
  from their first reading. The test gives 0.184 for seed 7 (8% low, kept as the test's seed as the worst
  case) and 0.193-0.200 for seeds 1, 2, 3, 11, 42, elsewhere 0-3.3%. The test allows 10% and 5%. What's
  left of the bias is the envelope's: hours the limit counts faster than the weights still read as
  elsewhere, and the stretches left are the slower-counted ones.
- On the copy at 19:45Z (`forecast_db`), before and after:
  - Fable: scale 0.000376 to 0.0468, elsewhere 20.8% to 1.4%, at reset 55.7% to 70.0% ± 24.5,
    1% = $2659 to $21.37.
  - All models: scale 0.0188 to 0.0229, elsewhere 7.3% to 2.5%, at reset 95.7% to 96.4% ± 35.3,
    1% = $53.15 to $43.57. This one changes too: it had the same fault (first fit 0.0248, 50 rounds
    walking down without converging), and the share data put it near 0.0247.
  - Fable over all models: 2.04, against the 50% allowance's 2.
- Lint and all 627 workspace tests pass.
- Deployed daemon: no migration. The scale isn't stored as an input: `daemon.rs` reruns `forecast_limits`
  over `usage.db` on every poll, so the new binary rewrites `state.json` with the refitted scales on its
  first poll. The hub's spend shares follow from that file.
- For `docs/code.md`: nothing new to place; if the claude-usage section describes `fit_stretches`, it should
  say later stretches are fitted with their own offset. For `briefs/done/m1-pace.md` item 6's history: a
  third runaway, from anchoring stretches at the reading that raised the level.
