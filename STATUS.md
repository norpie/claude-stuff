# Status (2026-11-29 20:41)

Updated after each stage, and whenever an item below changes. Plans and logs are in `plans/`, and the code
is described in `docs/code.md`.

## Now

- The lead: the real daemon is recording since 20:41 (state in `~/.local/state/claude-usage/`); reviewing
  the workers when they report. Stage 5 (waybar) next, once forecasts are in `state.json`.
- Workers: `briefs/m1-wire-forecast.md` (ingest and forecasts in the daemon) and
  `briefs/m1-weights-session.md` (per-model weights, decision 9, session fallback), in parallel.
- Waiting on you: nothing blocking. Decision 9 in `plans/MILESTONE1.md` (a blocked Fable limit is left out of
  the weekly forecast) is a default you may change. At stage 6 the lead will ask you to publish the repo for the nix input.

## Milestones

- [x] 0. Workflow and workspace setup
- [ ] 1. Usage monitor and waybar module
  - [x] 1. Crate and API client
  - [ ] 2. Daemon and store (merged; the hour-long run started 20:41)
  - [x] 3. JSONL ingestion
    - [ ] Ingester state and buckets in SQLite, ingested by the daemon, forecasts in `state.json`
  - [ ] 4. Predictor and backtest (code merged; the exit waits on a week of daemon readings)
    - [ ] Fit a Fable weight from `weekly_scoped_shares`
    - [ ] Leave a blocked model out of `weekly_all`'s forecast (decision 9)
    - [ ] Session limit fallback by `group`
  - [ ] 5. Waybar module
  - [ ] 6. Nix packaging
- [ ] 2. Desktop app
