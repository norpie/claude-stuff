# Brief: `app` stage 3, transcripts, the inbox and answering questions

Role: worker. Branch: `worktree-app-s3-transcripts` from `main`. Files it may touch: `crates/claude-app/`,
`crates/claude-notify/` (the deep link only), and in the root `Cargo.toml` only new entries under
`[workspace.dependencies]`, plus `Cargo.lock`. Not `crates/claude-hub/`, `plugins/hub/`, `nix/` or `flake.nix`
(the `hub` stage 4 worker's; if the client library or protocol needs a change, message the lead with what and
why), not `docs/code.md`, `STATUS.md` or `plans/`.

## The symptom

What has to exist at the end: stage 3 of `plans/app.md`, the first version the user would use. Decisions 1, 4,
6 and 8 there bear on it.

- **Transcripts.** Tapping a session (or an agent) opens its live transcript: prompts, replies and agent
  reports in full; each tool call one line (tool, target, ok or failed) that expands to its input and output;
  thinking hidden. Subagents' conversations reachable from their parent (the agent tree from stage 2). Long
  transcripts stay smooth: render only what is on screen or near it. Live rows append without jumping the view
  when the user has scrolled up. The hub keeps 200 rows per conversation (`claude_hub::state`); older pages are
  `hub` stage 6, so show where the kept history starts.
- **The inbox.** On the home screen, every open question across hubs (session, project, agent, how long it has
  waited), from `SessionState.questions` and `QuestionOpened`/`QuestionClosed` (`briefs/done/hub-s3-questions.md`
  has the messages; a question can get two `QuestionClosed`, take the last).
- **Answering inside the transcript.** A question opens in its session's transcript, scrolled to it, so the
  user reads the context first and answers when ready: options (single and multi-select, with descriptions and
  previews when given) and a free-text "Other". Sent with `ClientMsg::Answer` through `Client::outbox()`;
  `AnswerResult` shown (accepted, or `stale` because the terminal answered first). Nothing forces an answer.
- **Deep link.** Tapping a `claude-notify` notification opens the app on that session (or its question):
  an Android intent filter for a link scheme of the app's, and `claude-notify` setting that link as the
  notification's click where it knows the session. Say in Findings what the notify side can know (session id,
  machine) and what it can't.
- The keyboard inset gets its real check here, with the "Other" field.

## The evidence

- The app as it is: `crates/claude-app/` (`docs/code.md` lists the files), stage 2's findings
  `briefs/done/app-s2-board.md` (build, install, driving the phone with adb, the hub on jupiter).
- The protocol: `crates/claude-hub/src/protocol.rs` (`Row`, `Block`, `OpenQuestion`, `ClientMsg::Answer`,
  `ServerMsg::AnswerResult`); the board drops rows today (`board.rs`).
- `claude-notify`: `crates/claude-notify/` (`ntfy.rs` already has a `click` field) and `plans/notify.md`.
- The look: the desktop window's `ui/` and stage 1–2's page.

## What was ruled out, and how

- Remote Control's way (a question as a modal that locks the user in): what the user wants to get away from
  (decision 1).

## What a good answer looks like

On the phone against a hub on jupiter: a live session's transcript reads well (a long one, several hundred
rows across agents, scrolls smoothly), a tool call expands, a subagent's transcript opens from the tree; a
question asked by the session shows in the inbox, opens in its transcript, and an answer from the phone
(an option, and free text) reaches the model; a question answered in the terminal leaves the inbox and an
answer the phone sends late shows as stale; a notification tap opens the app on its session. Tests for the
transcript model (rows into lines, tool calls paired with results, the inbox from events) without the phone.
Lint and tests pass. Write under Findings what you ran and saw, what the user should try, and the lines for
`docs/code.md`.

## Findings

Worker log, 2026-12-03, from 19:10. Branch `worktree-app-s3-transcripts`.

### Live sample (19:13 to 19:17)

Hub `serve --mod-socket /tmp/app-s3/mod.sock --state-dir /tmp/app-s3/state --listen 0.0.0.0:47820`, a
`watch --json` client logging to `/tmp/app-s3/watch.jsonl`, one haiku session in tmux session `app-s3` from a
scratch repo `/tmp/app-s3/demo` (branch `transcripts`), no-op `claude-notify` on `PATH`. What the rows look
like (saved as `crates/claude-app/tests/fixtures/session.jsonl`):

- Doors: `prompt` (the user's, and an agent's first row, its task), `response` (assistant), `tool-result`,
  `queue` (`<task-notification>`s), `command` (`<command-name>` and `<local-command-stdout>`), `note`
  (`is_meta` system reminders), `notice` (system rows with no blocks: `stop_hook_summary`, `turn_duration`).
- Each assistant block comes as its own row (thinking, text, tool_use separately).
- Background agents end with a `<task-notification>` (`task-id` = the agent's id, `tool-use-id` = the Agent
  call, `summary`, `status`, `result` = the report in full). **Each notification arrived twice** (two
  `queue` rows, different uuids, same text: once queued while a question was open, once delivered); the
  transcript drops a user text equal to an earlier `queue` row's.
- `AskUserQuestion`'s input spells `multiSelect`; the hub's `OpenQuestion` has `multi_select`. The question
  id is the call's `tool_use_id`, so the question sits on its call in the transcript.
- Haiku sessions have no `Grep` tool here (it failed with `No such tool available`).

### Design

- `src/transcript.rs`: a `Conversation` per (session, agent) keeps rows by arrival (dedup by uuid, 1000 kept;
  `cut()` when older rows were dropped by the hub or here, or the first row is the mod's `backfill`).
  `items()` makes the page's items: `prompt`, `reply` (an assistant row's text blocks joined), `tool` (one
  line: name, target, ok/failed/running; input and output for the expanded view), `agent` (an Agent call:
  type, description, the agent id from the notification's `tool-use-id` or by description, the report when it
  ran in the foreground), `report` (a task notification, its result in full), `question` (on its
  `AskUserQuestion` call; state open/answered/answered_in_terminal/aborted/gone from the hub's events, the
  last `QuestionClosed` winning; `waiting` or `done` when the hub's account isn't known), `notice` (slash
  commands, their output, interruptions, lost events). Thinking, meta rows and empty system rows are left out.
  A result whose call is older than the kept rows shows as "Earlier call". An open question with no call in
  the rows goes at the end of its conversation.
- Markdown is rendered in Rust (`pulldown-cmark`, tables, strikethrough, task lists): raw HTML becomes
  text, links and images keep only their text, so nothing from a session becomes markup on the page.
- `board.rs` keeps per session the conversations, open questions, how closed ones ended, and this app's
  answers (`sending`, then `accepted` or `refused: <reason>` from `AnswerResult`). `apply` says whether the
  board and/or a transcript changed. A snapshot that overlaps what the app has keeps the older rows.
- `hubs.rs`: the board view gains `inbox` (every open question across hubs, oldest first). One transcript is
  watched at a time (`open_transcript`): the next `transcript` event carries all of it, later ones only the
  items from the first changed one on (`from`, `len`, `rev`/`base` so the page can tell it missed one and ask
  again). `answer` checks the answers as the hub would, marks it sending and puts `ClientMsg::Answer` in the
  client's outbox; refused while the hub is offline.
- `lib.rs`: commands `open_transcript`, `close_transcript`, `answer`, `hub_of_session`, `take_link`; events
  `board` (only when the board changed) and `transcript`, both coalesced per 100 ms. Links
  (`claude-app://session/<session id>[?q=<question id>]`): on Android from `tauri-plugin-deep-link`, kept until
  the page takes them; on the desktop the first argument.
