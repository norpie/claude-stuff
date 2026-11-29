# Status (2026-11-29 23:50)

Updated after each stage, and whenever an item below changes. Plans and logs are in `plans/`, and the code
is described in `docs/code.md`.

## Now

- The lead: the service runs on jupiter; after the deploy, check stage 7's exit and stage 2's hour of
  readings, then wait for a week of readings (about 2026-12-06) for stage 4's backtest.
- Workers: `briefs/m1-s8-mcp.md` (usage per project and the MCP server).
- Waiting on you: switch jupiter and mars (the lock points at `a4f9a59`), then the weekly reset as a live
  test when you're ready. Decision 9 in `plans/MILESTONE1.md` is a default you may change.

## Milestones

- [x] 0. Workflow and workspace setup
- [ ] 1. Usage monitor and waybar module
  - [x] 1. Crate and API client
  - [ ] 2. Daemon and store (merged; the hour-long run is on the service since 21:08)
  - [x] 3. JSONL ingestion
    - [x] Ingester state and buckets in SQLite, ingested by the daemon, forecasts in `state.json`
  - [ ] 4. Predictor and backtest (code merged; the exit waits on a week of daemon readings)
    - [x] Fit a Fable weight from `weekly_scoped_shares`
    - [x] Leave a blocked model out of `weekly_all`'s forecast (decision 9)
    - [x] Session limit fallback by `group`
    - [x] Shares stored, and the daemon forecasting through `forecast_limits`
    - [x] Forecast after a block follows the switch to other models; current-pace run-out in the tooltip
    - [x] Usage the local logs can't explain as an "elsewhere" stream
    - [x] Deployed
    - [x] Limit resets used mid-window (weekly and Fable) handled
    - [ ] Deployed; checked on a real reset
  - [x] 5. Waybar module (in the bar; the tooltip is for you to check)
  - [x] 6. Nix packaging
    - [x] Package and home-manager module in this repo
    - [x] You publish the repo
    - [x] Input and service in `~/repos/nix`; you switch
  - [ ] 7. Several machines
    - [x] Sharing through `~/persist`, poll skipping, `sharedDir` option
    - [x] Deployed on jupiter and mars
    - [x] Hosts poll staggered, so only one calls the API
    - [ ] Deployed (lock updated; you switch)
    - [ ] The exit checked with real machines
  - [ ] 8. Usage per project and an MCP server (worker on it)
- [ ] 2. Desktop app
