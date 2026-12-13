# Brief: answering in place (`redesign` stage 3)

Role: worker. Branch: `worktree-redesign-answer` from `main`. Files it may touch: new
`crates/claude-tui/src/question_ui.rs`, `answer.rs`, `session_ui.rs`, `lib.rs` (its `mod` line), `keys.rs` only for
the card's own entries, `crates/claude-tui/tests/answers.rs` (and other tests only where a moved key breaks
them; say which). Running at the same time: stage 4 (`start_ui.rs`, `projects_ui.rs`) and stage 5 (the drawer:
`drawer_ui.rs`, `queue_ui.rs`, `notices_ui.rs`, `inbox_ui.rs`, `side_ui.rs`); don't touch those. Stage 5's
Review tab reuses your `question_ui.rs` card, so keep the card independent of the session (a question list and
an `AnswerForm` in, answers out) and say in the report how to embed it.

## Where it stands

Not started. Stage 2 (keys and palette) landed; until now `a` opens the answer modal as a stand-in.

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

## Findings
