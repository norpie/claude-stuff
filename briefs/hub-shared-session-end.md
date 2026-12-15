# Brief: an end from one of two processes on one session id marks the session ended

Role: worker. Branch: `worktree-agent-aa59c43af5d5a4770` from `main`. Files it may touch:
`crates/claude-hub/src/state.rs`, this brief.

## Where it stands

11:18: step 1 built (86edce6) and reviewed; lint clean, 1471 of 1471 tests pass. Not landed. Open: naming
the process on each batch (a mod change), see Decision.

## The symptom

Two Claude Code processes ran on one session id in the inference repo (`da67c94c-c51a-4256-9478-09e767f22013`)
from 12-13 22:17 local, after one resumed the other's session. At 12-15 01:45:31 one process `/exit`ed; the hub
took its end and marked the session ended, so the board showed the still-running process under "Unseen or
away" while it kept sending rows.

## The evidence

- Hub log: hello f7f55696 -> end(resume) -> hello 67f12668 -> end(resume) -> hello da67c94c.
- `crates/claude-hub/src/state.rs`: only `State::hello` clears `info.ended`; `State::apply` and
  `touch_session` leave an ended session ended (`touch_session` reconnects only when `ended` is `None`).
- What identifies a process: `Hello.started_ms` (the mod's load time, `S.loadedMs` in
  `plugins/hub/hooks/register.ts`), stored as `Session.mod_started_ms` for the latest hello only. An
  `EventBatch` carries only `session_id`, `events`, `dropped`, `context`; `ModEvent::End` carries `reason` and
  `at_ms`; `/mod/poll` carries `session_id`. Every mod request is its own HTTP request (no lasting
  connection; the long poll is counted in `Session.polls` but the ending process's own poll may still be
  open at its end). So the hub can't tell which process an end or a batch came from.
- The mod (`register.ts`, `flush`): when `/mod/events` answers `known: false` for the current session id, it
  sends a hello and posts the batch again; for an earlier id (after a `/clear`) it drops the batch. A hello
  resends agents, tasks, slash commands, crons, open asks and running turns.
- On `session.end` the mod enqueues `end` as the last event of the ended id; the command results enqueued
  with it come before it.

## Decision

The fallback the lead named: a batch for an ended session that carries a row (`ModEvent::Row`) and no end is
answered `known: false` (`Err(Unknown)` from `State::apply`, which `mod_events` turns into `reply(false)`).
The process still on that id then says hello, which clears `ended`, marks it connected and resends its
state, and posts the batch again (rows are deduplicated by uuid). Answering unknown rather than clearing
`ended` inside `apply` gets the session's agents, tasks and slash commands back, which the end cleared.

Limits: a stray row the exiting process sends after its own end, in a later batch, would bring the session
back as connected until the 40 s disconnect; it would then show disconnected rather than ended. A real fix
needs the process named on each batch (`started_ms` on `EventBatch`), a mod change; left open.

## Steps

1. In `State::apply` (`crates/claude-hub/src/state.rs`), before `touch_session`: if `s.info.ended` is set and
   the batch has a `ModEvent::Row` and no `ModEvent::End`, return `Err(Unknown)` without changing anything.
   One short comment saying why (another process on the same id is still running; unknown makes its mod say
   hello). Add a test in the same file's tests: hello s1, rows, end (`exit`); a batch with a new row is
   `Err(Unknown)` and the session stays ended; a hello for s1 (as the other process, a different
   `started_ms`) then the same batch again is `Ok`, the session is connected, not ended, and has the new row.
   Also: a batch after the end with no row (e.g. only a `TurnEnd` or `Agent`) is still `Ok` and leaves it
   ended. Check: lint and `cargo nextest run --workspace` through `workflow-lock --build`, all pass.

Built by a `coder`, as the lead asked; it is one step with a test.

## Findings

- Step 1, 86edce6 (coder): `State::apply` returns `Err(Unknown)` for a batch with a row and no end on an ended
  session. Test `rows_for_an_ended_session_ask_for_a_hello`: rows after an end are refused and the session
  stays ended; a `TurnEnd`-only batch is taken and leaves it ended; after a second hello (other
  `started_ms`) the rows are taken and the session is connected, not ended, with both rows. Lint clean;
  nextest 1471 passed, 0 skipped.
