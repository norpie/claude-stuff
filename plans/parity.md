# Plan: `parity`, the app and the TUI at parity (2026-12-13)

PLAN.md's `parity`: what one client shows or does, the other does too, unless it is phone- or terminal-specific.

## Where it starts

The gap list in `briefs/parity.md` (50 items, from a code survey on 12-13; nothing run). Most gaps are the TUI
not drawing data it already receives; a few need the app. Items there are cited by number below.

## Decisions

1. **The exit (the lead's default, 12-13).** Every item in `briefs/parity.md` is in both clients, or listed
   under "Left open" as by design, parked or moved; the user has used the TUI after stage 1 and calls it done.
2. **Order (the user, 12-13: "go ahead").** Status indicators first, then the board and agents, the
   transcript, the other screens, the usage chart, images, and the app's side last.
3. **Images in the TUI (default until the user says otherwise).** A text chip (kind, size) that opens the image
   in the desktop viewer, not inline terminal graphics. Asked before stage 6 starts.
4. **No protocol changes** unless a stage shows one is needed; the TUI reads what the hub already sends.

## Stages

Files are the stage's own so that stages running at once don't share one; stages 1 and 4 run first, in parallel.

1. **Status words in the TUI** (in progress). Items 1–4: an agent waiting on a shell, an idle lead with tasks or
   agents running (footer and narrow widths), per-agent state words and the agent's state in the header, hub
   status with dated times, the address and cleaned errors. Files: `tui/agents_ui.rs`, `tui/board.rs`,
   `tui/session_ui.rs`, `tui/ui.rs`, `tui/side_ui.rs` (row marks only), tests. Brief `briefs/parity-status.md`.
   - [ ] waiting agent
   - [ ] idle lead with work running
   - [ ] per-agent state words, agent state in header
   - [ ] hub status
2. **Board and agents in the TUI**. Items 5–14, 25, 38: agents on session rows, ended and away sessions,
   row content, order tiers, starts on the board, inbox rows, per-agent figures, context colouring, the done
   group's nesting, full running entries, the queue teaser, an alert on a new notification. After stage 1.
3. **Transcript in the TUI**. Items 15, 18–24: open an agent from its row, option previews, question result
   text, "new below", worded history errors, the "from" label, Stop confirm and End gated on `stop`, End + new.
   After stage 1 (shares `session_ui.rs`).
4. **Queue, start and git in the TUI** (in progress). Items 26–36. Files: `tui/queue_ui.rs`, `tui/start_ui.rs`,
   `tui/projects_ui.rs`, `tui/git_ui.rs`, `tui/requests.rs`, tests. Brief `briefs/parity-screens.md`.
   - [ ] queue: history endings, links, start a session there, `QueueOpened`
   - [ ] start: progress and worded reasons, model on resume, agent descriptions
   - [ ] git: commit parents, refs and cut files, feature gate, refresh, wrap
5. **Usage chart in the TUI**. Item 37: history chart, projects, pace, even-pace mark.
6. **Images in the TUI**. Items 16, 17, by decision 3.
7. **The app's side**. Items 39–50, checked on the Note20 before landing.

## Left open

## Log

- 2026-12-13 12:13 Plan written from `briefs/parity.md`; stages 1 and 4 started.
