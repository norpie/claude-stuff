# Brief: `tui`, the session screen rebuilt around the user's first day's notes

Role: worker. Branch: `worktree-tui-s8` from `main`. Files it may touch: `crates/claude-tui/`, the tuidom pin
in the root `Cargo.toml` and `Cargo.lock`, `nix/claude-tui.nix` if the pin needs it, and `docs/code.md`. Not
other crates, `plans/` or `STATUS.md`. Not `~/repos/tuidom` except ISSUES.md entries for gaps you find.

## The symptom

The user's notes from running it (2026-12-06, with screenshots), all to be done:

1. **tuidom pin.** Move it from 9794e12 to tuidom `main` (2c0c79d or later, pushed). It now has copy on select
   and a vim mode for `TextArea`: read `~/repos/tuidom/docs/components.md#vim-mode`,
   `docs/focus-and-selection.md#copying-to-the-clipboard` and `docs/reactive-ui.md` (`.copy_on_select`).
   Turn on copy on select for the whole app, and `vim: true` on the prompt's `TextArea`, showing its mode
   (from `vim_mode`) where the prompt's facts are. Check that Enter still sends and the prompt's other keys
   (`/` menu, alt+enter) still work in both modes; say in the findings what changed.
2. **The board joins the session screen.** The board has too little on it to be a screen. One screen, three
   columns:
   - Left: every session grouped by project (what the board shows now), with state dots and spinners (item
     4); under it compact usage bars (the 5-hour and weekly limits, spend), always in sight; under that the
     queue as the app's board shows it: one item, and a line luring to the rest (`+5 more`) that opens the
     queue screen (`R`). Read `crates/claude-app/ui/queue.js` (`onBoard`) and `app.js` for what the app shows
     and copy its choices.
   - Middle: the transcript and the prompt.
   - Right: this session's info (context, plan, agents tree), moved from the left side.
   - Esc moves focus to the session list instead of leaving for a board. With no session open, the middle
     says what to do (the guide's empty state). On a narrow terminal the right column folds away first.
   Follow `~/repos/tuidom/docs/look-and-feel.md` for the layout, sidebars and focus.
3. **Context line.** With autocompact on, the limit that matters is the compact point: `142k of 317k · 45%`,
   with the model's window on a dim second line (`1M window`). Autocompact off: as now.
4. **Agents tree.**
   - Every finished agent goes into one row, `N done`, closed by default, opening with a click or Enter.
     Running and idle agents stay listed.
   - A coloured dot per agent for its state: green done, yellow waiting on a subagent; idle muted, failed or
     stopped red (use the theme's colours).
   - A busy agent gets tuidom's ordinary one-character braille spinner (the normal `Spinner` component).
   - The Plan block above it is always the same height (it is one line for the main agent and two, `own` and
     `with agents`, for a subagent), so clicking through the tree doesn't move the tree.
5. **Spinners.** tuidom-components' `SnakeSpinner` replaces the static `busy` under the prompt, and only
   there. The running tool call gets the braille `Spinner`.
6. **Tool calls collapse.** Each run of tool calls between two messages draws as one row with a breakdown per
   tool: `14 tool calls · Bash ×11 · Write ×2 · Read ×1`. A click or Enter opens it; inside, a click or Enter
   on one call opens that call. The run in progress stays open until a message follows it.
7. **Messages from subagents** (a subagent's message to its parent, arriving as a user turn) must read as
   theirs: a card like the user's, with the sender (`worker · TextArea vim mode`) and time in place of `You`.
   Closed by default to that header line; a click or Enter opens it.
8. **Alignment.** The prompt box's accent bar and text start left of the transcript cards' bar and text (the
   cards' `You` and `✓ Bash` start about two columns right of `Message the session`). Put them on the same
   columns, and the footer's place fact (`line 188/241`) too.

## What a good answer looks like

Each item with a headless test at 80 and 120 columns in the area's test file (`tests/look.rs`,
`tests/session.rs`, `tests/board.rs`, ...), or a line in the findings why not; mouse items tested with the
harness's clicks if it has them. Lint clean, workspace tests pass, the five nix packages build (claude-hub,
claude-notify, claude-tui, claude-usage, claude-workflow). Then one real run, by eye: a separate device in a
temp dir, revoked after, read-only on the real hub, not `tui@jupiter`, not the `claude-hub` tmux session's
windows. Screenshots of the real run into the findings' folder if you take them.

Anything tuidom lacks: an ISSUES.md entry in `~/repos/tuidom/.plans/` and a small stopgap in the TUI, named
in the findings. Don't build our own version of a component tuidom has.

## Steps

## Findings
