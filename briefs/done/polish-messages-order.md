# Brief: messages between sessions in the transcript, and the board ordered by activity

Role: worker. Branch: `worktree-polish-messages-order` from `main`. Files it may touch:
`crates/claude-transcript/`, `crates/claude-tui/`, `crates/claude-app/src/board.rs` and its tests,
`crates/claude-app/ui/` (`app.js`, `transcript.js`, `style.css`), `crates/claude-hub/` only if the board needs
a time the hub doesn't send yet (say so in Findings first), this brief. Not `docs/code.md`, `STATUS.md` or
`plans/` (the lead's).

## Where it stands

Done (21:39). Items 29 and 30 built (steps 1-5 by a coder), checked on the Note20 against a temp hub, lint
clean, workspace 1163/1163 on `44effe2`. Branch `worktree-agent-a9864daec2a5e6279`. Open: a SendMessage to an
agent still shows the tool's JSON `success` as its output; with no turn since the hub started, a session's
place falls back to `last_hello_ms`; no live TUI run (its tests only).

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

1. **Messages between sessions in the transcript** (`crates/claude-transcript/src/transcript.rs`).
   - `SpeakerKind::Session` and a field `name: Option<String>` on `Speaker` (skipped when None): a message's
     sender as `from-name`, else `from` (a `uds:/…/<pid>.sock` reads as `session <pid>`).
   - `is_message` also takes rows starting `<cross-session-message`; `parse_message` returns who sent it (agent,
     lead or session) and the body between the open tag's `>` and `</cross-session-message>`, whatever
     attributes the tag has (`from`, `hop-chain`, `from-name`, `from-mode`, any order). Both first lines ("sent
     a message:" and "sent a message while you were working:") and the bare queue form.
   - The dedupe key leaves `hop-chain` out (the queue row has it, the delivered one doesn't): key on the kind,
     the shown sender and the body.
   - An outgoing `SendMessage` stays `Item::Tool` with `name` `SendMessage`, `target` `→ <who>` plus
     ` · <summary>` when there is one (who: an agent known in `cx.agents` by id or `name` reads as its type and
     description, a `uds:` path as `session <pid>`, else `to` as given), and `input` the message text alone.
     `ListAgents` is left as it is (empty target, its listing as output, which reads well).
   - Tests (made-up bodies in the real envelopes): delivered, delivered while working, bare queue row with
     hop-chain then delivered (shows once), from without from-name, outgoing SendMessage to a session, to an
     agent, with and without summary.
   - Check: `nix develop -c cargo nextest run -p claude-transcript`.
2. **The message's look in both clients.** TUI `crates/claude-tui/src/render.rs`: a session's message is a
   card like an agent's (closed to its header, opens on Enter or a click), headed by the sender's name in a colour
   of its own (`--chart-3`'s neighbour is taken by notices: use `--chart-4`), no kind word. App `ui/transcript.js`
   `speakerTag`/`openSpeaker` and `ui/style.css`: the tag is the sender's name, the bubble gets `from-session`
   (border in another colour than `from-agent`), a tap does nothing. Check: a TUI test in
   `crates/claude-tui/tests/session.rs` like `a_message_from_an_agent_is_a_card_closed_to_its_header`, plus a
   render unit test; `node --check` on the JS.
3. **The hub's last activity** (`crates/claude-hub`: `protocol.rs`, `state.rs`, `watch.rs` where it builds
   events; every `SessionInfo {…}` literal in the workspace). `SessionInfo.active_ms: Option<u64>` (serde default,
   skipped when None) set to `now` whenever `turn()` changes a busy flag (the session's or an agent's), and
   `Event::Turn` gains `at_ms: Option<u64>` (serde default) with the same time. Check: a state.rs test that a
   turn start and end set `active_ms` and the event's `at_ms`; workspace builds.
4. **The order** (pure, shared: `crates/claude-transcript/src/order.rs`, exported from `lib.rs`).
   `by_activity<T>(items: Vec<T>, project: impl Fn(&T) -> &str, running: impl Fn(&T) -> bool,
   active_ms: impl Fn(&T) -> u64) -> Vec<T>`: sort running first, then `active_ms` newest first (ties keep the
   input order), then gather each project's items behind its first one, keeping that order. TUI
   `crates/claude-tui/src/board.rs` `rows()`: running is `Busy`, `Waiting` or `Agents`; activity is
   `active_ms`, else `last_hello_ms`; the client sets `info.active_ms` from `Event::Turn.at_ms`. Check:
   unit tests for `by_activity`, and `rows_sort_by_project_machine_first_seen` replaced by one for the new order
   (running first, idle newest first, a group following its first session, a Turn moving a session up).
5. **The app's order** (`crates/claude-app/src/board.rs`, `src/hubs.rs`'s sort): `SessionView.active_ms` (as in
   step 4, also set from `Event::Turn.at_ms`); the live sessions (not ended, connected) ordered with
   `by_activity`, running being `busy`, a running agent, or an open question; reachable hubs' sessions still
   before stale ones; ended or away ones stay as they are (by `last_ms`). Check: a test in `board.rs` or
   `hubs.rs`; `ui/app.js` needs no change if it keeps the order it gets.
6. **Runs** (mine): the app on the Note20 against a temp hub fed a recorded session with a cross-session
   message and an outgoing SendMessage, and two sessions whose order flips with a turn; screenshots. Lint and the
   full workspace tests.

Steps 1–5 write code: a `coder` builds them (five code steps); step 6 is runs and stays with me.

## Findings

- **No last-activity time in the protocol (21:15).** `SessionInfo` has `first_seen_ms`, `last_hello_ms` and
  `busy`; `Event::Turn` has no time. A client's own clock on `Turn` would be lost on a reconnect and wrong for
  events replayed after a resume. So the hub gets `SessionInfo.active_ms` and `Event::Turn.at_ms` (step 3); both
  optional, so older hubs and clients still work (a missing one falls back to `last_hello_ms`). The hub keeps
  sessions in memory, so after a hub restart every session falls back until its next turn. No mod change.
- **What the clients show now (21:15).** A delivered `<cross-session-message>` row starts with "Another Claude
  session sent a message", so `is_message` takes it, but `parse_message` looks only for `<agent-message
  from="`, returns None, and the row falls through as the user's prompt with the tag and boilerplate. The queue
  copy (bare tag) isn't a message at all, so both show. An outgoing `SendMessage` is a generic tool: its target
  is the first string field of the input (`message`'s first line, keys sorted), its input the JSON. `ListAgents`
  has no input; its result is a readable listing.
- **Real forms (ky-* transcripts, read only).** The queue row carries `hop-chain="…"` between `from` and
  `from-name`; the delivered copy and the `queued_command` attachment don't. Delivered rows are `isMeta` user
  rows with string content. Outgoing `to` is a session name (`bi-lead`), a `uds:` socket path, or an agent id
  or name; the result for a session is `“<summary>” → <to> (…)`, for an agent a JSON `success`.
- **21:18 Step 1 done** (`0897abe`, coder): claude-transcript 78/78, lint clean. `parse_message` returns a
  private `Sender`; the SendMessage target is built in `call_item` (`target` has no `Context`). A SendMessage's
  output (the tool's JSON `success` for an agent) still shows as the call's output.
- **21:27 Step 2 done** (`170aa78` cherry-picked, coder): claude-tui + claude-transcript 418/418, lint clean,
  `node --check`. TUI: `session_colour()` (`--chart-4`). App: the coder used `--good`, which reads as a
  success state; I changed it to `--m-fable` (blue), since the palette has no spare colour.
- **Step 3 done** (`b63ef3e`): claude-hub 328/328. `active_ms` changes emit no `SessionUpdated`; clients take
  it from `Event::Turn.at_ms` and from the next snapshot.
- **21:30 Step 4 done** (`38b4bb6`): transcript + tui 425/425. Tests that leaned on the old order were
  reordered (`tests/board.rs` five setups by hello order, `tests/notices.rs` `kk` for `jj`,
  `rows_group_by_project_and_name_themselves`); `tests/common/mod.rs` `TempHub::hello` sleeps 3 ms so hellos
  don't tie on the clock. A `SessionUpdated` keeps the client's `active_ms` when the new info has none. Two
  early runs failed on a vanished `/tmp/nix-shell.*` dir (another session's shell ending), not seen again.
- **Step 5 done** (`b67cce0`): claude-app 86/86. `SessionView.active_ms`/`running` (busy, an open question or
  a busy agent); `hubs.rs` `order_sessions`: live sessions of reachable hubs, then of stale hubs, each
  `by_activity`, then ended or away by `last_ms`. `ui/app.js` unchanged (it filters, keeping the order).

### On the Note20 (21:35 to 21:37)

APK from `b67cce0`; temp hub `pmobox` (this branch's `claude-hub`, `/tmp/polish-messages-order/hub/`, socket
`mod.sock`, `127.0.0.1:47993` through `adb reverse`); three made-up sessions posted by
`/tmp/polish-messages-order/scripts/mod.py` (`pmo-a1`, `pmo-a2` in `/tmp/pmo/alpha`, `pmo-b1` in
`/tmp/pmo/beta`; `keep` re-sends hellos every 15 s), `pmo-b1` with a ListAgents call, a SendMessage to
`alpha-lead` with its session result, and a cross-session message as a queue row (with `hop-chain`) then
delivered. Screenshots in `briefs/done/polish-messages-order/`:

- `10-a2-running.png`: a turn started on the second alpha session puts it at the top, `working`, its project's
  other session under it, beta last. `11-a2-ended.png`: once its turn ends it stays on top (newest).
  `12-all-turned.png`: after a turn each on a2, a1, b1 in that order: beta, then alpha's two; the same after a
  keep-alive round 20 s later.
- `20-transcript.png`: the message shows once, as a blue `alpha-lead` tag over a bubble with a blue left
  border holding only the body; SendMessage reads `SendMessage → alpha-lead · Ask whether login…`;
  ListAgents as before. `21-sendmessage-open.png`: opened, its input is the message text alone and its output
  the session result line.
- Seen on the way: with no turn yet, a session's place comes from `last_hello_ms`, which this script's
  keep-alive hellos refresh every 15 s, so turnless sessions swapped places under a tap (a tap meant for beta
  opened alpha). The real mod says hello once per run and keeps contact by polling (`hellos` counts stay low),
  so this is the script's doing; still, after a hub restart every session falls back to `last_hello_ms` until
  its next turn.
- Phone settings read and left as they were: screen timeout 600000, night mode yes. `pmobox` removed in the
  app afterwards, `adb reverse` for 47993 removed, hub (PID 293010) and keep loop (PID 293493) stopped.
