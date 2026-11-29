# Brief: keep the scoped shares on the snapshot and in the store, and forecast through `forecast_limits`

Role: chore. Branch: `worktree-m1-shares` from `main`. Files it may touch: `crates/claude-usage/src/api.rs`,
`src/store.rs`, `src/daemon.rs`, `src/predict/factors.rs`, `src/predict/limits.rs` (only for a call
signature), `tests/api.rs`, `tests/store.rs`, `tests/daemon.rs`, `tests/predict_weights.rs`,
`examples/backtest.rs`. Another worker is on `src/main.rs`, `src/lib.rs` and a new `src/waybar.rs`; don't
touch those. `api::fetch` and `api::parse_snapshot` keep their signatures (main.rs calls `fetch`).

## The symptom

The weights merge (`827bf34`, findings in `briefs/m1-weights-session.md`) returns `weekly_scoped_shares`
in a separate `api::Response` that the store doesn't keep, and the daemon still calls `predict::forecast`
per limit, so the fitted Fable factor and decision 9 never reach `state.json`.

## What a good answer looks like

1. `api::Snapshot` gets `#[serde(default)] pub scoped_shares: Vec<ScopedShare>`, filled by
   `parse_snapshot` and `fetch`. Remove `Response`, `parse_response` and `fetch_response`; move their
   callers and tests to `parse_snapshot`/`fetch`.
2. `predict::share_reading(&Snapshot)` reads `snapshot.scoped_shares` (drop the second parameter); update
   callers.
3. Store migration 3: a table for the shares (snapshot id, kind, model, used and allowance percent), written
   by `insert` and read back by `latest` and the range query, so a stored snapshot equals the fetched one.
   Test: upgrade a schema-2 database made by the current code; round trip with shares.
4. `daemon::forecasts` calls `predict::forecast_limits(now, snapshots, share_readings, buckets,
   coverage_start, &Weights::default(), &Params::default())`, with share readings from every stored
   snapshot that has shares. Keep the `catch_unwind` and the per-limit null on failure. In `state.json`
   (stays version 2; the fields are additive): each projected entry gains `excluded` (models left out of
   the remainder) and `excluded_until`; a top-level `factors` object maps model to fitted factor.
5. Update the daemon test's expectations where the new forecast changes them, and say why in the commit
   message. Lint and `nix develop -c cargo nextest run --workspace` pass with no skips.

Don't touch the running daemon or `~/.local/state/claude-usage/`. Write what you did and anything left
open under Findings.

## Findings
