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

Written 2026-11-30, from a copy of `usage.db` taken at 10:22Z (live files untouched).

### Why Fable went linear

Coverage was not the cause: the bucket history starts 2026-10-29T20:15Z for every scope, so the Fable
profile also had three past windows to look at. Fable simply has no tokens in them. The first Fable bucket
is 2026-11-26T21:43Z (`claude-fable-5-1`, then `claude-fable-5-2` from 11-28), inside the current window
(11-25T23:00Z to 12-02T23:00Z; the 23:52Z reset was inside it). Weighted usage per window, default weights:

| window ending | all models | Fable |
|---|---|---|
| 12-02 (current) | 3316 | 1189 |
| 11-25 | 65 | 0 |
| 11-18 | 379 | 0 |
| 11-11 | 250 | 0 |

`Profile::build` therefore returned `windows: 3` with a total of 0, and `Pace::measured` fell back to linear
on `total <= 0`. (`state.json` shows `profile_windows: 0` because the daemon writes 0 for linear.)

### What changed (commit ab07614)

- `forecast_with_resets` takes `all: Option<&Usage>`; `forecast_limits` passes all models' usage for
  `weekly_scoped` limits only. When the scoped usage's own profile is empty, `Pace::measured` builds all
  models' profile at `scale * share` instead. The intensity is measured on the scoped usage against it, as
  for any profile, so idle scoped hours pull it down. The spread uses all models' residuals (relative
  errors, so the scale doesn't matter). Linear stays when neither profile exists or the share is 0.
- The share is the scoped models' part of all models' weighted usage (with the fitted factors, local
  tokens only) from the window start to now. Measured over tonight (table below, last four columns), the
  window share stayed at 0.56–0.57 at every hour, while since-reset ran 0.48–0.60, the last 24 h
  0.50–0.66 and the last 6 h 0.05–0.58. The window span is also the one that doesn't count idle hours
  twice: the intensity already weighs recent hours more.
- `Method::Borrowed { windows, intensity, share }`. In `state.json`, `method` stays `"profile"` so the
  waybar and MCP readers are unchanged, and a new `borrowed_share` (null otherwise) shows the borrowing;
  `version` stays 2, and old files read with it null.
- `src/daemon.rs` is outside this brief's file list: its match on `Method` must cover the new variant, and
  the state field lives there. The edit is the field and that match arm only.
- Tests in `tests/predict_scoped.rs`: borrowed with no own history (method, share, residuals); a burst then
  five idle hours gives a lower intensity and projection than at the burst's end and stays under linear
  (47.3% vs 57.6%); own history keeps `Method::Profile`; no history at all stays linear.

### Replay, old against new (commit c992a4a, `examples/scoped_replay.rs`)

`weekly_all` is identical in both runs at every hour (same current, expected, spread, intensity).
Fable, expected at reset ± spread, crossing:

| at (UTC) | Fable now | old (linear) | new (borrowed) | intensity | share | all models at reset |
|---|---|---|---|---|---|---|
| 00:00 | 0.3 | 194.1 ± 96.9, Tue 12:30 | 63.9 ± 29.2, never | 30.2 | 0.57 | 53.8 |
| 01:00 | 4.0 | 257.5 ± 126.7, Tue 03:29 | 73.1 ± 31.8, never | 31.5 | 0.57 | 59.8 |
| 02:00 | 7.0 | 235.1 ± 114.0, Tue 06:08 | 75.5 ± 31.2, never | 32.5 | 0.57 | 64.7 |
| 03:00 | 7.0 | 159.7 ± 76.3, Tue 20:25 | 74.6 ± 30.6, never | 31.9 | 0.57 | 65.0 |
| 04:00 | 10.0 | 173.4 ± 81.7, Tue 16:53 | 78.9 ± 31.0, never | 32.4 | 0.56 | 69.7 |
| 05:00 | 15.1 | 210.0 ± 97.5, Tue 09:44 | 87.1 ± 32.0, never | 34.6 | 0.57 | 74.9 |
| 06:00 | 17.0 | 197.6 ± 90.3, Tue 11:52 | 88.3 ± 31.2, never | 35.0 | 0.57 | 77.5 |
| 07:00 | 17.0 | 169.9 ± 76.4, Tue 17:45 | 86.4 ± 30.0, never | 34.6 | 0.57 | 78.3 |
| 08:00 | 17.0 | 148.9 ± 66.0, Tue 23:38 | 84.4 ± 28.8, never | 34.1 | 0.56 | 78.6 |
| 09:00 | 17.0 | 132.6 ± 57.8, Wed 05:30 | 82.1 ± 27.4, never | 33.5 | 0.56 | 78.7 |
| 10:00 | 17.0 | 119.5 ± 51.2, Wed 11:23 | 79.4 ± 25.9, never | 32.8 | 0.56 | 76.4 |
| 10:19 | 17.0 | 115.9 ± 49.4, Wed 13:15 | 78.3 ± 26.2, never | 32.4 | 0.56 | 75.5 |

The new Fable forecast moves between 64% and 88% instead of 116–258%, and falls from 88% to 78% over the
idle hours since 06:00. Reproduce with
`cargo run --release --example scoped_replay -- <copy of usage.db> 2026-11-30T00:00:00Z 2026-11-30T10:19:00Z`.

### Still open

- Both limits run at an intensity of about 30–35: this window's all-model usage (3316) is 9–50 times any
  past window's (65–379), so the past profile's level says little and the intensity carries the forecast.
  That is the weekly forecast's behaviour, unchanged here, but the borrowed profile inherits it.
- The borrowed profile is built from local all-model tokens without `weekly_all`'s elsewhere series,
  which `forecast_with_resets` for the scoped limit doesn't have. Tonight `weekly_all`'s elsewhere was
  2.3%, so the effect is small.
- The MCP `usage_now` doesn't show `borrowed_share` (`src/mcp.rs` is outside the file list); it reports
  `method: "profile"` for a borrowed forecast.
