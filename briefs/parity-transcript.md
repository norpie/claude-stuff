# Brief: the transcript view in the TUI (`parity` stage 3)

Role: worker. Branch: `worktree-parity-transcript` from `main`. Files it may touch:
`crates/claude-tui/src/session_ui.rs`, `render.rs`, `transcript_pane.rs`, `answer.rs`, `prompt_ui.rs`, and
`crates/claude-tui/tests/`. Running at the same time: stage 2 (`board.rs`, `side_ui.rs`, `agents_ui.rs`,
`running_ui.rs`, `inbox_ui.rs`, `usage_text.rs`, `sessions.rs`, `toasts.rs`, `notices_ui.rs`) and stage 4
(`queue_ui.rs`, `start_ui.rs`, `projects_ui.rs`, `git_ui.rs`, `requests.rs`); don't touch those. `ui.rs` is
shared: small wiring lines only, and say so in your brief. Anything else in another stage's file: message the
lead first.

## Where it stands

Not started. Stage 1 landed (6dd3d5b, `briefs/done/parity-status.md`) with changes to `session_ui.rs`'s footer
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

## Findings
