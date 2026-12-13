# Brief: starting a session as an overlay (`redesign` stage 4)

Role: worker. Branch: `worktree-redesign-start` from `main`. Files it may touch: `crates/claude-tui/src/start_ui.rs`,
`projects_ui.rs`, `overlay.rs` and `ui.rs` (small wiring lines only, and say so), `crates/claude-tui/tests/starts.rs`
(and other tests only where a moved key breaks them; say which). Running at the same time: stage 3
(`question_ui.rs`, `answer.rs`, `session_ui.rs`) and stage 5 (`drawer_ui.rs`, `queue_ui.rs`, `notices_ui.rs`,
`inbox_ui.rs`, `side_ui.rs`); don't touch those. Stage 5 also wires `overlay.rs` and `ui.rs`: keep your lines
there few and separate.

## Where it stands

Not started. Stage 2 landed the overlay state (`overlay.rs`), which opens today's start screen until now.

## The task

`docs/tui-design.md` § Overlays, "New session": today's start screen as a centered tuidom `Modal` over whatever
is shown, with its steps (hub and root skipped when single, the folder picker, the form), Esc back a step then
closed, focus back where it was; opened by `n`, the palette and `n` on a project (at that folder); on a start it
closes and the start shows as a `starting` row as today. The prototype (`crates/claude-tui/examples/redesign/
overlays.rs`) is the reference. Known tuidom behaviours: `display: none` on a box at a view switch panicked in
taffy, and `on_mount` doesn't fire inside a reactive `{ fn() }` block (so each step that needs focus is a
component). Message the lead before working round a tuidom fault.

## What a good answer looks like

Every way in and out works, from home and over a full view; the start screen's old full-screen path is gone;
stage 4 of `parity` (progress, worded reasons, model on resume, descriptions) still works. Tests against the test
hub. Lint and tests pass; `workflow-land --check` before reporting. Say what was and wasn't seen by eye. Tmux
tests: start tmux with `-f /dev/null` on your own `-L` socket and kill that server when done, so no plugin process
is left with its directory in your worktree (it blocks the landing).

## Steps

## Findings
