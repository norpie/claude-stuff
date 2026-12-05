# Brief: `tui` stage 5b, the transcript on tuidom's scrolling, and the session screen's look faults

Role: worker. Branch: `worktree-tui-s5b` from `main`. Files it may touch: `crates/claude-tui/`, the root
`Cargo.toml` and `Cargo.lock`, `nix/cargo-lock.nix`, and `docs/code.md`. Not `crates/claude-transcript/`,
`crates/claude-hub/` or `crates/claude-app/` without asking the lead. Not `plans/` or `STATUS.md`. Not
`~/repos/tuidom` itself, except adding entries to `~/repos/tuidom/.plans/ISSUES.md`.

## The symptom

The user ran stage 5 (`briefs/done/tui-s5-guide.md`) and sent screenshots, in `/tmp/tui-s5b-shots/`:

1. `1.png`: the `/` menu (`Suggestions`). The description column doesn't line up: each description starts at
   a different offset (`/install-workflow`'s is pushed far right, `/code-review`'s is indented further than
   `/dataviz`'s), and long descriptions run off the right edge instead of being cut with an ellipsis.
   `/claude-api`'s description wraps onto a second row.
2. `2.png`: an empty row between the prompt box and the status/hint line under it ("following ... enter
   send"). The user: "this gap also feels very weird."
3. `3.png`: the footer hints flow off screen (`esc lea` cut at the right edge). Hints must fit: drop the
   lower-priority ones, or shorten, when there isn't room.
4. The prompt box: the user wants its purple accent bar always shown, focused or not, and focus shown by the
   cursor alone. Stage 5 made the bar focus-aware; undo that for the main prompt box.
5. **The main one.** The transcript doesn't scroll with the mouse wheel. It is still stage 2's own
   `viewport.rs` (824 lines): it cuts a window of lines out of the rendered items by hand and draws only those,
   so it gets nothing of tuidom's scrolling (wheel routing, scrollbars, follow-the-end, keyboard scrolling,
   culling). The user: "that's exactly the kind of stuff you lose when you go off on your own component
   adventures."

## The rule for this stage

Where tuidom has a primitive for what the TUI does, the TUI uses it; it doesn't reimplement it. If tuidom lacks
something the TUI needs, file it in ISSUES.md and tell the lead (`SendMessage` to `main`) before building a
workaround. Stage 4's and 5's workarounds were each a reasonable call alone and together they produced a TUI
that behaves unlike tuidom; this stage doesn't add more.

## The evidence

- tuidom: `docs/scrolling.md` (following the end, wheel routing, keyboard scrolling, scrollbars, scrolling to
  content not laid out yet), `docs/virtualization.md` (variable-sized items, anchoring, `Virtualizer`),
  `virtual_list` in `tuidom-ui`, `LogView` (`tuidom-components/src/log_view/`) as an example of a following,
  virtualized view, `docs/look-and-feel.md` ("A transcript", "The prompt box", "Key hints and status lines").
- The TUI: `crates/claude-tui/src/viewport.rs` (what it keeps that must survive: anchoring so a history page
  paged in above doesn't move the view, following the bottom, `k` leaving following, paging history in on
  reaching the top, selection of an item and expanding tool lines), `session_ui.rs` (the pane, the `/` menu
  near line 1224, the prompt box, the footer), `render.rs` (items to lines).
- Stage 2's findings on the viewport and paging: `briefs/done/tui-s2-transcripts.md`.

## What a good answer looks like

- The transcript on tuidom's virtual list / scrolling: wheel scrolls it, it follows the bottom until the user
  scrolls up, history pages in at the top without the view jumping, item selection and tool-line expansion
  still work, and no lag on a long session (stage 2's exit: 800+ lines). `viewport.rs`'s hand-cut window gone;
  what pure logic remains (item selection, paging decisions) is kept only where tuidom has no equivalent.
- Every other hand-rolled scrolling or list drawing in the TUI checked for the same thing, with a line each in
  the findings: moved, or why not.
- Faults 1–4 fixed, each with a headless test where the harness can see it (alignment, no gap, hints within
  the width at 80 and 120 columns, the bar present when unfocused). If fault 1 is `Suggestions`' own layout,
  file it in ISSUES.md and tell the lead rather than drawing around it.
- Lint clean, workspace tests pass, the five nix packages build.
- A real run on jupiter with a separate device in a temp dir, revoked afterwards (not `tui@jupiter`, the user's,
  not their running claude-tui): a long transcript scrolled with the wheel (send the wheel through tmux, or
  say how it was checked), the `/` menu, the prompt box focused and not, the footer at a narrow width. Text
  captures before and after. Don't close the `claude-hub` tmux session or windows that aren't yours.

## Steps

(The worker writes these before any code.)

## Findings
