# Brief: images in the TUI (`parity` stage 6)

Role: worker. Branch: `worktree-parity-images` from `main`. Files it may touch: `crates/claude-tui/src/render.rs`,
`transcript_pane.rs`, `prompt_ui.rs`, `session_ui.rs`, a new module for images, `lib.rs` (its `mod` line),
`crates/claude-tui/Cargo.toml` (a new dependency goes in the root `Cargo.toml`'s `[workspace.dependencies]`), and
`crates/claude-tui/tests/`. `ui.rs` is shared: small wiring lines only, and say so in your brief. Running at the
same time: stage 5 (`usage_ui.rs`, `usage_text.rs`) and stage 7 (`crates/claude-app/`); don't touch those.

## Where it stands

Not started. Stages 1–4 landed (`briefs/done/parity-*.md`).

## The symptom

`briefs/parity.md` items 16 and 17:

- 16: images in tool results and `[Image: path]` prompt lines are ignored or printed raw (`render.rs`, near the
  lines the gap list names); `Want::ToolImage` and `Want::Image` exist to fetch them.
- 17: the TUI never sends images (`prompt_ui.rs`, `images: Vec::new()`); attaching one needs a path or a
  clipboard read.

## The user's decision (12-13)

Inline graphics where the terminal supports them, a chip otherwise. The chip shows the kind and size and opens
the image in the desktop viewer (`xdg-open`, or `CLAUDE_TUI_OPENER` as stage 4's queue links do). Detect support
(kitty graphics, sixel, iTerm2; the user's terminal is kitty-compatible, check what it is) and fall back to the
chip without asking.

The TUI is drawn by tuidom (`github.com/norpie/tuidom`, the user's own library, pinned in the root `Cargo.toml`).
Find out first whether it can place terminal graphics or leave a region for them. If inline images need a change
to tuidom, stop and message the lead with what change and why before writing it: that is another repo.

## What a good answer looks like

Images in a transcript show inline in a supporting terminal, sized to fit and redrawn correctly when the view
scrolls or resizes, and as a chip elsewhere; a chip opens the viewer. The prompt can attach an image (a path, the
clipboard, or both; write down which and why). Tests cover the chip path, the detection, and sending; the inline
path as far as a test can. Lint and tests pass; `workflow-land --check` before reporting. Say what was and wasn't
seen by eye.

## Steps

## Findings
