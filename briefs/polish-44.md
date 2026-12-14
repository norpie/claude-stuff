# Brief: the hub's snapshot stays under the clients' frame limit (`polish` 44)

Role: worker. Branch: `worktree-polish-44` from `main`. Files it may touch: `crates/claude-hub/` (the snapshot in
`src/state.rs`, the client's connection in `src/client.rs`, the server's sending in `src/server/`, their tests),
`docs/code.md`, this brief. Not `crates/claude-app/ui/` or `crates/claude-tui/src/` (polish 43 is editing them),
unless a client needs a change it can't get through `crates/claude-hub/src/client.rs`; then message the lead first.

## Where it stands

Not started.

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

<Written by the worker before any code.>

## Findings
