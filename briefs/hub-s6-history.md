# Brief: `hub` stage 6, older transcript pages on demand

Role: worker. Branch: `worktree-hub-s6-history` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`. Not `crates/claude-app/` (another worker adds the app's action buttons at the same time and
reads the protocol: additions only, and no new `Event` variant or `SessionState`/`SessionInfo` field, since the
app matches `Event` exhaustively and builds those structs in tests), not `nix/`, `docs/code.md`, `STATUS.md`
or `plans/`.

## The symptom

What has to exist at the end: stage 6 of `plans/hub.md`, decision 7 there. The hub keeps 200 rows per
conversation (`claude_hub::state`); a client scrolling past them, or reconnecting after a hub restart, has
nothing older. A client asks for a page of older rows of a session's conversation (main or an agent), before
a given row, and gets them in the same `Row` shape as live ones, with a flag when the start is reached. The
hub reads them from the session's transcript files (`transcript_path` from the mod's hello, and the
subagents' files beside it), not from a full copy of its own; the mod's transcript read is the fallback if the
files can't be found. Ended sessions whose files are still on disk can be paged too.

## The evidence

- The hub as it is: `crates/claude-hub/` (`docs/code.md`), `src/title.rs` already reads the transcript file
  incrementally; the mod turns transcript rows into `Row` in `plugins/hub/hooks/register.ts`, and the page
  must give the same result for the same row (uuid, blocks, agent id).
- Stages 1–5 findings in `briefs/done/hub-s*.md`.
- The user's hub runs as a systemd user service with the mod enabled in every session: test on a temp socket
  and port, and use `--settings` to switch off the user's copy of the mod in a test session (stage 5's
  findings say how). Don't touch the user's service or sessions.

## What was ruled out, and how

- A full copy of every transcript in the hub: not wanted (decision 7).

## What a good answer looks like

From the test client, a live session's main conversation and a subagent's page back to their first row, the
rows identical (same uuids and blocks) to what arrived live; a page for a session the hub saw before its own
restart works; a large transcript (find a long one under `~/.claude/projects/`, read-only) pages quickly
without reading the whole file each time if that's cheap to avoid. Tests with fixture transcripts. Lint and
tests pass. Findings: what you ran and saw, the new protocol messages, the lines for `docs/code.md`.

## Findings

Worker log, 2026-12-03, from 8844243. Not marked large: the worker writes the code itself.

### Live rows against the transcript (20:17)

Hub `serve --mod-socket /tmp/hub-s6/mod.sock --state-dir /tmp/hub-s6/state --listen 127.0.0.1:47916`
(log `/tmp/hub-s6/hub.log`), `watch --json` to `/tmp/hub-s6/watch.jsonl`, one interactive haiku session
`sess-s6` in tmux session `hub-s6` (`--plugin-dir` this worktree's `plugins/hub`, `--settings
'{"enabledPlugins":{"hub@claude-stuff":false}}'`, `CLAUDE_HUB_SOCKET`). One prompt: thinking, three Reads
(one an error), a background subagent with a Read, two turns. Transcript
`~/.claude/projects/-tmp-hub-s6-scratch/b974c87d-cfc5-4df4-988b-4dca0231eef1.jsonl`, subagent
`.../b974c87d-.../subagents/agent-aaa1a3a1a0bd75893.jsonl` (+ `.meta.json`).

What a live row is, line for line in the transcript (2.1.332):
- Every live row but one kind has a transcript line with the same `uuid`: lines of `type` `user`, `assistant`
  and `system`. `attachment` lines the mod skips; `queue-operation` lines have no uuid, and the mod's `queue`
  door rows (a queued message, sent again under another uuid when delivered) are in no file.
- `user`/`assistant`: `message.role`, `message.content` (a string, or blocks: one block per assistant line,
  as the mod sees it), `isMeta` at the top level. `system`: no `message`; role `system`, `name` the
  `subtype`, blocks `[text content]` when the line has a `content` string, else `[]` (stop_hook_summary,
  turn_duration live had `[]`; s5's `informational` "hub: reloaded" had its text). `is_meta` false on the live
  system rows, and `turn_duration`'s line says `"isMeta":false`.
- A subagent's rows are only in its own file `<transcript stem>/subagents/agent-<agent id>.jsonl`, every line
  with `agentId`; the main file had no row with `agentId`.
- What differs by nature: `door` (not in the file) and `at_ms` (the mod's clock at the hook; the file has
  `timestamp`, a few ms earlier).

### Design (20:25)

- **Client → hub**: `ClientMsg::History { session_id, agent_id?, before?, limit? }` after the login (as a first
  message: `bad_message`). No `before`: the newest rows. `limit` 100 by default, clamped to 1..500.
- **Hub → that client**: `ServerMsg::History(HistoryPage { session_id, agent_id, before, rows, start, reason
  })`; `rows` oldest first, `start` true when nothing is older. `reason` instead of rows: `unknown_session`,
  `unknown_agent`, `unknown_row`, `bad_request` (an id that isn't `[A-Za-z0-9_-]`), `read_failed`.
- **Rows**: `claude_hub::history::row_from_line` mirrors the mod's `convertAppended` (same 8000/2000 cuts in
  UTF-16 units, same depth limit, `String()` and `!!` semantics), `door` `history`, `at_ms` from
  `timestamp`. A surrogate pair the 8000 cut would split is left out whole where JavaScript keeps half.
- **Files**: the main transcript from the session's hellos (`transcript_path`, kept for the hub's run even
  after the session ends); else `<projects>/*/<session_id>.jsonl` with projects `$CLAUDE_CONFIG_DIR/projects`
  or `~/.claude/projects` (so ended sessions and ones from before a hub restart work). A subagent's file:
  `<stem>/subagents/agent-<agent_id>.jsonl`.
- **Reading**: backwards from the end, or from the line of `before`, in 256 KiB chunks, until `limit` rows and
  one more (for `start`). Each page's row offsets and `before`'s are kept (`Anchors`, per file, checked
  against dev/inode and the line at the offset), so the next page reads only its own bytes. An uncached
  `before` is searched for from the end. Reads run on a blocking thread, two at a time per connection; the
  reply goes out on the connection's own channel.
- **The mod fallback is not built** (see below).
- Not added, on purpose: an `Event` variant or a `SessionState`/`SessionInfo` field. `ServerMsg` gets a
  variant, which the app matches with `_`.

### Code and tests (20:38)

- 1567bcd: `src/history.rs` (reader, conversion, `Anchors`, `find_transcript`, `agent_path`) with 9 tests on
  a fixture cut from the 20:17 session (`tests/fixtures/history/`: its transcript and subagent file with
  attachments shrunk and request records dropped, and `live-rows.json`, the rows `watch --json` received
  live): every page row equals its live row but for `door` and `at_ms` (at most 17 ms apart), paging back two
  at a time with and without the anchor cache gives every row once, chunk boundaries with 100 KB lines, a
  partial last line, a file that grows or is rewritten between pages, the conversion's edge cases.
- 22c17a9: protocol, server (`serve_with_projects`; `serve` uses the default folder), watch (`history
  <session> [<agent>|main] [<before>|-] [<limit>]` on stdin, full ids it hasn't seen accepted), 2 serve tests.
- fcff2e0: `before`'s own offset is kept too (a second page before the same deep row went from 185 ms to 1 ms).
- 140 hub tests, 460 in the workspace, lint clean.
- **Flaky app test, not from this branch**: `claude-app::hubs a_transcript_and_an_answer_through_the_hub`
  failed 4 of 5 runs here (`left: (1, 0, 3)`, `right: (0, 0, 3)` at `crates/claude-app/tests/hubs.rs:235`)
  while the machine was busy, and 2 of 4 on a detached worktree of `main` (8844243) at the same time; both
  passed 6 of 6 once quiet. Timing-dependent; the app's.

### Live checks (from 20:20)

- **Main and subagent pages equal what arrived live.** Test hub restarted on the new build (the session
  re-announced and gave its `transcript_path`), then `history b974c87d-...` and `history b974c87d-...
  aaa1a3a1a0bd75893` from `watch`: 19 rows and 5 rows, both `start`, 6 ms and 5 ms. Against the 25 rows
  `watch --json` had received live: 24 identical but for `door` and `at_ms` (live 0–17 ms later), the 25th
  the `queue` row, which is in no file.
- **The largest transcript on the machine** (`~/.claude/projects/-home-norpie-repos-Leonida-tandem/0894d5de-...jsonl`,
  126 MB, 10557 rows, read only), found by session id under the projects folder: release build, paged from
  the end back to the start 100 at a time, 106 pages, median 2 ms, p90 5 ms, max 85 ms; the pages put
  together are exactly the file's rows in order, none twice (`/tmp/hub-s6/scripts/checkpages.py`). A page
  before a row 500 rows from the start, not cached: 185 ms (1.6 s in the debug build); the same again: 1 ms.
- **A second session with more kinds of row** (`sess-s6b`, `0095632f-...`, bypass mode): an output-token-limit
  note, two interrupts, a queued prompt, a background subagent with four Bash calls, a 12 KB tool result
  (cut at 8000), `/rename` and two `/compact`s. Paged 3 at a time (main) and 2 at a time (subagent) back to
  the start, then whole. Two findings, fixed in be054fb: a `system` `local_command` line (the `/rename`
  record and its stdout) reaches the mod with role `user`; and a typed command the model sees (`/compact
  keep it very short`) is filed as `<command-name>/compact</command-name> ... <command-args>keep it very
  short</command-args>` but reaches the mod as the typed line. After the fix every live row that is in a file
  is identical (41 of 44). The three others: two `queue` rows, and one `[Request interrupted by user]` note
  sent live from a turn the engine never filed. The pages have 4 rows per `/compact` the mod never saw (the
  `compact_boundary` notice, the summary as a non-meta user row, the command's caveat and stdout); kept, as
  they are the conversation's.
- **An ended session from before a hub restart**: `/exit` in `sess-s6b`, hub restarted, no hello for it:
  `history 0095632f-...` and its subagent found under `~/.claude/projects` (39 and 10 rows, `start`, 1 ms and
  0 ms), the same rows as before.
- Stopped after: both sessions `/exit`ed, tmux session `hub-s6` (and the watch in it) killed, hub by PID.
  The user's service (`claude-hub serve` from the nix store) left alone.

### Not built: the mod's transcript read as a fallback

The brief asks for it when the files can't be found. Not built, for the lead to decide:
- `$.session.info().transcriptPath` is empty only "in a session that keeps none on this machine". In 2.1.332
  the one way to get that is `--no-session-persistence`, which works only with `--print`, and `-p` sessions
  don't poll the hub (stage 1), so the mod couldn't be asked. A session on this machine that polls has its
  file, and the hub finds it by its hello or its id.
- The mod's read (`$.session.messages`) gives `SessionMessage`s: text blocks joined, no thinking, no
  `system` rows, at most the last 4096 rows and nothing before a given row. Its rows would differ from the
  live ones (the `backfill` shape).
- What it would take: `Hello.history`, a `ModReply.reads` list on the poll, `POST /mod/read` with the page,
  the hub waiting up to ~10 s for it; rows with door `backfill`.

### New protocol messages (additions only)

- Client → hub after login: `ClientMsg::History { session_id, agent_id?, before?, limit? }`.
- Hub → that client: `ServerMsg::History(HistoryPage { session_id, agent_id, before, rows, start, reason })`.
  Rows have door `history`, `at_ms` from the transcript. Reasons: `unknown_session`, `unknown_agent`,
  `unknown_row` (`before` not in the file: a `queue` row, or one the engine never filed; ask with an older
  one), `bad_request`, `read_failed`.
- Library: `claude_hub::history` (server feature), `server::serve_with_projects`, `server::default_projects_dir`.
  `Config` unchanged (the app's tests build it).
- No `Event` variant, no `SessionState`/`SessionInfo` field. The app needs a `ServerMsg::History` arm only
  where it matches `ServerMsg` without `_`.

### Lines for `docs/code.md`

- `crates/claude-hub/src/history.rs`: older rows on demand: a transcript line as the row the mod sends
  (`row_from_line`, the mod's `convertAppended` in Rust), pages read backwards from the end or from a row
  (`Anchors` keeps where pages' rows are, per file), `find_transcript` under the projects folder,
  `agent_path` for a subagent's file. `tests/fixtures/history/` a recorded session's files and its live rows.
- `crates/claude-hub/src/server/mod.rs`: each session's transcript path from its hellos (kept after it ends),
  `serve_with_projects` (`serve` uses `$CLAUDE_CONFIG_DIR/projects` or `~/.claude/projects`).
- `crates/claude-hub/src/server/clients.rs`: `history` messages, read on a blocking thread two at a time per
  connection, answered on the connection's own channel.
- `crates/claude-hub/src/watch.rs`: `history <session> [<agent>|main] [<before>|-] [<limit>]` on stdin, a
  line per page and one per row.

### Open after stage 6

- The mod fallback (above).
- `before` must be a row in the file: a client whose oldest row is a `queue` row or an unfiled note gets
  `unknown_row` and asks again with its next one.
- Rows the mod never saw live are in pages (`/compact`'s four); live rows never filed aren't. A client merges
  by uuid.
- Other `system` subtypes may also reach the mod with a role; only `local_command` was seen doing so.
- The app's flaky `a_transcript_and_an_answer_through_the_hub` (above).
