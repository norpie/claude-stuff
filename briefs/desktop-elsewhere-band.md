# Brief: draw "elsewhere" as its own band on the usage window's model chart

Role: worker. Branch: `worktree-desktop-elsewhere-band` from `main`. Files it may touch:
`crates/claude-usage/src/view.rs` and what it needs from `predict.rs`/`daemon.rs`/`state` to expose the series
(no change to how anything is fitted), `crates/claude-usage/tests/`, `crates/claude-usage-app/` (`ui/`, `src/`),
`design/usage-window/`, `docs/code.md` (the claude-usage and claude-usage-app parts), this brief.
`crates/claude-tui/` is another worker's.

## The symptom

The usage window's "This window, by model" chart stacks each model's usage (logged tokens × the model's
weight × the fitted scale, `view.rs` ~115) under the API's measured line. The stack falls short by what the
daemon calls `elsewhere`: usage the limit counted that the logs on the sharing machines don't explain. On
12-08 that was 7.0 of 67 points (`usage_now`). The user uses claude.ai chats, which land there. Today
elsewhere shows only as a figure in the side panel (`ui/app.js:489`). The user wants it on the graph.

What has to exist: an "Elsewhere" series in the view's history (per step, in the same unit as the models),
drawn as its own band on top of the model stack in a neutral colour, with its own legend entry and total
like the models', and in the hover readout. The stack plus elsewhere should meet the measured line, up to the
API's whole-percent rounding.

## The evidence

- `predict.rs` `calibrate_elsewhere` (~530) fits an elsewhere value at each calibration point
  (`ElsewherePoint`: `at`, `percent`, `lower`); `daemon.rs` ~319/365 carries `elsewhere` into the state. Find
  whether the per-point series reaches `state.json` or the store; if only the latest figure does, expose the
  series (preferred: from the state the daemon already writes) rather than re-fitting in the view.
- Between points, elsewhere is a step or a ramp; choose what matches how it was fitted and say why.
- The past windows on the chart (the ‹ › arrows) need it too where the data exists; where it doesn't, no band
  rather than a guessed one.
- `design/usage-window/` renders the same `ui/` files on exported data, for looking at it in a browser.

## What was ruled out, and how

Nothing tried yet.

## What a good answer looks like

Tests on the view's series (the band's values at known readings, zero where there is no fit). Screenshots
of the window (or the design page on a fresh export of real data) in light and dark, current and a past
window, in the brief. The look follows the window's palette (`plans/desktop.md` decision 11): the band must
read as "not a model". Lint and tests pass; `nix build .#claude-usage` passes.

## Steps

<The worker's spec, before any code.>

## Findings
