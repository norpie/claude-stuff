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

## Findings
