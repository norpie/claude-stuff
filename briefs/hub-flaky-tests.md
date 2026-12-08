# Brief: claude-hub's `tests/serve.rs` fails with `Connection reset by peer` under load

Role: worker. Branch: `worktree-hub-flaky-tests` from `main`. Files it may touch:
`crates/claude-hub/tests/serve.rs` and any helper it uses under `crates/claude-hub/tests/`,
`crates/claude-hub/src/server/clients.rs`, `crates/claude-hub/src/client.rs`, this brief. Anything else in the
hub (notably `protocol.rs`, `watch.rs`, `server/` beyond `clients.rs`) belongs to `briefs/notify2-s4-ask.md`;
message the lead before touching it.

## The symptom

The claude-hub nix package's test phase failed three times in a row during `app-done-agents` (12-06), each time
on a different `tests/serve.rs` test, each with `Connection reset by peer`:
`a_client_logging_in_gets_the_recent_commands_after_its_catch_up`, `a_lost_welcome_does_not_lock_the_client_out`,
`a_watching_device_gets_the_turn_notification_and_another_does_not`. Load was about 40. It passed on the fourth
try. A failing package build blocks the user's deploy, so it has to hold up under load.

## The evidence

- `briefs/done/app-done-agents.md` lines 114–120.
- The hub's TLS accept and WebSocket upgrade run under `HANDSHAKE_TIMEOUT` (10 s,
  `src/server/clients.rs:30`, used at 58 and 63); the client's connect in `src/client.rs` has `ATTEMPT_TIMEOUT`.
- Nix builds run the tests with the sandbox's parallelism; the dev shell runs them under nextest.

## What was ruled out, and how

- The branch's own change: none of the three tests touch what `app-done-agents` changed (queue project names).
  `main` built clean once, which is weak evidence.

## What a good answer looks like

The cause named with evidence (a reproduction under load: e.g. `stress-ng` or several parallel builds beside
`nix build .#claude-hub`, or the tests run with a CPU limit), then a fix that makes the tests or the hub
hold up, whichever is at fault. If the hub itself drops clients under load, that is the real bug and the fix
goes there. Checked by repeated runs under the same load: say how many runs and how many failed before and
after. Lint and tests pass, and `nix build .#claude-hub` passes under load.

## Steps

<The worker's spec, before any code.>

## Findings
