# Brief: the transcript view in the TUI (`parity` stage 3)

Role: worker. Branch: `worktree-parity-transcript` from `main`. Files it may touch:
`crates/claude-tui/src/session_ui.rs`, `render.rs`, `transcript_pane.rs`, `answer.rs`, `prompt_ui.rs`, and
`crates/claude-tui/tests/`. Running at the same time: stage 2 (`board.rs`, `side_ui.rs`, `agents_ui.rs`,
`running_ui.rs`, `inbox_ui.rs`, `usage_text.rs`, `sessions.rs`, `toasts.rs`, `notices_ui.rs`) and stage 4
(`queue_ui.rs`, `start_ui.rs`, `projects_ui.rs`, `git_ui.rs`, `requests.rs`); don't touch those. `ui.rs` is
shared: small wiring lines only, and say so in your brief. Anything else in another stage's file: message the
lead first.

## Where it stands

All seven steps built (13:47); the whole `claude-tui` suite passed (382) on the coder's branch, lint clean,
and `session`/`look` again after my footer fix. Not seen by eye on a live hub. Commits: 4e94f7e (1), 78c5462
(2), a789ab5 (3), 5757147, 4132179 (4), 6068b3b (5), 6aa8a26, 68dd1f9 and the last `fix(tui)` (footer), dd21205
(6), 5a93460 (7). Stage 1 landed (6dd3d5b, `briefs/done/parity-status.md`) with changes to `session_ui.rs`'s footer
and header.

## The symptom

`briefs/parity.md` items 15 and 18–24 (file:line on both sides there):

- Enter on an Agent, Report or speaker row opens that agent's conversation (15).
- Question option previews (18) and the result text of an unanswered question row (19).
- "New below" when items arrive while scrolled up (20).
- Older-history failures in words, with a retry (21; the app's wording in `crates/claude-app/ui/transcript.js`).
- The "from" label on the TUI's own prompts (22, unconfirmed: check what `Via.by` holds first).
- Stop asks to confirm; End only when the hub has the `stop` feature (23).
- End + new: stop, then start in the same folder (24; the start flow is `start_ui.rs`, stage 4's file: use its
  public API, e.g. `Starter::begin_at`, without changing it, or message the lead).

## What a good answer looks like

Each item does in the TUI what the app does, in the TUI's style and keys; an item that turns out not to be a gap
is written up with why. Tests cover each change. Lint and tests pass; `workflow-land --check` before reporting.

## Steps

Every step: tests named below pass, lint passes, one commit (`feat(tui): ...` / `fix(tui): ...`). Stay out of
`session_ui.rs`'s `figure_lines`, the Context group's `Label`, `running_line` and the Running/Scheduled group
(stage 2 edits those). Paths below are under `crates/claude-tui/`.

1. **Own prompts say "from this terminal" (22) and an unanswered question shows its result (19).** Files:
   `src/render.rs`. Checked: `Via.by` holds the sending client's device name (`claude-transcript`
   `commands.rs:219`, `c.info.by`), so the TUI's own prompts read `from tui@<host>`. In `body_lines`, for
   `Item::Prompt` and `Item::Slash` with `via`: `from this terminal` when `via.mine`, else `by` or
   `another device` (as `Item::Command` already does). For `Item::Question`: when `answers` is `None` and
   `result` is `Some` non-empty, add the result as a muted wrapped line after the state word (app
   `transcript.js:689`). Check: unit tests in `render.rs` for a mine prompt, a mine slash, a foreign one, and a
   question with result and no answers (and none shown when answers exist).
2. **Option previews in the answer modal (18).** Files: `src/session_ui.rs` (`question_fields` only),
   `tests/answers.rs`, `tests/common/mod.rs` if a question with previews needs a helper. Under the choices
   (radio group or checkboxes), for each option with a non-empty `preview`: its label in bold, then the
   preview's lines each as a one-line muted `Label` (preformatted: no wrapping, cut at the modal's edge), in a
   box indented 2 cells. The app shows every option's preview always (`transcript.js:726`); same here. Check: a
   headless test in `tests/answers.rs` asking a question whose option has a two-line preview; the modal shows
   both lines.
3. **Enter on an Agent, Report or speaker row opens that conversation (15).** Files: `src/transcript_pane.rs`,
   `src/session_ui.rs` (`transcript_key`, `hints`), `src/ui.rs` (key help lines only), `tests/session.rs`.
   - `transcript_pane.rs`: a pure `pub fn opens(item: &Item) -> Option<Option<String>>`: `Item::Agent` and
     `Item::Report` with `agent_id: Some(a)` -> `Some(Some(a))`; `Item::Prompt`/`Item::Report` whose `from` is
     a `Speaker` of kind `Agent` with an `agent_id` -> that agent; `from` of kind `Lead` -> `Some(None)` (the
     main conversation); `Session` or nothing -> `None`. (Report: its own `agent_id` first.)
   - `session_ui.rs` `transcript_key`: Enter: the open question's panel first (as now); else when the
     selected item `opens` to a conversation other than the one shown, `self.show(hub, session, that)` and keep
     the keyboard on the transcript; else toggle as now. Space always toggles (so an agent's card still opens
     and closes by Space or click). Transcript hints (`hints` kind 0): add `("enter", "open")` ranked after `i`.
   - `ui.rs` key help: Enter `open the agent a row is from`, Space `open or close a run, call or card`.
   Check: unit tests for `opens`; a headless test in `tests/session.rs` with an Agent tool call row whose agent
   has its own transcript: select it, Enter, the agent's conversation shows (footer/box names the agent type).
4. **"New below" (20).** Files: `src/transcript_pane.rs`, `src/session_ui.rs` (`feed`, `place_facts`, the
   struct), `tests/session.rs`. Pane: `pub fn last_item_id(&self) -> Option<&str>` (the last item fed, not
   entry). Session: `new_below: Signal<bool>`. In `feed`, when not fresh and not following, and the last item id
   after `set_items` differs from before and the item count grew: set it. Cleared whenever `following` is true
   (an effect on `following`) and on a fresh conversation. `place_facts`: after the place, a fact
   `new below · G` toned `LabelTone::Accent` while set (the app's `New below ↓`, `transcript.js:328-334`).
   Check: unit test of `last_item_id`; headless test: scroll up (`g`), the hub adds a row, `new below` shows;
   `G` removes it.
5. **Older-history failures in words, with a retry (21).** Files: `src/session_ui.rs` (`older_text`,
   `ask_older`, `key`/`transcript_key`, `hints` not needed), `src/ui.rs` (key help line only). A pure
   `fn older_words(older: &Older) -> String`, unit tested: `More` -> empty; `Loading` -> `Loading earlier
   messages`; `Start` -> `Start of the conversation`; `Refused{reason}` -> `Earlier messages can't be loaded:
   <why> · r to try again` with `<why>` from the app's `OLDER_REASONS` (`transcript.js:367-374`; unknown reason
   as itself). `r` in the session (any pane but the list) retries: `ask_older` gains a force flag that skips the
   `wants_older` check and allows any `Refused`. Key help: `r  load earlier messages again`. Check: unit tests
   of `older_words`; the existing history paging tests in `tests/session.rs` still pass (update any that assert
   the old words).
6. **Stop asks; End only where it can (23).** Files: `src/session_ui.rs`, `src/ui.rs` (key help text only),
   `tests/prompts.rs`. `Confirm::Stop`: `s` with a running turn opens the dialog `Stop the turn?` / `claude
   stops what it is doing; the session stays.` / `Stop`; `y` sends `Action::Abort` (nothing running still
   toasts `Nothing running`). `ask_end`: only when the hub's features include `stop` and the session is
   connected and not ended; otherwise a toast info: `This machine's hub can't end sessions` (no feature) or
   `The session has ended` / `The session isn't connected`. Key help: `s  stop the running turn (asks: y/n)`.
   Check: `s_stops_a_running_turn_and_says_when_none_runs` updated to confirm with `y` (and `n` sends nothing);
   a test that `E` on a hub without `stop` toasts and opens no dialog (look in `tests/common/mod.rs` for how the
   hub's features are set; if a temp hub can't drop `stop`, a unit test of a pure `end_refusal(features,
   connected, ended) -> Option<&str>` instead).
7. **End + new (24).** Files: `src/session_ui.rs`, `src/ui.rs` (one wiring line:
   `session.set_starter(starter.clone())` after `Starter::new`), `tests/prompts.rs` or `tests/starts.rs`.
   - Session holds `starter: Arc<OnceLock<Starter>>` with `pub fn set_starter`. `start_ui.rs` is not changed:
     use `Starter::send_start` and `start_ui::relative`.
   - Pure `fn root_of(roots: &[String], cwd: &str) -> Option<(String, String)>`: the longest root equal to or
     holding `cwd` (trailing slashes ignored), and the path under it, as the app's `rootOf` (`start.js:494`).
   - Opening the End dialog asks the hub for `Want::Roots` (`s.ask(hub, Want::Roots, now, None)` then
     `links.send`). While its reply (`s.request(hub, &Want::Roots)`, `Reply::Answered(ServerMsg::Roots(o))`)
     has a root holding the session's cwd, the dialog's message adds ` + ends it and starts a new session in
     <cwd's last component>.`; `+` in `dialog_key` then closes the dialog, sends `Action::Stop` and, if that was
     sent, `send_start(hub, root, path, o.default_model, None, None)` (which opens the new session once ready).
     Without such a root, `+` does nothing and the message stays as now.
   Check: unit tests of `root_of`; a headless test (a hub with starts, `tests/common` `start_with_starts` as in
   `tests/starts.rs`) where `E` then `+` sends a stop and a start in the session's folder.

Who builds: one `coder`, step by step (all seven write code across large files); I review each diff and run
the checks.

## Findings

- Item 22 was a real gap: `Via.by` is the sending client's device name, so the TUI's own prompts read
  `from tui@<host>`; now `from this terminal` (step 1).
- Enter on a prompt from an agent now opens that agent's conversation instead of folding the card; Space (or a
  click) folds it. A card from another session still folds on Enter (step 3).
- `ui.rs`: key help lines only (Enter, Space, `r`, `s`); step 7 adds one wiring line, `set_starter`.
- With hints on, the footer cuts everything after its first fact, even at 120 columns (the middle column is
  narrow there), so `new below · G` is part of the first fact, before the place: `new below · G  line 12/300`.
- Cross-file edit, agreed with the lead: `sessions.rs` (stage 2's file) gained `Sessions::cwd(hub, session)`,
  three lines before `cleared_to`, since nothing public gave End + new the session's folder.
- End + new starts with the hub's default model, no agent, as the app does; `+` shows in the End dialog only
  once the hub's `Roots` reply has a root holding the session's folder.
- Stop: `s` and the palette's Stop now ask (`Stop the turn?`). End: `E` and the palette refuse with a toast
  unless the hub has `stop` and the session is connected and not ended. The temp test hub always offers `stop`,
  so the refusal is unit tested only (`end_refusal`).
- Seen once by the coder, not followed up: `board::a_stopped_hub_shows_unreachable_while_the_other_stays_live`
  failed once under heavy load (13 s, no panic text) and passed on rerun.
