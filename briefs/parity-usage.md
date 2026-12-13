# Brief: the usage chart in the TUI (`parity` stage 5)

Role: worker. Branch: `worktree-parity-usage` from `main`. Files it may touch: `crates/claude-tui/src/usage_ui.rs`,
`usage_text.rs`, a new module for the chart if it helps, `lib.rs` (its `mod` line), and `crates/claude-tui/tests/`.
`ui.rs` is shared: small wiring lines only, and say so in your brief. No other stage runs at the same time, but
anything outside this list goes past the lead first.

## Where it stands

Not started. Stages 1–4 landed (`briefs/done/parity-*.md`); stage 2 changed `usage_text.rs` (run and context
figures in the right column), so start from `main` as it is.

## The symptom

`briefs/parity.md` item 37: the TUI's usage screen has no history chart, though `Shown.view.history` arrives; no
projects, no pace card, no even-pace mark and no "left out of the forecast" note. The app's version is
`crates/claude-app/ui/usage.js` (lines 81-87, 227, 273-629).

## What a good answer looks like

The usage screen shows what the app's does, drawn for a terminal: a history chart per window (block or braille
characters, your choice; write down why), the even-pace mark, the pace card, the per-project figures and the
"left out of the forecast" note. It fits 80 and 120 columns; where the app's content doesn't fit, choose what to
show and write the choice down. Tests cover each part, including both widths. Lint and tests pass;
`workflow-land --check` before reporting. Not seen by eye on a live hub is fine to report, but say so.

## Steps

## Findings
