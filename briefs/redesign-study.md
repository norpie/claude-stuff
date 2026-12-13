# Brief: design study and prototype (`redesign` stage 1)

Role: worker. Branch: `worktree-redesign-study` from `main`. What lands: the study `docs/tui-design.md`, this
brief's findings and the text renders under `briefs/redesign-study-renders/`. The prototype lives on the branch
too, but in its own files (an example, a binary or a module behind a flag; your choice, written down) so that it
can be removed before or after landing without touching the shipped TUI's behaviour. Nothing else runs at the
same time.

## Where it stands

Design drafted in `docs/tui-design.md` (fccaeba); the survey (an explorer) and step 1 (a coder) running since
16:54. tuidom at 1331f6e has everything the design needs (`Modal`, `Drawer` with `Edge::Right`,
`CommandPalette` with headings and a live `commands` prop, `KeyHelp`, `Tabs`, `ConfirmDialog`); alt chords
never edit an input there, which is what the alt forms of the global keys rely on.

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

The prototype is a cargo example of `claude-tui`, `crates/claude-tui/examples/redesign/` (`main.rs` and its
modules), on canned data built in code: no hub, no socket, no `~/.claude` or `~/.local/share/claude-tui` read.
It uses the crate's pure helpers (`render`, `transcript_pane`, `footer`, `agents_ui`, `usage_text`) where they
fit and nothing that connects. Removing it is deleting that directory. Run from the main checkout:
`nix develop -c cargo run -p claude-tui --example redesign`. `--render <dir>` writes the text renders through
`tuidom_ui::testing::Harness` (a dev-dependency, so examples have it) and exits.

1. **Scaffold, fake data, the shell.** Files: `crates/claude-tui/examples/redesign/{main.rs,data.rs,shell.rs,
   style.rs}`. `data.rs`: three projects, five sessions (one running with two agents, one waiting on a question
   with two questions, one a multi-select, one idle, one ended), a transcript of `claude_transcript` `Item`s each,
   six queue items of the four kinds, five notifications, usage figures. `style.rs`: the style sheet of
   `docs/tui-design.md` § Style. `shell.rs`: the home layout of § Layout (left column, middle, right column from
   114 cells, folding below) with the transcript drawn through `transcript_pane::Pane` and `render`. Check: it
   runs, `[`/`]` and the list switch sessions, lint passes.
2. **The key layer and the palette.** Files: the example's `keys.rs`, `palette.rs`, `shell.rs`. The global key
   map of § Keys (plain keys outside text fields, alt+key inside them, `ctrl+p` everywhere), the palette's
   groups of § Palette, help as a full view. Check: every key in § Keys does what the table says in the running
   prototype; lint.
3. **Overlays and full views.** Files: the example's `overlays.rs`, `views.rs`, `shell.rs`. The start modal, the
   right drawer with its three tabs, the full views (git, usage, projects, hubs, locks) as placeholders with the
   shared frame of § Full views. Check: each opens by key and palette and closes by Esc, focus returns; lint.
4. **Answering in place.** Files: the example's `question.rs`, `shell.rs`. § Answering: the question card in
   place of the prompt, single, multi, Other and several questions; a sent answer settles the fake item. Check:
   all four cases by keys alone; lint.
5. **Renders.** Files: the example's `main.rs` (`--render`), `briefs/redesign-study-renders/`. Each view and
   overlay at 80 and 160 columns, one file each. Check: the files exist and read right; lint;
   `workflow-land --check`.

The design doc (`docs/tui-design.md`) and the survey are mine. Steps 1–5 go to one `coder`, resumed per step:
they are code to a written spec, and the prototype is about 1,500 lines.

## Findings
