# Brief: the locks view in the TUI (`lockview` stage 3)

Role: worker. Branch: `worktree-lockview-s3` from `main`. Files it may touch: `crates/claude-tui/` (the side pane's
Locks line in `src/side_ui.rs`, `LocksView` in `src/help_ui.rs` or a new `src/locks_ui.rs`, the client state that
keeps the hubs' messages, `src/style.rs` for any new colour, tests), `docs/code.md`'s TUI entry, this brief. Not
`crates/claude-hub` (stage 2 landed it) or `crates/claude-app` (stage 4 runs beside you).

## Where it stands

Not started.

## The symptom

What has to exist: the TUI shows each machine's locks and landings from the hub's `ServerMsg::Locks` (stage 2,
`crates/claude-hub/src/protocol.rs`: `LocksInfo`, `LockResource`, `LockRun`, `LandingRun`; reader in
`crates/claude-hub/src/server/locks.rs`; findings in `briefs/done/lockview-s2.md`). Read `plans/lockview.md`
(Decisions, Design) first. The placeholders are the side pane's `Locks  not tracked yet  K` line and `LocksView` on
`K`; the redesign's sketch is `briefs/redesign-study-renders/21-locks-80.txt`. Follow the redesign's look
(`style.rs`, the full-view header and footer, `plans/redesign.md`).

## What a good answer looks like

- **The view (`K`)**: per machine (hubs merged, one block per machine with the `locks` feature), each resource with
  holders, then waiters marked as queued in no fixed order, each with repo, session (a link that opens the session
  when `session_id` is set), command, mode for the machine, and how long, updating as messages come; then the
  landings with repo, branch, step and how long. Holds past 10 minutes (30 for a `build`) stand out (decision 5).
  Resources with nothing held or waiting fold into one line; with nothing anywhere, an empty state.
- **The side line**: a short summary in place of `not tracked yet` (e.g. what holds the machine and how many wait,
  landings running), with the long-hold mark there too. A hub without the `locks` feature: `not tracked` for it.
- Durations tick without a new message.
- Tests with the test hub (tests/common): a holder, a waiter that becomes the holder, a long hold marked, a landing's
  step, the session link, the empty state; text renders at 80 and 160 columns committed under
  `briefs/lockview-s3-renders/`. Lint and tests pass (`AGENTS.md`'s commands).

## Steps

<Written by the worker before any code.>

## Findings
