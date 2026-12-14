# Brief: the hub's snapshot stays under the clients' frame limit (`polish` 44)

Role: worker. Branch: `worktree-polish-44` from `main`. Files it may touch: `crates/claude-hub/` (the snapshot in
`src/state.rs`, the client's connection in `src/client.rs`, the server's sending in `src/server/`, their tests),
`docs/code.md`, this brief. Not `crates/claude-app/ui/` or `crates/claude-tui/src/` (polish 43 is editing them),
unless a client needs a change it can't get through `crates/claude-hub/src/client.rs`; then message the lead first.

## Where it stands

Steps written 20:52; building them (worker on branch `worktree-agent-a2248c932dc91bc0f`).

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
