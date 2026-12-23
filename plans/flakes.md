# Plan: `flakes`, the tests that fail under load (2026-12-23)

PLAN.md's `flakes`.

## Where it starts

The faults in `briefs/flakes.md`, from `briefs/done/timing-tests.md`, `parity.md` (16:03) and the 12-22
`attach` landing.

## Decisions

1. **Exit (lead, 12-23):** each fault fixed or explained, and a week of landings with no rerun for any of them.

## Stages

1. **Fix or explain each** (`briefs/done/flakes.md`).

## Left open

## Log

- 2026-12-23 03:40 Started on the user's go (`briefs/done/flakes.md`).
- 2026-12-23 04:21 Every fault has a cause and a fix (`briefs/flakes.md`, Findings). Two were real faults in the hub: a failed
  write at login lost a paired device, and an abandoned login handled late replaced the client's token. The rest were
  a 300 ms login timeout, a test repo built with two `git` processes per commit, and a wheel tick timed by the clock.
- 2026-12-23 04:33 Landed (d003fba); the hub fixes need the hub redeployed. Left: the week of landings with no rerun, to 12-30.
