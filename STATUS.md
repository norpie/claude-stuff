# Status (2026-11-30 16:51)

Updated after each stage, and whenever an item below changes. Plans and logs are in `plans/`, and the code
is described in `docs/code.md`.

## Now

- The lead: waits for a week of readings (about 2026-12-06) for stage 4's backtest.
- Workers: none.
- Waiting on you: update the claude-stuff input in `~/repos/nix` and switch jupiter and mars, then run `claude-notify install` on each (it adds only the new waiting Stop hook). Also run `claude mcp add -s user claude-usage -- claude-usage mcp` on mars if not done. Decision 9 in `plans/MILESTONE1.md` is a default you may change. For the self-compact mod on mars: push, then `claude plugin marketplace add` (a clone, or `norpie/claude-stuff`) and `claude plugin install self-compact@claude-stuff`.

## Milestones

- [x] 0. Workflow and workspace setup
- [ ] 1. Usage monitor and waybar module
  - [x] 1. Crate and API client
  - [x] 2. Daemon and store (the service has recorded every 5 minutes since 21:08)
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
    - [x] Deployed
    - [x] Checked on a real reset (weekly, 2026-11-29 23:52Z: detected, both limits zeroed)
    - [x] A scoped limit without past windows forecasts from the weekly profile (deployed on jupiter)
  - [x] 5. Waybar module (in the bar; the tooltip is for you to check)
  - [x] 6. Nix packaging
    - [x] Package and home-manager module in this repo
    - [x] You publish the repo
    - [x] Input and service in `~/repos/nix`; you switch
  - [x] 7. Several machines
    - [x] Sharing through `~/persist`, poll skipping, `sharedDir` option
    - [x] Deployed on jupiter and mars
    - [x] Hosts poll staggered, so only one calls the API
    - [x] Deployed
    - [x] The exit checked with real machines (one host polls, the other skips)
  - [ ] 8. Usage per project and an MCP server
    - [x] Projects in the token data; `claude-usage mcp` with four tools
    - [ ] Deployed and registered on jupiter and mars; a session answers from the tools
- [ ] 2. Desktop app
- [x] 3. Notifications to the phone (`claude-notify`, `plans/MILESTONE3.md`; started before the desktop app)
  - [x] 1. Crate, ntfy client and reachability (checked on the phone at home and away, and a button answer)
  - [x] 2. Hook mode and `notify` (checked from real sessions on the phone's topic)
  - [x] 3. `ask` and answers (checked with a tap on the phone)
  - [x] 4. Nix packaging and deploy
    - [x] Package, home-manager options, `claude-notify install`, question pruning
    - [x] ntfy behind nginx on jupiter (`:2587`, Tailscale cert) and the client options, in `~/repos/nix`
      uncommitted for you to review; secrets generated
    - [x] Deployed on jupiter, the phone subscribed to the new server
    - [x] Deployed on mars; a session there asked and got the tapped answer
  - [x] 5. Waking an idle session
    - [x] An `asyncRewake` hook wakes an idle session (checked by hand)
    - [x] The waiter, installed by `claude-notify install` (merged; needs the new build and `install` again on each machine)
    - [x] Checked live: an answer wakes an idle session

## Other

- [x] self-compact mod in `plugins/` replaces the old `claude-compact` scripts, MCP server and hooks (idle timer dropped); installed on jupiter
- [ ] Installed on mars
