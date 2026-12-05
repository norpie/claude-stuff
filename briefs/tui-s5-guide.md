# Brief: `tui` stage 5, tuidom's fixes and its look-and-feel guide

Role: worker. Branch: `worktree-tui-s5` from `main`. Files it may touch: `crates/claude-tui/`, the root
`Cargo.toml` and `Cargo.lock`, `nix/cargo-lock.nix`, and `docs/code.md`. Not `crates/claude-transcript/`,
`crates/claude-hub/` or `crates/claude-app/` without asking the lead. Not `plans/` or `STATUS.md`, which are
the lead's. Not `~/repos/tuidom` itself, except adding entries to `~/repos/tuidom/.plans/ISSUES.md`.

## The symptom

Stage 4 (`briefs/done/tui-s4-components.md`) moved the TUI onto tuidom's components but had to work around six
gaps, filed as entries 4–9 in `~/repos/tuidom/.plans/ISSUES.md`. The user has since fixed all of them, and
entry 3 (the dispose race), upstream (tuidom 9794e12, on GitHub), and written a look-and-feel guide for TUIs
built on tuidom: `~/repos/tuidom/docs/look-and-feel.md` (surfaces without borders, three text levels, one
accent, the accent bar, spacing, the app shell, the prompt box, welcome and empty panes, tabs, the command
palette, modals over the dimmed screen, a transcript, toasts, key hints and status lines, what not to do).

The TUI is still pinned at b1bd033 (root `Cargo.toml`), 115 commits back, and carries the workarounds:

| Workaround now | Gap (ISSUES.md entry) |
| --- | --- |
| `nav.rs` scrolls `List`/`Table`/`Tree` by their internal node layout | 4: no scroll to a selection the app sets, no other keys |
| focus/scroll handling around `Scrollable` and clipped nodes, if any | 5 |
| the `/` menu's own ranking | 6: `FilteredList`, `PopupList`, `fuzzy` were private |
| the start screen's own folder browser | 7: `FilePicker` was local only |
| board rows on `List`, not `Table` | 8: rows couldn't be styled |
| transcript markdown and code drawn by the TUI | 9: `MarkdownView`/`CodeView` couldn't be embedded |

At the end of this stage the pin is at 9794e12 (or tuidom's `main` at the time, if newer), each workaround is
replaced by the fixed component, and every screen follows the guide.

`Split`'s divider is a Tab stop on purpose (it's how the handle is reached to resize); keep it.

## The evidence

- tuidom: `~/repos/tuidom`, `git log b1bd033..9794e12` for what changed (API changes the pin move will
  break), ISSUES.md entries 3–9 for how each gap was fixed, `docs/look-and-feel.md` and `docs/components.md`,
  the remakes and showcase in its examples (`plans/style.md`, `briefs/done/style-*.md` name them).
- The TUI: `crates/claude-tui/src/`, tests in `crates/claude-tui/tests/`. `docs/code.md` maps the modules.
- Stage 4's findings, captures and the list of pieces not moved and why: `briefs/done/tui-s4-components.md`.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- Pin moved; nix packages build (the hashes in `nix/cargo-lock.nix` updated).
- Each row of the table above replaced by the component, or a line in the findings saying why not, with an
  ISSUES.md entry for anything still missing.
- Each screen checked against the guide section by section, with what changed and anything the guide doesn't
  cover written in the findings (and filed in ISSUES.md if it's the guide's gap).
- No behaviour lost from stages 3 and 4: every key and flow still works, the existing headless tests stay
  (adjusted only where a key or look changed on purpose, said in the findings), new ones for what changed.
- Lint clean, the workspace tests pass, all five nix packages build (claude-hub, claude-notify, claude-tui,
  claude-usage, claude-workflow).
- A real run on jupiter with a separate device paired into a temp dir and revoked afterwards (not
  `tui@jupiter`, the user's, and not their running claude-tui): the board, a transcript, the inbox, a start in
  a scratch folder (removed afterwards), an answer, the `/` menu, a confirmation. Text captures from tmux of
  each screen before (`main`) and after (this branch) in the findings. `CLAUDE_TUI_LOG` read for tuidom
  warnings. Don't kill the `claude-hub` tmux session or windows that aren't yours.

## Steps

(The worker writes these before any code.)

## Findings
