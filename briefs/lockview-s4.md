# Brief: the locks view in the app (`lockview` stage 4)

Role: worker. Branch: `worktree-lockview-s4` from `main`. Files it may touch: `crates/claude-app/` (Rust side in
`src/hubs.rs` or a new `src/locks.rs`, the UI in `ui/`: `index.html`, a new `ui/locks.js`, `app.js`, `style.css`;
tests), `docs/code.md`'s app entry, this brief. Not `crates/claude-hub` or `crates/claude-tui` (stage 3 runs beside you).

## Where it stands

Not started.

## The symptom

What has to exist: the phone app shows each machine's locks and landings from the hub's `ServerMsg::Locks` (stage
2, `crates/claude-hub/src/protocol.rs`: `LocksInfo`, `LockResource`, `LockRun`, `LandingRun`; findings in
`briefs/done/lockview-s2.md`). Read `plans/lockview.md` (Decisions, Design) first. Decision 6: on the home screen,
a section that opens the full view, like the `usage-line` button that opens the usage screen. Usage's path through
`hubs.rs` (`ServerMsg::Usage`, `UsageView`) is the shape to follow.

## What a good answer looks like

- **Home**: a line or small card under the usage line: what holds each machine, how many wait, landings running;
  hidden when no paired hub has the `locks` feature. A hold past 10 minutes (30 for a `build`) is marked there
  (decision 5).
- **The full view**: per machine, each resource with holders, then waiters shown as queued in no fixed order, each
  with repo, session (tapping it opens the session when `session_id` is set), command, mode and how long; then the
  landings with repo, branch, step and how long. Long holds marked. Durations tick without a new message. Live
  updates while it's open. Back returns home.
- Tests: the Rust side's merge across hubs and its view model (`tests/hubs.rs` has a test hub). Lint and tests pass
  (`AGENTS.md`'s commands).
- Checked on the Note20 through `workflow-lock --need note20` (`AGENTS.md`, Shared resources) against a test hub
  with records in a temp locks directory: home line, full view, a change arriving, a long hold, a session link;
  screenshots under `briefs/lockview-s4-shots/`. Give the phone back between runs. Never the user's S24 or tablet.

## Steps

<Written by the worker before any code.>

## Findings
