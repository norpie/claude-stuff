# Brief: design study and prototype (`redesign` stage 1)

Role: worker. Branch: `worktree-redesign-study` from `main`. What lands: the study `docs/tui-design.md`, this
brief's findings and the text renders under `briefs/redesign-study-renders/`. The prototype lives on the branch
too, but in its own files (an example, a binary or a module behind a flag; your choice, written down) so that it
can be removed before or after landing without touching the shipped TUI's behaviour. Nothing else runs at the
same time.

## Where it stands

Done at 17:57, waiting on the user's look (the plan's look point). The design is `docs/tui-design.md`, the
survey is below. The prototype, steps 1–5 below, is built (ee26fd9, 9be6ed2, 0de7a07, af1e40a, db30f7c,
3dbe519) and its 44 renders are in `briefs/redesign-study-renders/`. Run it from the main checkout with
`nix develop -c cargo run -p claude-tui --example redesign`; re-render with `... --example redesign --
--render briefs/redesign-study-renders`. Removing it is deleting `crates/claude-tui/examples/redesign/`.

**Placeholders and gaps in the prototype**: everything is canned and in memory (git log, diff, usage, projects,
hubs, the locks sketch, a start always makes `new-session`); confirmations, `w`, `o`, `r` show a toast saying
what they would do; the right column hides below 114 cells (no `l` swap); the prompt has no vim mode (its
normal mode would let `[ ] q` through as globals unless the key layer asks the box first, as today's
`prompt_key` does); the transcript has no selection bar or clicks; session-scope `h`/`l` aren't bound; in git,
Right inside the table doesn't switch tabs; the card doesn't scroll to follow its highlight; no send failure.
The text renders show no fills, so the dimming behind modals and the drawer and the usage bars don't show
(the rows beside the palette at 80 columns are the dimmed screen, not an overlap).

**For the lead**: no tuidom change is needed for the design. Two tuidom behaviours stage 2 will meet: the home
box set `display: none` on a view switch panicked in taffy ("invalid SlotMap key used"), so the prototype
hides it by sizing it 0×0 (a tuidom fault worth reporting there); and `on_mount` doesn't fire for content
re-rendered inside a reactive `{ fn() }` block, only for a mounted component, so focus after a step change
needs each step to be a component. Also `transcript_pane::Row`'s `PartialEq` compares only id and version, so
a `derived` over rows misses a question's state change.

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

### The survey (17:05, an explorer over `src/` and `tests/`; file:line are `crates/claude-tui/src/`)

- **Views**: home is the session screen (`session_ui.rs:2194`; left `side_ui.rs:1071`, right `session_ui.rs:2035`
  from 114 cells). Every other screen replaces it in `ui.rs:759-825`: start (stages hub, root, browse, form;
  New folder modal), projects (two levels), queue (tabs + item modal), notifications, inbox, git (three
  levels), usage, hubs (pair modal, remove confirm). Modals: answer, the session's three confirms, palette,
  key help. Images open in the system viewer (`xdg-open`), not in the TUI.
- **Root key order** (`ui.rs:578-679`): palette/help open → git → session confirm (`y n +`) → answer modal →
  start's/hubs' modals → the prompt (`prompt_key`) → `edits_input` → home globals `R N U H n P L` (only at
  home), `q`/`i` only with the list focused → the session's or the open screen's `key`. So on any other screen
  only `: ctrl+p ?` are global.
- **Keys with several meanings**: `s` (stop, seen, start in folder), `n` (new, start in project, cancel a
  confirm), `N` (notifications, new folder), `p` (write, pair), `i` (inbox on the list, write elsewhere), `q`
  (quit, to the list, close, leave git), `r` (older rows, reload, reconnect), `h`/`l` (panes, tabs, chart
  cursor, fold), `1`–`9` (queue tab or link, git tab or merge parent), `[`/`]` (usage's older/newer window),
  ctrl+s (sends in the queue's answer and the start form, nothing in the session's answer modal).
- **Palette** (`ui.rs:250-271`, dispatch `:703-750`): 16 fixed entries in Suggested/Session/App; no pairing,
  help, watch; session entries act even with another screen over the session.
- **Inconsistencies**: Esc hints say "board" on five screens though there is no board (`inbox_ui.rs:243`,
  `notices_ui.rs:289`, `queue_ui.rs:923`, `hubs_ui.rs:393`, `usage_ui.rs:668`); start's Esc hint says back but
  closes (`start_ui.rs:905-913`); empty states in six forms; zero counts worded three ways; confirms: the
  session's have `y n +`, remove hub none; toasts carry failures of the action just taken (watch, images, stop,
  end, `start_ui.rs:582`) against the rule in `toasts.rs`; inline errors in four forms; modal widths 50/60/70/76;
  kind tones differ between queue and notifications (`queue_ui.rs:56-63`, `notices_ui.rs:37`); style helpers
  duplicated (`area()` ×6, `wrapping()` ×5, `hints_row()` ×3, ...).
- **Answering today**: Enter or `a` on the question's transcript row opens a modal (`open_panel`,
  `session_ui.rs:710-744`) with every question stacked (`RadioGroup` or `Checkbox`es, Other with a
  `TextInput`) and one Send; Inbox Enter selects the row (second Enter opens the modal), Notifications Enter
  opens the modal directly. `AnswerForm` (`answer.rs:40`) holds per question `picked`, `other_on`, `other`;
  forms live in `forms` keyed by (hub, session, question) for the whole run. Send errors inline. Queue
  decisions are a separate form (`queue_ui.rs`, `answer_text`).
- **Fake data**: `tests/common/mod.rs` starts a real in-process hub, but a demo on it needs heartbeats (a
  session goes away after 40 s, a held ask closes after 10 s without its loop). So the prototype uses canned
  data in code instead (decided 16:51, confirmed by this).
