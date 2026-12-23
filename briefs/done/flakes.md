# Brief: the tests that fail under load (`flakes`)

Role: worker. Branch: `worktree-flakes` from `main`. Files it may touch: tests and test helpers in
`crates/claude-hub`, `crates/claude-app`, `crates/claude-tui`, `.config/nextest.toml`, and the login path in
`claude-hub` if a race there is real; `briefs/flakes.md`, log lines in `plans/flakes.md`. Another worker
(`commands`) changes the protocol, plugin and clients: stay out of those, and tell the lead before touching
`protocol.rs` or `state.rs`.

## Where it stands

All steps built (04:21); `workflow-land --check` is what's left. Every fault has a cause and a fix. The two that
failed once each (`hubs`, `keys`) did not fail again in my loaded runs; their causes come from the original logs.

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

Load is `workflow-lock --load` around busy loops and `dd conv=fdatasync` writers, 24 threads.

- **`hubs a_hub_restart_...`: a fault in the hub, in two parts.** The original log
  (`~/.local/state/workflow-land/claude-0e01cf3f/logs/20261213-155059-worktree-parity-images-7edcf25ef.log`, line
  1752 on) shows the second hub starting before the first one's `client gone`. `Handle::stop` gives connections 2 s;
  on a slow disk one was still writing `clients.json` after that. Both hubs write through the same temp file, so the
  new hub's rename found it gone.
  - `stop` now waits for a write under way and bars later ones.
  - The failed save was answered `server_error`, which a client takes as final, and the hub dropped the device from
    its list. **This one is real outside tests**: one failed write at login (a full disk) lost a paired device until
    it was paired again. The hub now puts the list back and closes the connection, and the client retries.
- **The dropped-login race is real outside tests**, though never seen: a phone that reconnects while a login is on its
  way gives the hub two logins with one token. If the hub handles the abandoned one last, it replaces the token the
  client just saved, and the next login is refused for good. The hub now numbers connections as it accepts them and
  closes a login that is older than the device's last one, changing nothing.
- The three hub tests for these fail with their fault put back, and pass with the fix.
- **`keys s_from_the_list_pane...`: the 300 ms login timeout.** The hub drops a client that is slow to send its login
  without a TLS close, which is the error in the 12-22 log. With the timeout at 1 ms, 5 of the 14 `keys` tests fail with
  that same error. All the test hubs now use the hub's own 10 s; only the test of a silent connection sets 300 ms.
- **The paging tests: the time was `git`, not paging.** 72 loops and 5 writers, 4 copies of each side by side:
  building the repo took 40 to 42 s of 47 to 53 s (130 commits) and 66 to 67 s of 71 to 72 s (200 commits), at two
  processes per commit. One `git fast-import` builds it now. Under a heavier load (120 loops, 10 writers, 42 tests
  at once) 6 of 6 of each passed, in 14 to 24 s and 9 to 12 s. The checks are unchanged.
- **`look a_long_transcript...`** (added by the lead, failed 04:09 at load 186, 390 ms against 100 ms): it timed a wheel
  tick by the clock. It now reads the drawing thread's processor time, with the same 100 ms bound: 26 ms quiet and
  48 to 50 ms in 6 of 6 loaded runs.
- Old and new side by side: `hubs` old 22 of 22 and new 22 of 22, `keys` old 22 of 22 and new 6 of 6. So these runs say
  nothing about the two fixes; the logs and the tests above do.
- `.config/nextest.toml`: the two-minute limit on a hung test covers the hub and app tests too. The first version of my
  pipe test hung and held a build slot for 19 minutes.

## Left open

- A slow write of `clients.json` runs on one of the hub's runtime threads, and while it is held the hub's timers can stall
  (seen in the hung pipe test). Moving the writes off those threads is a change of its own.
- `queue.json` and `watches.json` go through a shared temp file too, and `stop` does not guard them. Only a mod request still
  running after the stop could collide; not seen.
- `look the_place_stays_whole_with_the_box_focused` took 40 s in a plain run of the three crates. It is the slowest
  test now and could reach the 120 s limit under load; not looked into.
