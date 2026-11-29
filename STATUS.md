# Status (2026-11-29 20:33)

Updated after each stage, and whenever an item below changes. Plans and logs are in `plans/`, and the code
is described in `docs/code.md`.

## Now

- The lead: reviewing the workers when they report. Next for the lead: the session-limit fallback in
  `src/api.rs` and the ingester state in SQLite, both after stage 2 merges.
- Workers: stage 2 (`briefs/m1-s2-daemon-store.md`).
- Waiting on you: nothing blocking. Decision 9 in `plans/MILESTONE1.md` (a blocked Fable limit is left out of
  the weekly forecast) is a default you may change. At stage 6 the lead will ask you to publish the repo for the nix input.

## Milestones

- [x] 0. Workflow and workspace setup
- [ ] 1. Usage monitor and waybar module
  - [x] 1. Crate and API client
  - [ ] 2. Daemon and store
  - [x] 3. JSONL ingestion (its state goes into SQLite after stage 2)
  - [ ] 4. Predictor and backtest (code merged; the exit waits on a week of daemon readings)
    - [ ] Fit a Fable weight from `weekly_scoped_shares`
    - [ ] Leave a blocked model out of `weekly_all`'s forecast (decision 9)
  - [ ] 5. Waybar module
  - [ ] 6. Nix packaging
- [ ] 2. Desktop app
