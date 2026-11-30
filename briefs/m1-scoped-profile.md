# Brief: a scoped limit without past windows forecasts from the weekly limit's profile, not linearly

Role: worker. Branch: `worktree-m1-scoped-profile` from `main`. Files it may touch:
`crates/claude-usage/src/predict.rs`, `crates/claude-usage/src/predict/*.rs`,
`crates/claude-usage/tests/predict*.rs` (a new `tests/predict_scoped.rs` is fine), test fixtures under
`crates/claude-usage/tests/fixtures/`, `crates/claude-usage/examples/*.rs`, and this brief.

## The symptom

After the weekly reset at 2026-11-29T23:52:56Z (the API zeroed both `weekly_all` and `weekly_scoped:Fable`;
the reset time stayed 2026-12-02T23:00Z), the Fable forecast has been linear. It went 329% at 13 minutes after
the reset, then swung 152–216%, and at 10:19Z on 2026-11-30 said 116% ± 49, crossing 2026-12-02T13:19Z. Fable
had been flat at 17% since about 05:30Z: the overnight burst is extrapolated at a constant 1.6%/h. Over the
same span `weekly_all` used the profile (3 windows) and moved from 55% to 78% to 75%, which is reasonable.

## The evidence

- `journalctl --user -u claude-usage --since "2026-11-29 23:30"`: one line per poll with each limit's
  forecast at reset and the detected reset.
- `~/.local/state/claude-usage/state.json` at 10:19Z: `weekly_scoped:Fable` has `method: linear`,
  `profile_windows: 0`, `residuals: 0`, `scale: 0.0441`; `weekly_all` has `method: profile`,
  `profile_windows: 3`, `scale: 0.0217`, `intensity: 33.7`. `factors.fable: 2.246`.
- Database: `~/.local/state/claude-usage/usage.db` (open read-only; no `sqlite3` on the host, use the
  crate's `Store` or rusqlite in an example). Readings run from before the reset to now. Copy it to your
  worktree's scratch area before use; never write to the live one.
- Code: `Pace::measured` in `crates/claude-usage/src/predict.rs` (~line 1199) returns `Pace::Linear` when
  `Profile::build` (~line 768) finds no complete past window inside the usage's coverage. For Fable's scope the
  coverage evidently starts too late for a past week; confirm why before changing anything.

## What was ruled out, and how

- Reset detection is not the problem: `state.json` `resets` shows both limits zeroed at 23:52:56Z,
  `ambiguous: false`, and `level_from` is the reset.

## What a good answer looks like

- When a scoped limit's own profile has no windows, its pace uses the shape of the all-model profile (the
  hour-of-week usage from past windows of all tokens), scaled to the scoped limit's expected share. Pick the
  share from the scoped usage's recent fraction of the all-model weighted usage (in the current window, or a
  longer span if that's better supported; measure), converted with the scoped limit's own scale. Intensity
  should work as for any profile, so five idle hours pull the projection down.
- Keep the linear fallback for when neither profile exists.
- `method` in the forecast and state should make the borrowed profile visible (e.g. a field or a method
  variant); keep the state.json change additive (same `version: 2`) and the waybar/MCP readers working.
- Tests: a scoped limit with no own history but a weekly history gets a profile forecast; a burst followed
  by idle hours projects lower than linear; the linear fallback still applies with no history at all.
- Measurement: replay tonight's readings (from the copied database) through the forecast at, say, each
  hour from 00:00Z to now, old code against new, for both limits, and put the table in Findings. The
  weekly forecast must not change. Say what the new Fable numbers would have been.
- Lint and full tests pass (commands in `CLAUDE.md`). Commit on your branch; don't merge.
- Stop any process you start before reporting.

## Findings
