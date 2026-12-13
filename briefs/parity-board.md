# Brief: board and agents in the TUI (`parity` stage 2)

Role: worker. Branch: `worktree-parity-board` from `main`. Files it may touch: `crates/claude-tui/src/board.rs`,
`side_ui.rs`, `agents_ui.rs`, `running_ui.rs`, `inbox_ui.rs`, `usage_text.rs`, `sessions.rs`, `toasts.rs`,
`notices_ui.rs`, and `crates/claude-tui/tests/`. Running at the same time: stage 3 (`session_ui.rs`, `render.rs`,
`transcript_pane.rs`, `answer.rs`, `prompt_ui.rs`) and stage 4 (`queue_ui.rs`, `start_ui.rs`, `projects_ui.rs`,
`git_ui.rs`, `requests.rs`); don't touch those. `ui.rs` is shared: small wiring lines only, and say so in your
brief. Anything else in another stage's file: message the lead first.

## Where it stands

Not started. Stage 1 (landed 6dd3d5b, `briefs/done/parity-status.md`) added `agents_ui::word`, `TreeRow.status`,
the footer strip and `ui::since`; build on those.

## The symptom

`briefs/parity.md` items 5–14, 25, 29 and 38 (file:line on both sides there):

- Board: agents on a session row (5; `SessionRow.agents` computed, not drawn); ended and away sessions (6: can't
  be opened, no word for away); row content (7: branch beside a name, question count, times); order tiers (8:
  stale-hub sessions after reachable ones, as `app/src/hubs.rs:1704-1722`); starts on the board (9); inbox
  rows (10).
- Agents: per-agent figures (11: model, run time, output tokens, context and plan share; the lead's model and
  run time) where they fit; context colouring at 80% / 95% (12); the done group keeping nesting (13); full
  text of a running entry (14).
- Queue teaser: more than one item, first body line, "updated" (25); `QueueOpened` while the teaser shows (29,
  see `briefs/parity-screens.md`'s write-up).
- An alert when a notification arrives (38): a toast and/or a count in the sidebar; no terminal bell unless
  it is easy to turn off.

The column is 30 cells; where the app's content doesn't fit, choose what to show and write the choice down.

## What a good answer looks like

Each item does in the TUI what the app does (app side: `crates/claude-app/ui/app.js`, `agents.js`, `running.js`,
`queue.js`), in the TUI's style; an item that doesn't fit is written up with why. Tests cover each change. Lint
and tests pass; `workflow-land --check` before reporting.

## Steps

## Findings
