# Brief: tui stage 7, first batch: row colours, a session's own busy state, short machine tags

Role: worker. Branch: `worktree-tui-s7-day` from `main`. Files it may touch: `crates/claude-tui/`, this
brief. tuidom is worked on by its own session; don't change `~/repos/tuidom`, and keep the TUI's stopgaps for
its open issues (`~/repos/tuidom/.plans/ISSUES.md`).

## The symptom

`plans/tui.md` stage 7 and Left open:

1. **Glanceable transcript.** In the user's screenshot (12-06) the lead's replies, `✓ SendMessage …`,
   `worker · … ✓ Agent … is waiting …` and `✓ Background command … completed` are all the same plain grey.
   Each kind needs its own colour so it reads at a glance: a tool call, a message to the user, a subagent's
   message, a background task's notice.
2. **A session's row spins while any of its agents is busy**: `crates/claude-tui/src/board.rs` folds
   `agent_busy` into the session's state (line ~200). The lead's own state and "agents working" should look
   different on the row.
3. **Two hubs leave about 13 cells for a session's name** in the 30-cell left column after the machine name.
   The user chose (12-08) a short machine tag: one or two letters, coloured per machine, so the name gets
   nearly all the width.

## The evidence

- `plans/tui.md` (decisions, stage 7, Left open); `briefs/done/tui-s6-look.md` for the palette and look rules.
- `crates/claude-tui/src/transcript_pane.rs`, `render.rs`, `board.rs`, `side_ui.rs`, `sessions.rs`.

## What was ruled out, and how

Nothing tried yet.

## What a good answer looks like

Headless render tests for each of the three, and screenshots (or captured tmux panes) of the transcript, a
session row with only agents busy, and the list with two hubs, in the brief. Colours from the TUI's existing
palette. Lint and tests pass. Don't run anything against the user's real hubs or sessions (12-07 a TUI test run
opened one of the user's sessions): use temp hubs.

## Steps

<The worker's spec, before any code.>

## Findings
