# Status (2026-11-29 20:20)

Updated after each stage, and whenever an item below changes. Plans and logs are in `plans/`, and the code
is described in `docs/code.md`.

## Now

- The lead: reviewing the workers when they report. Next for the lead: the session-limit fallback in
  `src/api.rs` and the ingester state in SQLite, both after stage 2 merges.
- Workers: stage 2 (`briefs/m1-s2-daemon-store.md`) and stage 4 (`briefs/m1-s4-predictor.md`), in parallel.
- Waiting on you: nothing now. At stage 6 the lead will ask you to publish the repo for the nix input.

## Milestones

- [x] 0. Workflow and workspace setup
- [ ] 1. Usage monitor and waybar module
  - [x] 1. Crate and API client
  - [ ] 2. Daemon and store
  - [x] 3. JSONL ingestion (its state goes into SQLite after stage 2)
  - [ ] 4. Predictor and backtest
  - [ ] 5. Waybar module
  - [ ] 6. Nix packaging
- [ ] 2. Desktop app
