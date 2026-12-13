# Brief: the app's side of parity (`parity` stage 7)

Role: worker. Branch: `worktree-parity-app` from `main`. Files it may touch: `crates/claude-app/` (its `ui/`,
`src/` and tests). Running at the same time: stage 5 (`crates/claude-tui/src/usage_ui.rs`, `usage_text.rs`); don't
touch `crates/claude-tui/`. A change to `crates/claude-hub` (the protocol) goes past the lead first: the plan's
decision 4 is no protocol changes unless an item needs one.

## Where it stands

Not started. The TUI's stages 1–4 landed (`briefs/done/parity-*.md`); the TUI side of each item below is what
the app should match.

## The symptom

`briefs/parity.md` items 39–50 (file:line on the TUI's side there): project headings on the board, a
waiting-on-question state, the agent tree beside the transcript, folded tool-call runs, answered questions with
every option, a notices list, reconnect, an editable device name when pairing, the queue's default option
preselected, git's folder path and old/new line numbers, usage's session shares, spread, daily budget and "could
run out", and /clear as a control.

Some may not suit a phone (41, the tree beside the transcript, on a narrow screen; 44, a notices list next to
the Android shade). For each, decide whether it belongs on the phone; if not, write up why, and it goes under
the plan's "Left open" as by design.

## What a good answer looks like

Each item does on the phone what the TUI does, in the app's style, or is written up as by design with the reason.
Tests where the app has them. Every change is checked on the test phone (the Note20) under
`workflow-lock --need note20` before reporting, with screenshots in the brief's findings; never the user's own
devices. Lint and tests pass; `workflow-land --check` before reporting.

## Steps

## Findings
