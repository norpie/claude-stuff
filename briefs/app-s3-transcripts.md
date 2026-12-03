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
