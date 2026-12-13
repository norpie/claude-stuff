# Brief: queue, start and git screens in the TUI (`parity` stage 4)

Role: worker. Branch: `worktree-parity-screens` from `main`. Files it may touch: `crates/claude-tui/src/queue_ui.rs`,
`start_ui.rs`, `projects_ui.rs`, `git_ui.rs`, `requests.rs`, and `crates/claude-tui/tests/` (new test files, or
`queue.rs`, `starts.rs`, `git.rs`). Another worker runs `parity` stage 1 at the same time in `agents_ui.rs`,
`board.rs`, `session_ui.rs`, `ui.rs`, `side_ui.rs`; don't touch those. If an item needs one of them or a shared
file (`sessions.rs`, `render.rs`, `claude-transcript`), message the lead first, or leave the item open with why.

## Where it stands

12:13 Spec written (Steps below); building through a coder. Item 29 left open for stage 2 (see Findings). Asked
the lead for one line in `ui.rs` (`queue.set_starter(starter.clone())`) for item 28: allowed.
12:28 Steps 1 and 2 landed on the branch (3e4d622, f8da9f3); `nextest -p claude-tui` 362/362, lint clean. Step 3
(queue) next. Notes from them: the new-folder dialog's error is a wrapping label under the input (tuidom's
`TextInput` clips its own error row to one line, so it gets `" "` only to mark the field); `begin_in` has no
integration test yet, since only the queue's `n` calls it: step 3's test covers it.
12:47 Steps 3 and 4 on the branch (3fbee4b, de368f3); `nextest -p claude-tui` 373/373, lint clean. Items 26–28 and
30–36 done; 29 left for stage 2. Untested: the git feature-gate message (the test hub always offers `git`) and
`begin_in`'s "isn't under the roots" error. Queue links open with `xdg-open` (or `CLAUDE_TUI_OPENER`) on the
machine the TUI runs on. Under load, two existing git page tests
(`the_selection_stays_in_view_while_pages_come_in` and another) took over 60 s of the 2-minute kill, and one
timed out once; they take ~3 s on a quiet machine.

## The symptom

`briefs/parity.md` items 26–36 (file:line on both sides there) are things the app's queue, start and git
screens do that the TUI's don't:

- Queue: history rows don't say how the item ended (26); links aren't openable (27); no "start a session there"
  when no session of the project is live (28, `Starter::begin_at` exists); `QueueOpened` only on opening the
  screen (29, check whether it matters before changing it).
- Start: progress is one line with raw codes, no trust-prompt wording or step view (30); resume always uses the
  hub's default model (31); no agent descriptions (32).
- Git: commit view lacks parents, refs and the cut-files notice (33); no `git` feature gate (34); reopening shows
  stale status/commit/diff until `r` (35, unconfirmed); no diff wrap toggle (36).

## What a good answer looks like

Each item works in the TUI as the app has it (the app's side: `crates/claude-app/ui/queue.js`, `start.js`,
`git.js`), in the TUI's style and keys; the app's wording for start and listing failures (`START_WHY`,
`LISTING_WHY` in `start.js`) reused. An item that turns out not to be a gap is written up here with why. Tests
cover each change. Lint and tests pass; `workflow-land --check` before reporting.

## Steps

All paths under `crates/claude-tui/`. Every step: unit tests in the file's `mod tests` for the pure parts, an
integration test in `tests/` for the behaviour (with `common::TempHub` as the existing tests do); the step ends
when lint and `cargo nextest run -p claude-tui` pass (both through `workflow-lock --build nix develop -c ...`).
One commit per step, `feat(tui): ...`.

1. **Start wording and steps (items 30, 32)**. Files: `src/start_ui.rs`, `tests/starts.rs`.
   - Pure fns, app's tables copied word for word from `claude-app/ui/start.js:13-36`: `listing_why(reason)`
     (LISTING_WHY; plus `no_answer` -> "The hub didn't answer", `disconnected` -> "The hub isn't connected";
     else `Refused: <reason>`), `create_why(reason)` (CREATE_WHY over LISTING_WHY, else `Refused: <reason>`),
     `start_why(reason)` (START_WHY over LISTING_WHY, else `Failed: <reason>`).
   - Use them: `head_lines` failures (`Couldn't load (r)` -> `<listing_why>  r asks again`), `settle_creating`
     (`Couldn't make <name>: <create_why>`), the "Start failed" toast (`start_why`).
   - `state_text` in words: sending "asking the hub"; starting "opening a tmux window"; launched "waiting for
     Claude to start" ("trusted, waiting for Claude to start" when `trusted`); ready "opening the transcript";
     failed `untrusted` "Claude asks whether to trust the folder: answer in the terminal"; failed `no_hello` "No
     word from the session yet"; failed other `start_why`; lost "The hub restarted".
   - `steps(&StartView) -> Vec<Step>` (`Step { mark: StepMark, label, note: Option<String> }`, `StepMark::{Done,
     Now, Todo, Failed}`), the app's four steps and rules exactly as `start.js:419-449` (incl. "The hub turned it
     down" when failed without a pane, the pane id as the tmux step's note, `lost` keeping only the first step).
   - `tail_lines`: the newest start not yet on the board (ready and `on_board` excluded) is drawn as its head
     line then its steps, one per line, `  ✓ / › / · / ✗ label  note` (Done green `--success` if that var is
     used elsewhere in the crate, else plain; Failed `--destructive`; Todo muted). Other starts one line each as
     now. Output (last 4 lines) for failed, `no_hello` and `untrusted`, as failed has now. `no_hello` is not
     drawn in the destructive colour (the app doesn't mark it an error). Keep the 14-line cap.
   - Item 32: under the agent `Combobox` in `form_view`, a muted wrapping `Label` with the selected agent's
     `description` (from the folder listing's `agents`), hidden when none or empty.
   - Tests: unit tests for the three `*_why`, `state_text`, `steps` (each state incl. untrusted, no_hello,
     lost, failed with and without pane). Integration in `tests/starts.rs`: a failed start shows worded reason
     (e.g. `no_hello` via the existing short hello timeout board) and the steps.
2. **Model on resume and start from a queue item's project (items 31, 28, start side)**. Files:
   `src/projects_ui.rs`, `src/start_ui.rs`, `tests/starts.rs`.
   - Projects: a `model: Signal<Option<String>>` chosen for resumes. When a project is picked, also `ensure`
     `Want::Roots` on its hub. The past-sessions facts line gains `model <label>` and the hints `m model`; `m`
     cycles through the choices: if `default_model` is None, `None` ("default") first, then `models`; else just
     `models`, starting at `default_model` (as `start.js` chips do). `activate` passes it to `send_start`
     instead of `None`. The choice is reset on picking another project's hub if it isn't offered there.
   - Starter: `pub fn root_of(roots: &[String], path: &str) -> Option<(String, String)>` (the app's `rootOf`:
     longest root equal to or a parent of the folder, trailing slashes ignored; returns root and the path under
     it). `pub fn begin_in(&self, hub: &str, folder: &str)`: reset, set hub, stage `Root`, open, and keep the
     folder in a new `pending_at: Signal<Option<String>>`. In `drive`, before the one-root shortcut: with
     `pending_at` set and roots Ready, `root_of` -> set root/path, stage `Form`, clear it; no root holds it ->
     clear it and set `at_error` (a new signal) to "<folder> isn't under <machine>'s roots." shown by
     `head_lines` as `Head::Bad` on the Root stage. `reset` clears both.
   - Tests: unit tests for `root_of`; integration: resume a past session with `m` picked and check the start's
     model (the hub's start echo or `StartView.model`) is the picked one; `begin_in` on a folder under the root
     reaches the form for that folder.
3. **Queue: history endings, links, start there (items 26, 27, 28 queue side)**. Files: `src/queue_ui.rs`,
   `tests/queue.rs`.
   - History rows: `pub fn ended_text(it, now_ms)`: `answered "x"`, `done by y` / `done`, `seen`, as the app's
     `how` without the time. On the History tab column 3 is "Ended" (20 cells) with that text and the Age
     column is the age of `cleared_ms`; other tabs unchanged. Pass `columns(tab)` and `cell_text(it, column,
     now, tab)`. If tuidom's `Table` doesn't take a changed `columns` prop, rebuild the table per tab (the
     wrapper per arm, see `nav.rs` note on refs).
   - Links: in the dialog each link line is prefixed with its number (`1 `…`9 `); for an `http(s)` target the
     key `1`-`9` opens it with `open_url(url)` (spawn `xdg-open <url>` detached, stdin/stdout/stderr null, not
     waited on; a spawn error goes to the dialog's `error` as "Couldn't open the link (<e>)"). Paths stay
     text. Dialog hint `1-9 link` when the item has an http link. `CLAUDE_TUI_OPENER` env var, when set, is
     run instead of `xdg-open` (for the test, which points it at a script writing its argument to a file).
   - Start there: `starter: Arc<Mutex<Option<Starter>>>` in `Queue`, `pub fn set_starter(&self, Starter)`. In
     the dialog for a decision not cleared, with `!can_answer` and no answer: hint `n start there`; `n` closes
     the dialog and the queue and calls `starter.begin_in(hub_id, &item.project.path)`. The no-session line
     reads as the app: "No session of <project> on <machine>".
   - Tests: unit for `ended_text`, `columns(2)`, the link numbering; integration: a seen item's history row
     shows `seen`; a link opened with `1` reaches the opener script; `n` opens the start screen's form for the
     project. The lead allowed (12:13) one added line in `src/ui.rs`: `queue.set_starter(starter.clone());`
     right after `let starter = Starter::new(...)`; nothing else in `ui.rs`.
4. **Git (items 33–36)**. Files: `src/git_ui.rs`, `tests/git.rs`. (`requests.rs` needs no change: `ask` with
   `fresh: None` already re-asks an answered want.)
   - 35, confirmed in code: `show` reloads only the log; `drive` `ensure`s status, commit and diff, so an
     answered reply from an earlier visit is reused. Fix: `show` also `ask`s the status; `open_commit`,
     `open_commit_file`, `open_change` and a parent jump `ask` their want when entering the level.
   - 34: `show` checks the hub's features (`sessions.read(|s| s.features(hub))`); without `git` the screen
     opens on the message "<machine>'s hub has no git view (it is too old)" and asks nothing (machine from the
     board or the sessions store, whichever has it; `the machine` otherwise).
   - 33: commit view: the refs as `subject_spans` draws them (from `commit.refs`, else the log row's refs for
     that oid) in the head group; for a merge (`parents.len() > 1`) a line `merge of <short> <short>` and keys
     `1`-`9` open parent N (`Level::Commit`), hint `1 2 parent`; under the file table a muted `more files` when
     `files_cut`, `no files` when the list is empty.
   - 36: diff wrap, on by default as in the app, `w` toggles it (kept for the run in a `Signal<bool>` on the
     screen), hint `w wrap`. Wrapped: the `CodeView` box tracks its width with `on_size_change`; a pure
     `wrap_diff(lines, width, digits) -> Vec<Vec<Span>>` splits each `diff_spans` line at the width (by display
     width), the continuation rows starting with blank cells as wide as the gutter. Unwrapped: as now.
   - Tests: unit for `wrap_diff` and the commit head text; integration in `tests/git.rs`: the merge commit
     shows `merge of` and opening parent 2 shows `feature work`; a status change made after a first visit shows
     on the next `show` without `r`; a long diff line wraps and `w` unwraps it.
5. **Notes**: this brief's Findings and the `claude-tui` entries in `docs/code.md` are the lead's (code map);
   I write the findings here and tell the lead what the code map needs.

Steps 1–4 go to one `coder`, resumed per step: they are code to a written spec. I review each diff and run the
checks.

## Findings

- **Item 29 (`QueueOpened` while the teaser shows) — left open, moves to stage 2.** It matters: the hub keeps
  the last time as `last_opened_ms`, and the lead's review tool reports it as when the user last looked. The app
  sends it on the home screen too (where its teaser is) when the window is visible (`queue.js` `routed`,
  `visibilitychange`). The TUI's teaser is in `side_ui.rs`, a stage 1/2 file. tuidom reports terminal focus
  (`WindowFocusEvent`/`WindowBlurEvent`, `tuidom/src/document/events.rs:452`, focus reporting enabled in
  `render/terminal.rs:325`), so the fix is: while the session screen shows the teaser and the terminal has
  focus, call the queue's rate-limited `queue_opened` (make it `pub`), and on each focus gain. Stage 2 owns the
  teaser (item 25).
