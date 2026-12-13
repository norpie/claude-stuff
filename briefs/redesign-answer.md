# Brief: answering in place (`redesign` stage 3)

Role: worker. Branch: `worktree-redesign-answer` from `main`. Files it may touch: new
`crates/claude-tui/src/question_ui.rs`, `answer.rs`, `session_ui.rs`, `lib.rs` (its `mod` line), `keys.rs` only for
the card's own entries, `crates/claude-tui/tests/answers.rs` (and other tests only where a moved key breaks
them; say which). Running at the same time: stage 4 (`start_ui.rs`, `projects_ui.rs`) and stage 5 (the drawer:
`drawer_ui.rs`, `queue_ui.rs`, `notices_ui.rs`, `inbox_ui.rs`, `side_ui.rs`); don't touch those. Stage 5's
Review tab reuses your `question_ui.rs` card, so keep the card independent of the session (a question list and
an `AnswerForm` in, answers out) and say in the report how to embed it.

## Where it stands

19:52: steps 1–5 built; `workflow-land --check` is the last thing. The modal is gone; the card
(`src/question_ui.rs`) takes the box's place for the shown session's oldest open question. 1403/1403 at step 4.
Renders in `briefs/redesign-answer-renders/` (from a throwaway harness test, not committed).

Embedding the card (stage 5's Review tab): mount `QuestionCard` in an `each … key = <item id>` block (not a
`{ fn() }` block, where `on_mount` doesn't fire) with `form: AnswerForm::new(&[question])`, the decision made
into one `claude_hub::protocol::Question` (`header`, `question`, options as `QuestionOption { label,
description: None, preview: None }`, `multi_select: false`); `on_change` to keep the picks if the item can
close and reopen; `on_send: Callback<Answers>` (the one answer is `answers[question]`); `escapable: true` with
`on_escape` closing the item; `grab: true` to take the keys on mount; `note`/`note_error` for a send's error;
`max_rows` to cap it (its parent needs no definite height then). Its digits, j/k, Space, Enter and Tab are
stopped; everything else bubbles. `Session::card_view` in session_ui.rs is a worked example.

Earlier: the lead approved (18:57) this stage's touches outside its list: render.rs's
open-question word, and the assertion lines on the modal's strings in tests/inbox.rs, notices.rs, keys.rs and
session.rs. The lead, for stage 5: keep keys.rs edits to `a`, `i` and the modal check (stage 5 edits
element_key's Drawer arm, the queue modal branch and the drawer's help rows); after `A` the drawer still says
"Inbox" and "No open questions"; drop the "0 open questions" assertion in tests/answers.rs.

## The task

`docs/tui-design.md` § Answering in place, all of it, in the real TUI: the card in place of the prompt box,
single, multi, Other, several questions with the Submit page, who asks, settled elsewhere, a failed send. The
answer modal goes. The prototype (`crates/claude-tui/examples/redesign/question.rs`) is the reference for
behaviour. Mind `transcript_pane::Row`'s `PartialEq` (id and version only), which made a `derived` over rows miss
a question's state change in the prototype; and `on_mount` doesn't fire inside a reactive `{ fn() }` block.

The user's words (12-13): answering "shouldn't need the enter thing to open the question answering thing, it
should be like the original claude code or the phone app".

## What a good answer looks like

Each case in § Answering works by keys alone and is covered by a test against the test hub; the modal and its
code are gone; the draft comes back after a question settles. Lint and tests pass; `workflow-land --check` before
reporting. Say what was and wasn't seen by eye. Tmux tests: start tmux with `-f /dev/null` on your own `-L`
socket and kill that server when done, so no plugin process is left with its directory in your worktree (it
blocks the landing).

## Steps

Shared facts for every step: the crate is `crates/claude-tui`. tuidom is at rev 1331f6e
(`/home/norpie/.local/share/cargo/git/checkouts/tuidom-db2a189213b825a3/1331f6e/`; props arrive as signals and
follow the caller's expression, `docs/reactive-ui.md` § Props; a signal dies with its scope). The prototype card
is `examples/redesign/question.rs` (behaviour reference); mount the card in an `each … key = …` block as
`examples/redesign/shell.rs` does around line 650, since `on_mount` doesn't fire inside a reactive `{ fn() }`.
Lint and test commands are in AGENTS.md; run tests with `-p claude-tui` while iterating.

1. **The form's state machine, pure** (`src/answer.rs` only). `AnswerForm` gains, beside each question's picks
   and Other text: `page: usize` (0..=n; page n is Submit, which exists only when n > 1), a highlighted row per
   question (0..=options, the last being Other), and `typing: bool` (Other's text field is open). Derive
   `PartialEq`. Methods, each one key's effect, returning what the card must do next
   (`enum Step { Stay, Typing, Send }`):
   - `pages()`, `page()`, `set_page(p)` (clamped), `next_page()`, `prev_page()` (bool: moved),
     `on_submit_page()`, `typing()`;
   - `highlight(q)`, `move_highlight(delta)` on the current page, clamped;
   - `choose(idx)`: on the current page; out of range is `Stay`. Single-select: pick it; Other turns
     `other_on` on and starts typing (`Typing`); a real option advances: with one question `Send`, with several
     the page moves on (to Submit after the last) and `Stay`. Multi-select: toggle; Other toggled on starts
     typing (`Typing`), toggled off just unpicks; never advances. The highlight follows the chosen row.
   - `enter()`: on Submit `Send`; on a multi page advance (as above: `Send` with one question); on a single
     page `choose(highlight)`.
   - `confirm_other(text)`: stores the text, stops typing; empty text turns Other off (`Stay`); else a
     single-select page advances as `choose` does; multi `Stay`.
   - `cancel_other()`: stops typing; Other goes off if its stored text is empty.
   - `answers()` as today; `first_unanswered()`, so a Send with a gap goes to that page instead.
   Unit tests in the file for each (one single question sends at once, several walk to Submit, multi toggles
   and Enter, Other confirm/cancel/empty, highlight clamps, Submit page only for n > 1).
   Check: `cargo nextest run -p claude-tui answer` passes; lint.

2. **The card** (new `src/question_ui.rs`, `src/lib.rs` its `pub mod` line). A `#[component] QuestionCard`
   independent of the session, for stage 5's Review tab too. Props:
   `form: AnswerForm` (the seed, read untracked once at mount into the card's own `state`);
   `on_change: Callback<AnswerForm>` (after every change, so the owner keeps the picks);
   `on_send: Callback<Answers>` (only with a complete form); `#[prop(default)] asker: String` (`<asker> asks`,
   muted, at the top when not empty); `#[prop(default)] note: String` and `#[prop(default)] note_error: bool`
   (the card's footer line: `--destructive` when an error, else muted); `#[prop(default)] grab: bool` (take
   the focus on mount); `#[prop(default)] escapable: bool` with `#[prop(default)] on_escape: Callback<()>`
   (Esc calls it; otherwise Esc bubbles).
   View as the prototype's `card_body`: the page strip `Model ✓ · Scope · Submit` (current in `[ ]`) when n > 1;
   the question text bold; options numbered `▸ 1 Label  description` (single: `● ` before a picked one; multi:
   `[x] `/`[ ] `), the highlighted row in `--primary`; the last row `Other…` or `Other: <text>`; under the
   options the highlighted option's `preview` lines when it has one (muted; the modal shows previews today);
   the Submit page lists `Header  answer`, or `Header  not answered` in the warning tone; the Other
   `TextInput` while typing (placeholder `type the answer`, focused on mount, Enter confirms); the note line;
   the hints line (faint, fitted to the width: `1-N pick|toggle  enter choose|next|send  j k move  tab page`).
   Style: background `--input`, `accent_bar()` border in `--primary`, padding `0 1`, at most half the screen
   high with `overflow_y: Scroll`. The root box is `focusable`.
   Keys (`on_key_press` on the root; `stop_propagation` + `prevent_default` only for keys it uses): while
   typing only Esc is the card's (`cancel_other`, focus back on the card), the rest is the field's; `ctrl+s`
   confirms any Other text and sends; digits `1`–`9` → `choose`; `j`/Down, `k`/Up → highlight; Space →
   `choose(highlight)`; Enter → `enter()`; Tab/Right → next page, BackTab/Left → previous page, each only
   when there is one (so Tab on the last page bubbles and leaves the card); Esc only when `escapable`. On
   `Send`: if `answers()` is Err go to `first_unanswered()`, else `on_send`. Other ctrl/alt chords bubble.
   Tests: a `tuidom_ui::testing::Harness` test in the module mounting the card alone: a digit sends with one
   question, multi + Enter, Other typed + Enter, two questions walk to Submit and Enter sends.
   Check: the module's tests pass; lint.

3. **The card in the session, the modal gone** (`src/session_ui.rs`; `src/keys.rs` for `a`/`i`/the modal
   check only; `src/render.rs` line ~811 only; `src/sessions.rs` one read-only accessor if needed).
   - Remove the modal and what only it used: `Panel`, `answer_open`, `answer_key`, `pending_answer`,
     `open_panel`, `sync_panel`'s modal part, `answer_title`, `question_fields`, `answer_body`, the `Modal` in
     `view`, the styles only they used, Enter → `open_panel` in `transcript_key`, unused imports. Keep `forms`
     (updated from `on_change`) and `answer_error`.
   - The card's question: a `derived` giving `Option<CardQ { key: FormKey, questions: Vec<Question>, asker:
     String }>` with PartialEq over the whole value, questions included (`transcript_pane::Row`'s PartialEq
     compares id and version only, which made the prototype miss a state change): the shown session's oldest
     open question, whichever conversation asked it (`sessions.inbox()` filtered to the shown hub and session,
     first row; questions from `open_question(..).questions`; asker = the row's `agent_type` when `agent_id`
     is Some). Read `sessions.revision()` in it.
   - In `view`'s middle column the `prompt_wrap` box (TextArea, strip, Suggestions) shows only while there is
     no card; the card mounts beside it, outside `prompt_wrap` (whose `on_focus` would mark the box focused),
     in `each _, c in card.get().into_iter().collect::<Vec<_>>() key = c.key.clone()`, inside a wrapper box
     with a `card_wrap: NodeRef` on `Session` whose on_focus/on_blur set a new `card_focused: Signal<bool>`.
     When the card appears, set `prompt.focused` false (the unmounted box never blurs). The prompt's `text`
     stays in `PromptBox`, so the draft returns when the card goes: verify it.
   - Props: `form` = the stored form for the key, else `AnswerForm::new(questions)`; `on_change` stores it;
     `on_send` = today's `send_answer` logic for the card's key (can_send check, `answering`, send
     `ClientMsg::Answer`, on failure `answer_not_sent` and `Not sent · machine offline`); `note` =
     `answer_error` when set, else `sent_text` of the `sent` state (`note_error` for `Refused`); clear
     `answer_error` when the card's key changes.
   - `grab`: true when, as the card's key appears, the box had the focus (`prompt.has_focus()` or
     `prompt.focused`), or a `want_card: Arc<Mutex<bool>>` is set (by `answer_question`, `show_question`, and
     `i` while a card shows but isn't mounted yet); taking it clears `want_card`. A card already mounted is
     focused at once with `nav::focus_in(doc, card_wrap)`. `answer_question` and `show_question` keep their
     signatures (inbox_ui, notices_ui and palette call them): show the session, select the question row as
     today, and give the card the keys.
   - `focus_prompt` (`i`, `Action::Write`): the card when one shows, else the box. `Session::key`: when
     `card_focused`, Esc/Backspace → `focus_list`, `h` → the list, `l` → the tree when wide, everything else
     returns false (so the transcript's `g G v` don't act behind the card; session and global keys still
     work). `prompt_key` is unchanged.
   - Settled elsewhere: when the card's key goes away and this client's `sent` for it is neither `Sending`
     nor `Accepted`, set a `note: Signal<String>` shown muted in the footer's left after the place facts for
     4 s (a `tokio::spawn` sleep that clears it only if it still holds the same text): `Answered in terminal`,
     `Answered from <by>`, `Dismissed` or `Withdrawn`, from the session's `settled` entry.
   - keys.rs: drop the `answer_open` early return in `on_key`; `next_question`'s doc says it gives the card
     the keys; nothing else there.
   - render.rs: `QuestionState::Open`'s word becomes `answering below` (fix its unit test if one asserts it).
   Check: the crate builds, lint passes, the tests not about the modal pass.

4. **Tests** (`tests/answers.rs` rewritten; string-only changes in `tests/keys.rs`, `tests/session.rs`,
   `tests/inbox.rs`, `tests/notices.rs`: `Open: Enter to answer` → `answering below`, `Send answer` → a text
   on the card). One test per case against the temp hub, by keys only: the card replaces the box when a
   question opens in the shown session and takes the keys when the box had them; `a` from the list shows the
   session with the card focused; single-select digit sends (reply `Red`, the row then reads `→ Red`);
   highlight + Enter; multi with a digit and Space then Enter (`A, C`); Other typed then Enter (`Green`), and
   Esc back to the options; two questions: the strip, picks walk to Submit, Submit lists the answers, Enter
   sends both and nothing is sent before; Tab from the last page leaves the card; asked by an agent:
   `Explore asks` on the card while the main conversation is shown; settled elsewhere: the card goes, the
   draft typed before comes back in the box, the footer says `Answered in terminal`; a failed send (hub
   stopped): `Machine offline` on the card, picks kept; an option preview shows; the row reads `answering
   below`. Drop the modal's tests and the `0 open questions` assertion.
   Check: `cargo nextest run --workspace` all pass; lint.

5. **Look and report** (me): text renders of the card at 80 and 160 columns from the harness, notes,
   `workflow-land --check`.

Who builds: steps 1–4 write code, so one `coder` builds them in turn in one worktree; I review each diff and
run, and do step 5 myself.

## Findings

- Step 1 (9a385e5): the coder's choices kept: Other chosen again on a single page reopens typing; multi Other
  off keeps its text; `choose`/`move_highlight` do nothing on Submit; an Other that is on with no text counts as
  unanswered.
- Step 2 (d4ad8b8): `AnswerForm` also derives `Default` (tuidom signals need it). Review found `asker`, `note`
  and `note_error` read once at mount, so the note couldn't change while the card was up; sent back as the first
  fix of step 3. Max height is 50% of the parent, to check in step 3. Empty headers show as `Q<n>`.
- Step 3 (4ed4739..373cc4e, cherry-picked from the coder): the note fix with a Harness test; a `max_rows` prop,
  fed half the middle column's height (min 8), since the card's parent has no definite height and 50% didn't
  resolve; `answering below`; the card in the session (`Session.card` set by an effect from
  `card_question()`, mounted keyed by the question; `want_card` grabs; `card_key` for Esc/h/l; the settled note
  from a new read-only `Sessions::settled`). `sync_panel` went whole: it only kept the modal's question on
  screen. 526/544 then; the 18 failures all waited for modal strings. Found in review: nothing took the keys
  when the card went; step 4 gives them back to the box when the card had them.
- Step 4 (a45aa8d, 5b5870b): the keys go back to the box when the card goes while it had them (an `OnMount`
  after the TextArea; placed before it, the TextArea mounted in vim normal mode and ate the letter).
  `show_question` gives the card the keys too and `answer_question` is now the same call. The settled note sits
  before the "earlier messages" fact, which the footer's truncation cut it after. tests/answers.rs: 14 tests,
  one per case; the modal's, tall-form and header-once tests went. Other files: only modal strings and the
  Enter that opened it (keys.rs 2, notices.rs 1, inbox.rs 1, session.rs 1). After a send the box has the keys,
  so reaching the list takes Esc three times (insert → normal → out); tests do that. 1403/1403.
- Step 5 (19:50, me): text renders at 80 and 160 (single, multi, two questions page 2 and Submit, Other
  typing). Seen in them: the footer still showed the transcript's hints (`enter open`, `s stop`) while the card
  had the keys; fixed in be1c65f (footer: `esc list  tab pane  ? keys  ctrl+p commands`). At 80 columns the
  card's `tab page` hint is dropped for width, as designed.
- Not seen by eye in a real terminal: colours (the `--primary` highlight, the warning/destructive note), the
  4 s settled note's timing, and focus moving by mouse. Seen only in harness text renders and tests.
