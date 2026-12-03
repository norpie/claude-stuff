# Brief: `hub` stage 3, questions answered from a client

Role: worker. Branch: `worktree-hub-s3-questions` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`. Not `crates/claude-app/` (the `app` stage 2 worker's), not the root `Cargo.toml` unless a
dependency is unavoidable, not `docs/code.md`, `STATUS.md` or `plans/`.

## The symptom

What has to exist at the end: stage 3 of `plans/hub.md`, decision 5 there.

- When a session's model calls `AskUserQuestion`, the mod sends the question (its questions, options,
  multi-select, the session and agent) to the hub and races it against the terminal dialog: first answer wins,
  no time limit. A later answer from the other side is dropped as stale and the client told so.
- The hub keeps the open questions as a list in its state and events, so every client sees them (in the
  snapshot and live), and any client can answer, including with free text (the "Other" answer). The answer
  reaches the model as the dialog's would have.
- A question answered in the terminal, or abandoned (the turn aborted with Esc, the session ended, the mod
  reloaded), leaves the list.
- The protocol additions are backward compatible: an older client ignores the new events. The app worker
  is reading `protocol.rs` at the same time; add, don't rename.

## The evidence

- The probe answered how: a `tool.call` hook returning `{ result: { questions, answers } }` answers
  `AskUserQuestion`, raced against `next()` (the dialog); details and log lines in `briefs/done/hub-probe.md`
  and `investigations/APP_HUB.md`. Every `$.http.fetch` is cut at 30 s, so the mod waits on the hub with a loop
  of fetches the hub answers within about 25 s; a reload kills in-flight fetches. Not yet run: an answer from
  the hub after more than 30 s, which needs the loop.
- The hub and mod as they are: `crates/claude-hub/` (`docs/code.md` lists the files),
  `plugins/hub/hooks/register.ts`, and their findings in `briefs/done/hub-s1-read-side.md` and
  `briefs/done/hub-s2-clients.md`. The mod already keeps a long-poll on `/mod/poll` whose reply has a
  `commands` list reserved for later.
- The user's sessions run in bypass-permissions mode; the hub never holds a tool call (decision 5).

## What was ruled out, and how

- Holding permission checks: not wanted (decision 5).

## What a good answer looks like

The stage's exit: in a live interactive session (in tmux, as stage 1's check), a question answered from the
test client after more than 30 s reaches the model, which acts on it; one answered in the terminal leaves the
list and a late client answer is refused as stale; Esc during an open question clears it. Extend `watch` (or a
small `claude-hub answer` subcommand) to answer. Unit tests cover the state's question list and stale answers,
and `tests/serve.rs` the round trip without a live session. Lint and tests pass. Record what you ran and saw
under Findings, with the new protocol messages and the lines for `docs/code.md`.

## Findings
