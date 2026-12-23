# Brief: the tests that fail under load (`flakes`)

Role: worker. Branch: `worktree-flakes` from `main`. Files it may touch: tests and test helpers in
`crates/claude-hub`, `crates/claude-app`, `crates/claude-tui`, `.config/nextest.toml`, and the login path in
`claude-hub` if a race there is real; `briefs/flakes.md`, log lines in `plans/flakes.md`. Another worker
(`commands`) changes the protocol, plugin and clients: stay out of those, and tell the lead before touching
`protocol.rs` or `state.rs`.

## Where it stands

Not started (03:40).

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

## Findings
