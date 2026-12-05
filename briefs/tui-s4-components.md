# Brief: `tui` stage 4, components: rebuild the TUI's hand-drawn pieces on tuidom's components

Role: worker. Branch: `worktree-tui-s4` from `main`. Files it may touch: `crates/claude-tui/`, the root
`Cargo.toml` and `Cargo.lock`, `nix/cargo-lock.nix`, and `docs/code.md`. Not `crates/claude-transcript/`,
`crates/claude-hub/` or `crates/claude-app/` without asking the lead. Not `plans/` or `STATUS.md`, which are
the lead's. Not `~/repos/tuidom` itself, except adding entries to `~/repos/tuidom/.plans/ISSUES.md`.

## The symptom

The user: "why does it feel like the tui doesnt use the pre-existing components from the library?" It
doesn't. Stages 1 to 3 used only `CommandPalette`, `KeyHelp`, `StatusBar`, `KeyHint`, `TextArea` and
`virtual_list`. Everything else is styled text lines from pure functions, with one key dispatcher in the
view deciding what each key does. So focus and Tab don't move between pieces, there are no real dialogs,
and the TUI looks and behaves unlike tuidom's own components. Stage 1 set that pattern and later stages
copied it; no brief asked for components.

At the end of this stage, wherever tuidom has a component for a piece, the TUI uses it:

| The TUI's own code now | tuidom's component |
| --- | --- |
| y/n confirmations in `session_ui.rs` (`Confirm`, `confirm_text`) | `ConfirmDialog` / `Modal` |
| the answer form (`answer.rs` form state, its drawing in `session_ui.rs`) | `RadioGroup`, `Checkbox`, `TextInput` |
| the `/` menu (`slash_menu.rs`) | `PopupList` / `FilteredList`, tuidom's fuzzy ranking |
| folder browsing on the start screen (`start_ui.rs`) | `FilePicker` or `List` |
| model and agent choice on the start screen | `Select` / `Combobox` / `SegmentedControl` |
| the project list (`projects_ui.rs`) and the inbox (`inbox_ui.rs`) | `List` / `Table` / `FilteredList` |
| the board's rows (`board.rs`, `ui.rs`) | `Table` (or `List`) |
| the agent tree (`session_ui.rs`) | `Tree` |
| markdown and code in transcripts (`render.rs`) | `MarkdownView`, `CodeView` |
| failures drawn inline (start failed, answer refused, ...) | `Toast` |
| screen layout | `Split`, `Panel`, `Tabs` where they fit |

The table is the lead's reading of the file list, not a spec: check each against the component's API and
pick the fitting one. Keep the pure logic that isn't drawing (what an answer is, `claude_transcript` rules,
the stores and their mutex-plus-revision rule, the transcript viewport's paging and follow rules) where it
is; it's the drawing and per-piece key handling that move onto components.

## The evidence

- tuidom: `~/repos/tuidom`, components in `tuidom-components/src/` (exports in `lib.rs`), docs in `docs/`
  (including `docs/reactive-ui.md`, "Which thread runs what"). Its own examples and component tests show the
  intended use; read them before choosing.
- The TUI: `crates/claude-tui/src/` (about 10,000 lines), tests in `crates/claude-tui/tests/` (headless
  `Harness` against temp hubs: `board`, `hubs`, `session`, `answers`, `prompts`, `starts`, `lock`,
  `inline_flush`). `docs/code.md` maps the modules.
- Stage briefs: `briefs/done/tui-s1-board.md`, `tui-s2-transcripts.md`, `tui-s3-acting.md` (findings on
  key listeners, `prevent_default`, `edits_input()`, the inline-flush race on screen switches).
- Known gaps in tuidom: `fuzzy` ranking is `pub(crate)` (`tuidom-components/src/fuzzy.rs`); the dispose race
  (ISSUES.md entry 3).

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- Every row of the table moved onto a component, or a line in the findings saying why not (the component
  lacks X), with an ISSUES.md entry in tuidom for that gap. Work around a gap only where it would otherwise
  block a row, and say so.
- No behaviour lost: every key and flow from stage 3 still works. The existing headless tests stay; tests
  that only asserted on the old hand-drawn text may change their expectations, but each such change is
  listed in the findings. Add tests for focus moving between pieces where it now does.
- The lint and the full tests from `AGENTS.md` pass over three full runs; `nix build .#claude-tui` builds.
- A real run on jupiter with a separate device paired into a temp dir and revoked afterwards (not
  `tui@jupiter`, the user's): go through the board, a transcript, the inbox, a start in a scratch folder, an
  answer, the `/` menu, a confirmation. Screenshots of each screen (text captures from tmux are fine) in the
  findings, before and after, so the lead can show the user the difference.
- `CLAUDE_TUI_LOG` checked for tuidom warnings in the real run.
- Line counts before and after, per module.

## Steps

## Findings
