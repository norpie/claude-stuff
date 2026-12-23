# Brief: the tests that fail under load (`flakes`)

Role: worker. Branch: `worktree-flakes` from `main`. Files it may touch: tests and test helpers in
`crates/claude-hub`, `crates/claude-app`, `crates/claude-tui`, `.config/nextest.toml`, and the login path in
`claude-hub` if a race there is real; `briefs/flakes.md`, log lines in `plans/flakes.md`. Another worker
(`commands`) changes the protocol, plugin and clients: stay out of those, and tell the lead before touching
`protocol.rs` or `state.rs`.

## Where it stands

In progress. The causes are read from the code and being reproduced under load; see Findings.

## What has to exist

Read `plans/flakes.md`, `briefs/done/timing-tests.md`, and the `parity.md` log entry at 16:03.

The faults: `claude-app::hubs a_hub_restart_neither_reposts_nor_cancels_a_standing_review` (failed once under
load); the 300-500 ms login timeouts in the other test hubs; the dropped-login race that may force a client to
pair again (is it real outside tests?); two `claude-tui::git` paging tests that take about a minute and time
out at 120 s under load; and `claude-tui::keys s_from_the_list_pane_reaches_the_stop_check` (12-22, "peer
closed connection without sending TLS close_notify" at load 47). Load them on purpose only through
`workflow-lock --load`.

Each fault ends fixed (with the reason it failed) or explained and parked. A test made slower to pass is not a
fix unless the time was the bug.

## Steps

1. **Login timeouts in test hubs.** `crates/claude-tui/tests/common/mod.rs`, `crates/claude-app/tests/hubs.rs`,
   `crates/claude-hub/tests/serve.rs`: the hub's own `DEFAULT_FIRST_MESSAGE_TIMEOUT`; only
   `silence_and_garbage_get_no_data_and_a_close` sets a short one. Check: `keys s_from_the_list_pane...` old
   against new under load.
2. **The restarted hub.** `crates/claude-hub/src/server/{mod,devices,clients}.rs`: once `Handle::stop` returns,
   the stopped hub writes `clients.json` no more. Check: a test that holds a connection's end past the stop's wait.
3. **Logins that lose a paired device.** `crates/claude-hub/src/server/{devices,clients}.rs`: a login the client
   gave up on, handled after its retry, must not replace the token the retry got; a login whose save fails must
   not remove the device. Check: a test of each that fails on the old code.
4. **Paging tests.** `crates/claude-tui/tests/git.rs`: per phase timing under load, then fix what costs the time.
   Check: both tests under the same load, before and after.
5. Lint, the full tests, `workflow-land --check`.

Built by the worker: each is a few lines, and the work is mostly runs and finding causes.

## Findings
