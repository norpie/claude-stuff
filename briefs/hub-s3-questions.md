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

Worker log, 2026-12-03. Not marked large: the worker writes the code itself.

### Design (18:55)

- **Mod side.** A `tool.call` hook on `AskUserQuestion` (when the mod has a socket) starts `next(e)` (the
  dialog) and a loop of `POST /mod/ask` (`AskRequest`: session, `question_id` = the call's `tool_use_id`,
  `agent_id`, the questions converted to snake_case) and returns whichever settles first. The hub holds each
  ask up to `poll_hold` (25 s) and answers `AskReply { known, status: open | answered | closed, answers }`;
  `open` means ask again, `closed` means stop asking and leave it to the dialog. A hub answer returns
  `{ result: { questions, answers } }`, the probe's shape. The hook then queues `ModEvent::QuestionDone
  { question_id, by: hub | terminal | aborted, answers }`; `next.signal`'s abort queues `aborted` (queue only:
  the aborted dispatch's `$` may be dead, the turn's end schedules the flush).
- **Hub state.** Per session: open questions (`OpenQuestion`) and a short memory of settled ones (outcome,
  answers), so a late ask or answer is told what happened. An ask for an unknown id opens it
  (`Event::QuestionOpened`); for one settled as `gone` it reopens it; an answered one returns the answers.
  It closes (`Event::QuestionClosed { outcome, answers, by }`) when: a client answers (`answered`, the
  device's name in `by`); the mod reports the terminal won (`answered_in_terminal`; if a client's answer had
  been accepted in the same moment, a second `QuestionClosed` corrects it); the mod reports an abort
  (`aborted`); or it is abandoned (`gone`): its held ask dropped before the hub answered (Esc and reload close
  the fetch), a hello from a new copy of the mod (`started_ms` changed), the session's end, or no ask held
  nor made for 10 s (sweep).
- **Clients.** `ClientMsg::Answer { session_id, question_id, answers }` after login (answers keyed by question
  text, as the tool's own result; a multi-select answer is labels joined with ", "; free text is the "Other"
  answer). The hub replies `ServerMsg::AnswerResult { session_id, question_id, accepted, reason }`, reason
  `stale` (settled already), `unknown_question`, `unknown_session` or `bad_answer`. The snapshot's
  `SessionState` gains `questions` (serde default). All additions; nothing renamed.
- **Client library.** `Client::outbox()` gives a sender; `next()` sends queued messages while it waits.
- **watch.** Lists open questions on the board and as events, and reads commands on stdin:
  `answer <question id prefix> <answer>[ || <answer to the next question>]`; an answer of option numbers
  (`2` or `1,3`) stands for those labels.

### Code (19:02)

- b13c857 `feat(hub)`: protocol, state, server, client outbox, watch, tests. State: per session the open
  questions (how many asks are held, when the last ended) and the last 64 settled ones (outcome, answers,
  device). A `QuestionDone` from the mod that disagrees with what the hub said before (a client's answer
  accepted in the moment the terminal won, or `gone` before the mod's `aborted`) emits a second
  `QuestionClosed`; clients take the last. Hyper drops the `/mod/ask` handler when the mod closes the fetch, so
  the drop is seen at once (`tests/serve.rs` `an_ask_dropped_by_the_mod_abandons_the_question`, < 2 s); the
  10 s idle sweep is the fallback. Every held ask is woken on any `QuestionClosed` (one `Notify`), so the
  losing fetch ends within ~100 ms of the terminal's answer instead of holding 25 s. The crate's tokio gains
  `io-std` and `io-util` (watch reads stdin); the lib still builds with `--no-default-features`.
- 9172404: the watch keeps the last 20 closed questions, so `answer` on one reaches the hub and shows its
  refusal (open ones match first).
- afadd8e: the mod (`MOD_VERSION` 0.2.0). `tool.call` on `AskUserQuestion`: `next(e)` raced against the
  `/mod/ask` loop (100 ms between asks, 2–5 s backoff on errors, a hello on `known: false`); the hub's answer
  returns `{ result: { questions, answers } }` with the input's own questions; the outcome is queued as
  `question_done`; after an abort it is queued without scheduling a flush.
- Tests: 106 in `claude-hub` (state 8 new, protocol 3, watch 2, serve 4); 402 in the workspace at b13c857;
  lint clean.

### Live check, 18:53 to 19:01

Hub `serve --mod-socket /tmp/hub-s3/mod.sock --state-dir /tmp/hub-s3/state --listen 127.0.0.1:47913`, `watch`
paired from `claude-hub pair`'s payload in tmux session `hub-s3`, logging to `/tmp/hub-s3/watch.log`; one
interactive haiku session with `--plugin-dir` this worktree's `plugins/hub`, the no-op `claude-notify`,
`--debug-file /tmp/hub-s3/debug-a.log`. Hub log `/tmp/hub-s3/hub.log`.

- **Answered from the client after more than 30 s: yes.** Question opened 18:54:30 (the dialog on screen in
  the terminal meanwhile); `answer WBtZ8 3` from the watch at 18:55:27, 57 s later: `answer ... accepted`,
  `answered by watch-s3: Which colour do you prefer? -> Blue`, the dialog closed by itself, the transcript
  showed `Answered Claude's questions: · Which colour do you prefer? → Blue` and the model replied `BLUE`.
  Debug log: `tool.call AskUserQuestion toolu_01WGz...: resolved by a hooks module (result)`; no budget,
  timeout or lingering line.
- **Answered in the terminal, then a late client answer: refused as stale.** Tree question, Elm picked in the
  terminal at 18:57:39: `answered in the terminal: ... -> Elm`, the model replied `ELM`; `answer 6hAphfcW4EU 1`
  from the watch at 18:57:43: `refused: stale` (hub: `answer to ... from watch-s3 refused: stale`). A fruit
  question went the same way (Pear, 18:56:00).
- **Esc during an open question clears it: yes.** River question, Esc at 18:58:03: the watch showed `gone`
  (the hub saw the held fetch close) and in the same second `aborted` (the mod's report); the transcript said
  `Declined to answer Claude's questions` and the turn ended. The mod kept working: the next question
  (18:58:31) was answered from the watch with free text, `Turquoise`, and the model replied `TURQUOISE`.
- **A long wait has no time limit**: the metal question stayed open 145.7 s (`tool.call settled in
  145699.6ms`), the mod asking every 25 s, until answered in the terminal (Iron).
- **A mod reload doesn't land mid-question**: `register.ts` changed at 18:58:54 with the question open; the
  engine reloaded the mod only at 19:01:10, 1 s after the `tool.call` hook settled (`hub@inline reloaded in
  7.9ms`, hub `hello ... (again, 2 so far)`). The hub's "a new mod copy abandons its questions" rule is a
  fallback (unit-tested), not seen live.
- Stopped after: session `/exit` (`ended (prompt_input_exit)`), tmux session `hub-s3` killed, hub by PID. The
  `claude-hub serve` on `/tmp/app-s2/mod.sock` still running is the `app` worker's.

### New protocol messages (additions only; nothing renamed or removed)

- Mod → hub: `POST /mod/ask` with `AskRequest { session_id, question_id (the tool_use_id), agent_id,
  questions: [Question] }`, answered within `poll_hold` by `AskReply { known, status: open|answered|closed,
  answers }`. `ModEvent::QuestionDone { question_id, by: hub|terminal|aborted, answers, at_ms }` in
  `/mod/events`.
- `Question { question, header, options: [QuestionOption { label, description, preview }], multi_select,
  ..extra }` (other input fields such as `kind`, `min`, `max` kept as given). `Answers`: question text to
  answer (a label, labels joined with ", ", or free text).
- Hub → clients: `Event::QuestionOpened(OpenQuestion { session_id, question_id, agent_id, questions,
  asked_ms })`; `Event::QuestionClosed { session_id, question_id, outcome:
  answered|answered_in_terminal|aborted|gone, answers, by }`; `SessionState.questions` in the snapshot (serde
  default); `ServerMsg::AnswerResult { session_id, question_id, accepted, reason:
  stale|unknown_question|unknown_session|bad_answer }`.
- Client → hub after login: `ClientMsg::Answer { session_id, question_id, answers }` (as a first message it is
  refused `bad_message`); `Client::outbox()` sends it from the library.
- An older client skips the new events (`client::receive` drops what it can't parse) and ignores the new
  snapshot field. Rust code matching `Event`, `ServerMsg`, `ClientMsg` or `ModEvent` exhaustively, or building
  `SessionState` by hand, needs the new arms or field.

### Lines for `docs/code.md`

- `crates/claude-hub/src/state.rs`: also each session's open questions and the last settled ones (`ask`,
  `ask_status`, `ask_ended`, `answer`, `AnswerError`); a question is abandoned on a dropped ask, a new mod
  copy's hello, the session's end, or 10 s with no ask.
- `crates/claude-hub/src/server/mod.rs`: `/mod/ask` holds an ask up to `poll_hold`, woken by any closed
  question; `server/clients.rs` takes `answer` messages after the login.
- `crates/claude-hub/src/client.rs`: `Client::outbox()` for messages to the hub.
- `crates/claude-hub/src/watch.rs`: open questions on the board and as events; `answer <id> <answer>[ || ...]`
  on stdin (option numbers stand for labels).
- `plugins/hub/hooks/register.ts`: `tool.call` races `AskUserQuestion`'s dialog against the hub.

### Open after stage 3

- Not tried live: a question from a subagent (subagents normally lack `AskUserQuestion`; the hub keeps
  `agent_id` for one), and two sessions asking at once (state tests only).
- Esc shows the question closed twice (`gone`, then `aborted`). Harmless for a client that takes the last; the
  app could wait a moment before showing `gone`.
- A client's answer accepted in the same moment the terminal wins is corrected by a second `QuestionClosed`,
  but its `AnswerResult` already said accepted (unit-tested, not seen live).
- `annotations`, `kind: text|number` questions and previews pass through to clients, but the watch shows only
  labels; the app decides how to show them.
