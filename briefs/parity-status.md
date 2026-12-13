# Brief: status words in the TUI (`parity` stage 1)

Role: worker. Branch: `worktree-parity-status` from `main`. Files it may touch: `crates/claude-tui/src/agents_ui.rs`,
`board.rs`, `session_ui.rs`, `ui.rs`, `side_ui.rs` (row marks and state words only), `running_ui.rs` if the
footer needs a helper from it, and `crates/claude-tui/tests/`. Another worker runs `parity` stage 4 at the same time
in `queue_ui.rs`, `start_ui.rs`, `projects_ui.rs`, `git_ui.rs`, `requests.rs`; don't touch those. If you find you
need a shared file outside your list (`sessions.rs`, `render.rs`, `claude-transcript`), message the lead first.

## Where it stands

Not started.

## The symptom

The user noticed the TUI doesn't show an agent that has ended its turn but still runs commands; the app does.
`briefs/parity.md` items 1–4 have the full set, with file:line on both sides:

1. An agent with status `waiting` (turn over, shell still running) draws like a plain idle agent.
2. An idle lead with tasks or agents running: the prompt footer says `main · idle`; the Running/Scheduled column
   folds away under 114 cells; the tree's main node is muted when only tasks run.
3. No per-agent state word (working, waiting, done, failed, killed; failed and killed share red); with an agent
   open, the header shows the session's state, not the agent's.
4. Hub status: "stale" only, `HH:MM` with no date, raw errors (the app strips the rustls doc URL), "connected"
   without the address.

## What a good answer looks like

Each of the four shows in the TUI what the app shows, in the TUI's own style (the app's words are in
`crates/claude-app/ui/app.js`, `agents.js`, `running.js`; match the wording where it fits). Narrow widths keep
at least the state word for an idle lead with work running. Tests in `crates/claude-tui/tests/` (board,
session, look) cover each new state. Lint and tests pass; `workflow-land --check` before reporting. Note any
rendering you couldn't check without a live hub.

## Steps

## Findings
