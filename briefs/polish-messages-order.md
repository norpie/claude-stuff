# Brief: messages between sessions in the transcript, and the board ordered by activity

Role: worker. Branch: `worktree-polish-messages-order` from `main`. Files it may touch:
`crates/claude-transcript/`, `crates/claude-tui/`, `crates/claude-app/src/board.rs` and its tests,
`crates/claude-app/ui/` (`app.js`, `transcript.js`, `style.css`), `crates/claude-hub/` only if the board needs
a time the hub doesn't send yet (say so in Findings first), this brief. Not `docs/code.md`, `STATUS.md` or
`plans/` (the lead's).

## Where it stands

Not started. `plans/polish.md` items 29 and 30.

## The symptom

Item 29, from the user (12-09): Claude Code sessions now message each other (SendMessage to another session,
ListAgents to find one), and the TUI and the app don't parse those messages; they show as the user's own
prompts with the raw tag and Claude Code's boilerplate. The user's ky-* projects (under
`~/.claude/projects/-home-norpie-repos-dc-ky-group-*`) have used it for the last two days: 291
`<cross-session-message` rows in three days.

Item 30, from the user (12-09): the board in the TUI and the app should order sessions by activity: running
sessions at the top, then idle ones from the most recently active to the longest idle. Now both sort by project,
machine and first seen (`crates/claude-tui/src/board.rs:219`; the app's order in `crates/claude-app/src/board.rs`
and `ui/app.js`).

## The evidence

Messages between agents of one session (`<agent-message from="...">`) are already parsed:
`crates/claude-transcript/src/transcript.rs:700-740` (`is_message`, `parse_message`, the queue-row dedupe in
`shows`), with tests near line 2006 and `crates/claude-tui/tests/session.rs:735`. Messages between separate
sessions use another tag, which nothing parses. Their forms, as seen in the ky-* transcripts:

- Delivered, a `user` row whose content is a string:
  `Another Claude session sent a message:\n<cross-session-message from="uds:/run/user/1000/cc-socks/425439.sock" from-name="ky-components-10" from-mode="bypass">\n<body>\n</cross-session-message>\n\n<boilerplate>`.
  Some have `hop-chain="..."` between `from` and `from-name`. There is a "sent a message while you were
  working:" variant of the first line, as with `<agent-message>`.
- Queued: a `queue-operation` row (`"operation":"enqueue"`, `content` starting with the bare tag), and an
  `attachment` of type `queued_command` whose `prompt` starts with the bare tag. Both forms exist for
  `<agent-message>` too.
- The tag's text also appears inside the SendMessage tool's description (`deferred_tools_record` attachments)
  and in `api-request-*` rows; those aren't messages.

Look at a few real rows yourself (read-only; copy, never edit those files). Tests get made-up bodies in the real
envelopes, not the ky-* projects' text.

## What a good answer looks like

- **29.** A message from another session shows as a message from that session (its `from-name`, else `from`),
  with only its body, in both the TUI and the app, like `<agent-message>`'s rows but marked as from another
  session rather than an agent of this one. Queued and delivered copies show once, as `<agent-message>`'s do. An
  outgoing SendMessage to another session reads as a message to it (who, and the text), not as raw tool input;
  check what both clients show for SendMessage and ListAgents now and fix what reads badly.
- **30.** On both boards: sessions with a turn running first (one waiting on a question or permission counts as
  running), then the rest by their last activity, newest first. Keep the grouping by project, and order the
  groups by the same rule applied to their first session. Use a last-activity time the client keeps across a
  reconnect (from the hub if it has one; if it doesn't, write in Findings what you'd add before adding it).
- Checks: unit tests in `claude-transcript` for each message form and the dedupe; a TUI test for each change;
  the app's node tests where they reach; the app built and run on the Note20 against a temp hub fed a recorded
  session, never the user's real hubs, sessions or tmux. Lint and the full workspace tests.

## Steps

## Findings
