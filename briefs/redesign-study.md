# Brief: design study and prototype (`redesign` stage 1)

Role: worker. Branch: `worktree-redesign-study` from `main`. What lands: the study `docs/tui-design.md`, this
brief's findings and the text renders under `briefs/redesign-study-renders/`. The prototype lives on the branch
too, but in its own files (an example, a binary or a module behind a flag; your choice, written down) so that it
can be removed before or after landing without touching the shipped TUI's behaviour. Nothing else runs at the
same time.

## Where it stands

Not started. Read `plans/redesign.md` first: the user's decisions 2–6 are the requirements.

## The task

1. **Survey** the TUI as it is (`crates/claude-tui/src/`, its tests in `crates/claude-tui/tests/` show every view
   as text): every view and flow, how you get to it and back, and every key with its scope (global, one view, the
   focused element). Note where the same thing is done differently in two places (borders, headings, colours,
   empty states, confirmations, errors).
2. **Read tuidom** at the pinned rev (find it with `cargo metadata`; `docs/look-and-feel.md`, `components.md`,
   `focus-and-selection.md`, `routing.md`, and the `modal`, `drawer`, `command_palette` components). If the
   design needs something tuidom doesn't have, stop and message the lead with what and why: that is another repo.
3. **Design**, in `docs/tui-design.md`: the layout and how views relate; which flows are overlays and how they
   open and close (decision 2); the global key map and which keys stay scoped, with no clashes with typing in the
   prompt (decision 4); the palette's contents; answering in place, including multi-select, "other" text and
   several questions at once (decision 3); one style sheet; where the `lockview` view goes (decision 6). Keep it
   to what someone building stages 2–6 needs. End with a proposed split of stages 2–6 by files, so two workers
   never share one.
4. **Prototype**: the new shell on fake data (the test hub in `crates/claude-tui/tests/common/` or a canned
   snapshot; never the user's real hub or `~/.claude` state), runnable by the user with one command from the
   main checkout. It needs the layout, the overlays opening and closing, the palette, the global keys and an
   answerable question; the rest can be placeholders. Text renders of each view and overlay at 80 and 160
   columns.

## What a good answer looks like

The user can run one command, move around the prototype, and judge the design without reading code. The study
says what changes from today, view by view. Lint passes on what you add; `workflow-land --check` before
reporting. Report the command to run it, and what is placeholder.

## Steps

## Findings
