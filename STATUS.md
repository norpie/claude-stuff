# Status (2026-11-29 21:06)

Updated after each stage, and whenever an item below changes. Plans and logs are in `plans/`, and the code
is described in `docs/code.md`.

## Now

- The lead: the real daemon runs on the latest build since 20:58 (state in `~/.local/state/claude-usage/`),
  backing off a 429 from the endpoint. Stage 6's part in this repo is done.
- Workers: none.
- Waiting on you: `./switch.sh` in `~/repos/nix` (stage 6). The changes there are left uncommitted for you.
  Decision 9 in `plans/MILESTONE1.md` is a default you may change.

## Milestones

- [x] 0. Workflow and workspace setup
- [ ] 1. Usage monitor and waybar module
  - [x] 1. Crate and API client
  - [ ] 2. Daemon and store (merged; the hour-long run started 20:53)
  - [x] 3. JSONL ingestion
    - [x] Ingester state and buckets in SQLite, ingested by the daemon, forecasts in `state.json`
  - [ ] 4. Predictor and backtest (code merged; the exit waits on a week of daemon readings)
    - [x] Fit a Fable weight from `weekly_scoped_shares`
    - [x] Leave a blocked model out of `weekly_all`'s forecast (decision 9)
    - [x] Session limit fallback by `group`
    - [x] Shares stored, and the daemon forecasting through `forecast_limits`
  - [x] 5. Waybar module (in the bar; the tooltip is for you to check)
  - [ ] 6. Nix packaging
    - [x] Package and home-manager module in this repo
    - [x] You publish the repo
    - [ ] Input and service in `~/repos/nix`; you switch
- [ ] 2. Desktop app
