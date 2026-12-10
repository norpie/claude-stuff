# Brief: tests with wall-clock bounds fail when the machine is loaded

Role: worker. Branch: `worktree-timing-tests` from `main`. Files it may touch: the tests named below and
the test helpers they use, this brief.

## Where it stands

Done (12-10 01:06), not landed. All four reproduced under load, were fixed and passed 40 of 40 loaded runs each.

## The symptom

A full workspace `cargo nextest run` fails one timing-bound test now and then while another build or test run
is going in parallel; each passes when run alone. Seen on 12-09, each test once except the first:

- `claude-app::hubs an_unreachable_hub_is_marked_and_its_sessions_go_stale` (twice: polish item 28's run,
  `hub-exit-dialog`'s run; `plans/polish.md` 13:45).
- `claude-notify::ask answer_waits_for_a_reply`: `started.elapsed() < 3s` at
  `crates/claude-notify/tests/ask.rs:335` (dictation worker, 20:05, a coder's build running).
- `claude-notify::wait nothing_open_ends_at_once` (dictation coder).
- `claude-hub::serve stopping_the_hub_closes_open_client_connections` (`crates/claude-hub/tests/serve.rs:944`,
  dictation coder).

Log of one run: `/tmp/dict-spike/nextest1.log` (may be gone; reproduce under load instead).

## What a good answer looks like

Each test still checks what it's for, without a wall-clock bound that load can break: wait on the event
itself with a generous timeout, use paused tokio time where the code allows, or measure against a control
instead of a fixed 3 s. Checked by running the four tests 20 times each with the workspace build running in
parallel (`cargo build --workspace` from a clean `target` in another worktree, or `stress`-style CPU
load), with no failure, and the lint and full tests from `AGENTS.md`.

## Steps

1. `crates/claude-app/tests/hubs.rs`: `hub_config` gets the hub's default login timeout (10 s) instead of
   500 ms; `wait_for` waits up to 60 s; the stale-hub test waits for a retry to have failed (the status's
   `retry_in_s` changes) instead of sleeping 300 ms, and its checks on hub b print the view. Check: the test
   under load, then the whole file.
2. `crates/claude-notify/tests/ask.rs`, `answer_waits_for_a_reply`: the wait without a reply is bounded by
   the stub's count of reads (at most one per 50 ms poll of the 1 s wait, plus the first), which load can
   only lower; the reply is sent once the stub has seen the waiter poll, and the answer has to come before
   the wait asked for (120 s) is over. `crates/claude-notify/tests/wait.rs`, `nothing_open_ends_at_once`: the
   poll is 120 s and the bound is the poll, so it fails exactly when the waiter slept. Check: both under
   load, and each failing with the fault it is for put into the code.
3. `crates/claude-hub/tests/serve.rs`, `stopping_the_hub_closes_open_client_connections`: the stop is timed
   on tokio's paused clock, keeping the 1 s bound; the hub's login timeout is made longer than the test, so
   only the stop can close the silent connection. Check: as step 2.

Built by the worker: the edits are a few lines in four tests, and the work is mostly runs and finding causes.

## Findings

- 00:15, unmodified tests, the four side by side, 15 runs under 72 busy loops and 8 writers with `dsync`,
  on 24 threads already at load 30 from other sessions: `answer_waits` failed 7, the stale-hub test 4,
  `nothing_open` 2, `stopping_the_hub` 2 (1.70 and 1.79 s against 1 s). Three runs without the added load
  failed `answer_waits` once. CPU load alone does little; slow fsyncs (SQLite, the hub's `clients.json`) do
  it, so the load used from here is 72 busy loops and 5 writers of 192 MB files through the page cache.
- The stale-hub test has no elapsed bound that fails. Hub b, which never stops, shows as down: its hub
  closed the reconnect without a close frame. `hub_config` gives a client 500 ms to send its login (10 s in
  the real hub), and a loaded client takes longer. 00:27, side by side under the same load: 500 ms failed
  10 of 18, 10 s failed 0 of 18. (An earlier A/B at 00:24 is void: both binaries were the 500 ms build, since
  `cargo -p claude-app` alone builds under another hash than with the other packages.)
- Fixed in adef050 (app), e622c13 (notify) and 2f2d0a5 (hub), test code only.
- 00:46, each rewritten test against a fault put into the code and taken out again; all six were caught:
  `answer` waiting three times too long, `answer` sleeping the whole wait without looking for a reply, the
  Stop hook sleeping before its first check, a stop that doesn't tell the connections, a stop that leaves
  the connection without a login open (both read 2.0 s on the paused clock), and the down time moving with
  each retry. Two of them fail slowly, after 2 and 4 minutes: their bound is a 120 s wait.
- Loaded runs of the new tests, the four side by side, no failure:

  | Load | Load average at the end | Runs of each | Slowest: ask, stale hub, wait, stop |
  | --- | --- | --- | --- |
  | 72 busy loops, 5 writers (00:51) | 109 | 20 of 20 | 19, 28, 12, 12 s |
  | a clean `cargo build --workspace`, and the same load (00:58) | 317 | 20 of 20 | 42, 39, 21, 12 s |

  The stale-hub test as it was, beside the first set, failed 3 of 10.
- The load was still on in the second set by mistake, and ran until 01:00, when the lead had it stopped at load
  375: the script killed the process group of `load.sh`, but `timeout` gives each child a group of its
  own. Their 900 s limit was the only thing that would have ended them. Other sessions' tests ran slower or
  may have failed between 00:46 and 01:00 because of it.

- 01:06, without load of its own (load average 147 falling to 51): lint clean, `cargo nextest run --workspace`
  1163 of 1163 passed.

## Left open

- The short login timeout is also in `config` in `crates/claude-hub/tests/serve.rs` (300 ms), three configs
  in `crates/claude-tui/tests/common/mod.rs` (300 ms) and the start hub's config in
  `crates/claude-app/tests/hubs.rs` (500 ms). Tests that log in through them can fail under load the way the
  stale-hub test did. Only `silence_and_garbage_get_no_data_and_a_close` was seen to need it short.
- Read in the code, not seen in a run: if a client drops a login and tries again with the same pending token,
  and the hub handles the dropped one last, `Devices::auth` replaces the token the client just saved. Its
  next login would then be refused and it would have to pair again.
