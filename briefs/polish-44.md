# Brief: the hub's snapshot stays under the clients' frame limit (`polish` 44)

Role: worker. Branch: `worktree-polish-44` from `main`. Files it may touch: `crates/claude-hub/` (the snapshot in
`src/state.rs`, the client's connection in `src/client.rs`, the server's sending in `src/server/`, their tests),
`docs/code.md`, this brief. Not `crates/claude-app/ui/` or `crates/claude-tui/src/` (polish 43 is editing them),
unless a client needs a change it can't get through `crates/claude-hub/src/client.rs`; then message the lead first.

## Where it stands

Done 20:55, on branch `worktree-agent-a2248c932dc91bc0f`: steps 1 to 6 built; the hub caps a snapshot's rows at
2 MiB, the client takes 64 MiB, the hub logs each snapshot's size. Deploying the hub is the lead's.

## The symptom

12-14 20:45 on jupiter: both phones (app built from main) reconnected about once a second, each dropping right after
"snapshot" in the hub's log (`journalctl --user -u claude-hub`). The hub's own `watch` client, from the running
(older) hub build, fails the same way:

    disconnected: receive: Space limit exceeded: Message too long: 17200462 > 16777216 (retrying in 1s)

16777216 is tungstenite's default `max_frame_size`; its `max_message_size` defaults to 64 MiB. Neither the client
(`client.rs`, `client_async` without a config) nor the hub sets them. The snapshot (`State::snapshot_of`,
`state.rs`) sends every session the hub holds, with all its agents and every row of every ring, plus notifications.
After a day of many workers and subagents it reached 17.2 MB, so no client of any version can log in.

## What a good answer looks like

- **The hub bounds what a login costs.** Find out first what the 17 MB is made of (sessions, ended or live; agents;
  rows per ring; notifications), and write the figures here. Then cap the snapshot so it stays well under 16 MiB
  however long the hub runs: for instance ended sessions sent without their rows (or with the last few) and
  fetched on demand if the clients already have a way to, or ended sessions dropped after some age. Pick what
  costs the clients least; if a choice changes what a user sees (an old session's rows gone from the app), state
  it in the findings. Old clients already installed have the 16 MiB frame limit, so the hub's cap is what must
  fix them.
- **The client accepts larger frames**: set a `WebSocketConfig` in `client.rs` with `max_frame_size` and
  `max_message_size` raised (64 MiB each, say), so a large snapshot degrades to slow instead of no connection.
- **The hub logs the snapshot's size** when it sends one, so the next growth is visible in the journal.
- Tests: a hub with enough sessions and rows to pass 16 MiB under the old code still lets a client log in, and the
  snapshot's size stays under the cap. Lint and tests pass (`AGENTS.md`), then `workflow-land --check`.
- To measure the live hub you may use `claude-hub watch` (already paired as `~/.local/state/claude-hub/watch.json`;
  read-only) with a build from your branch that has the raised limit. Don't restart or reconfigure the user's hub,
  and never use the user's phones.

## Steps

1. `crates/claude-hub/src/client.rs`: `connect_one` upgrades with `client_async_with_config`, a
   `WebSocketConfig` with `max_frame_size` and `max_message_size` of 64 MiB. Check: builds; existing client tests pass.
2. Probe (not committed; a scratch example under `/tmp`-free `crates/claude-hub/examples/`, deleted after): log in
   with a copy of `watch.json`, save the snapshot's JSON, and break its size down (sessions live/ended, agents,
   rows per ring, row bytes, notifications). Check: figures written under Findings.
3. `crates/claude-hub/src/state.rs`: `snapshot_of` sends each conversation's newest rows only, within a byte
   budget for the whole snapshot's rows (taken newest first across every conversation, so each keeps a suffix;
   older rows stay reachable through `ClientMsg::History`). Exact budget picked from step 2's figures. Check: unit
   test with rows past 16 MiB: the serialized snapshot stays under the cap, each conversation keeps its newest rows.
4. `crates/claude-hub/src/server/clients.rs`: log the snapshot's size in bytes where it is sent (login and after
   a lag). Check: builds; seen in the integration test's output or by reading.
5. `crates/claude-hub/tests/serve.rs`: a hub fed more than 16 MiB of rows still lets a client log in and the
   snapshot is under the cap. Check: the test passes, and fails with step 3 reverted.
6. `docs/code.md`, lint, tests, `workflow-land --check`.

Who builds: I do, not a coder. The code is about 60 lines in three files plus two tests, the lead marked it urgent
(no client can connect until it is deployed), and a coder's worktree would start with a full first build.

## Findings

- **What the 17 MB was (20:52, estimated).** The hub had restarted at 20:47:49 (not by me) before I could measure,
  so the 17 MB snapshot was gone. A probe built from this branch (64 MiB client, logged in with `watch.json`,
  which rotated and saved its token at 20:52) got a 276,568-byte snapshot: 3 live sessions, 5 agents, 238 rows;
  rows are 1.1 kB on average (median 600 B, largest 8.8 kB), and rows are 96% of the bytes. The run before had
  been up since 12-13 16:39 (28 h). Its three sessions still live wrote 89 subagent transcripts in that time (claude
  11, media 28, inference 50). A subagent's ring is never dropped while its session lives, so 89 rings at up to
  200 rows of about 1 kB comes to about 18 MB, which matches the 17.2 MB. Ended sessions are removed after an hour
  and notifications are capped (32 per session, 32 reviews), so the growth is in live sessions' subagent rings.
- **The cap.** `State::snapshot_of` sends rows within `SNAPSHOT_ROW_BYTES` (2 MiB of JSON), taken newest first
  across every conversation of every session: rows at or before the cut-off time stay out, and each ring keeps a
  suffix, so a client pages back from its oldest row with no gap. The hub still holds every ring (200 rows each)
  for live events and its own use; only the snapshot is cut. A rough 2 MiB is about 1,900 rows at the measured mean.
- **What a user sees.** In the app, an idle conversation whose rows are all older than the cut-off shows its rows
  through the existing `History` paging (`claude-app/src/board.rs` `ask_older`) rather than from the snapshot.
  The TUI sends no `History` requests, so after a login on a busy hub it shows only the newest rows of old
  conversations until new ones arrive. With today's figures (276 kB) nothing is cut.
- **Client limit.** `client.rs` `connect_one` sets `max_frame_size` and `max_message_size` to 64 MiB
  (`MAX_MESSAGE`); the app and TUI get it through the library.
- **Log.** `send` in `server/clients.rs` prints `snapshot of N bytes` for each snapshot, at login and after a lag.
- **Tests.** `state::tests::a_snapshot_keeps_the_newest_rows_of_each_conversation_within_the_budget` (4 MB of rows
  in two interleaved conversations: under budget, each a newest suffix). `serve`
  `a_snapshot_stays_under_the_old_frame_limit_however_many_rows_the_hub_holds`: 18 MB of rows, a login with
  tungstenite's default limits (as old clients) gets a snapshot under 4 MiB; with the budget set to 2 TiB it fails
  on the frame limit, as the old code did.
- **Open.** Subagent rings of a live session are never freed, so the hub's memory still grows with a long session's
  subagents (18 MB here, harmless); a later item could drop a finished subagent's ring after some time.
