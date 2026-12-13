# Brief: global keys and the palette (`redesign` stage 2)

Role: worker. Branch: `worktree-redesign-keys` from `main`. Files it may touch: new `crates/claude-tui/src/keys.rs`,
`palette.rs`, `help_ui.rs`, `overlay.rs`; `ui.rs`; the screens' `key` functions in the other `*_ui.rs` and
`session_ui.rs` (only to remove what became global, or to defer to the key layer); `lib.rs` (`mod` lines);
`crates/claude-tui/tests/` (new `keys.rs`, and updates to existing tests where a key moved). Nothing else runs at
the same time: stages 3–5 start after this lands, on the places it adds.

## Where it stands

Not started. The user looked at the prototype on 12-13 and said "looks good, go ahead".

## The task

`docs/tui-design.md` § Keys, § Palette, § Full views (help as a full view) and the stage 2 row of § Stages 2–6,
built into the real TUI. The prototype (`crates/claude-tui/examples/redesign/keys.rs`, `palette.rs`) is the
reference for behaviour; copy from it where it fits, but the real code talks to the hub and has the prompt's vim
mode, which the prototype lacks (the brief `briefs/redesign-study.md` notes the prompt's normal mode must still
get `[ ] q` first, as `prompt_key` does today).

`overlay.rs` holds which overlay is open (none, start, a drawer tab); until stages 4 and 5 it opens today's start,
queue, notices and inbox screens. The global keys work from every view and overlay; in text fields, with alt.

Known tuidom behaviours (from the study): setting a box `display: none` on a view switch panicked in taffy
("invalid SlotMap key used"), and `on_mount` doesn't fire for content re-rendered in a reactive `{ fn() }` block.
If you hit the first, find a minimal repro and message the lead before working round it; tuidom is another repo.

## What a good answer looks like

Every key in § Keys does what the table says from every view; no key does two things in one scope; the palette
lists § Palette's groups and acts on them; help is a full view generated from the key table, so it can't drift.
Existing tests pass (update ones whose keys moved, and say which), new tests cover the scopes, the alt forms, the
palette and help. Lint and tests pass; `workflow-land --check` before reporting. Say what was and wasn't seen
by eye in a real terminal.

## Steps

## Findings
