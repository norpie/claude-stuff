# Brief: queue, start and git screens in the TUI (`parity` stage 4)

Role: worker. Branch: `worktree-parity-screens` from `main`. Files it may touch: `crates/claude-tui/src/queue_ui.rs`,
`start_ui.rs`, `projects_ui.rs`, `git_ui.rs`, `requests.rs`, and `crates/claude-tui/tests/` (new test files, or
`queue.rs`, `starts.rs`, `git.rs`). Another worker runs `parity` stage 1 at the same time in `agents_ui.rs`,
`board.rs`, `session_ui.rs`, `ui.rs`, `side_ui.rs`; don't touch those. If an item needs one of them or a shared
file (`sessions.rs`, `render.rs`, `claude-transcript`), message the lead first, or leave the item open with why.

## Where it stands

Not started.

## The symptom

`briefs/parity.md` items 26–36 (file:line on both sides there) are things the app's queue, start and git
screens do that the TUI's don't:

- Queue: history rows don't say how the item ended (26); links aren't openable (27); no "start a session there"
  when no session of the project is live (28, `Starter::begin_at` exists); `QueueOpened` only on opening the
  screen (29, check whether it matters before changing it).
- Start: progress is one line with raw codes, no trust-prompt wording or step view (30); resume always uses the
  hub's default model (31); no agent descriptions (32).
- Git: commit view lacks parents, refs and the cut-files notice (33); no `git` feature gate (34); reopening shows
  stale status/commit/diff until `r` (35, unconfirmed); no diff wrap toggle (36).

## What a good answer looks like

Each item works in the TUI as the app has it (the app's side: `crates/claude-app/ui/queue.js`, `start.js`,
`git.js`), in the TUI's style and keys; the app's wording for start and listing failures (`START_WHY`,
`LISTING_WHY` in `start.js`) reused. An item that turns out not to be a gap is written up here with why. Tests
cover each change. Lint and tests pass; `workflow-land --check` before reporting.

## Steps

## Findings
