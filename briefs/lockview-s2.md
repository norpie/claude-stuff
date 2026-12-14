# Brief: the hub sends the locks and landings (`lockview` stage 2)

Role: worker. Branch: `worktree-lockview-s2` from `main`. Files it may touch: `crates/claude-hub/` (a new
`src/server/locks.rs`, `protocol.rs`, `server/mod.rs` and its config, tests), `docs/code.md`'s hub entry, this brief.
Not the clients: stages 3 and 4 add their arms after this lands; if a client fails to compile on a new enum
variant, add the minimal no-op arm there and say so.

## Where it stands

Not started.

## The symptom

What has to exist: the hub reads `workflow-lock`'s and `workflow-land`'s records on its machine and sends them to
every client. Read `plans/lockview.md` (Where it starts, Decisions, Design) and `briefs/lockview-s1.md`'s "The format"
first: stage 1 writes the new records at the same time as you build this, so test with records your tests write
into a temp directory.

## The evidence

- `crates/claude-hub/src/server/usage.rs`: a directory watched with `notify`, debounced, sent as `ServerMsg::Usage`.
  Follow its shape.
- `workflow/tools/checkin.sh` around line 67 and `show_holders` in `workflow/tools/lock.sh`: how a record is read and
  how a stale one is recognised (the pid's start ticks from `/proc/<pid>/stat` don't match line 2).
- Today's records have 6 lines; holders get a 7th from stage 1. Accept both (a missing 7th: use line 5).

## What a good answer looks like

- `ServerMsg::Locks` with: the machine; per resource (`machine`, each `need-<name>`) its holders (with the mode for
  the machine: build, quiet or load, from the command line's options) and its waiters sorted by when they started
  waiting; landings with repo, branch, step and start. Each entry has repo, session, command, pid and since, and a
  session id where the hub can match the record's session to one of its own. Holders of gates aren't shown as
  holders: a gate holder is a waiter for the lock behind it (with stage 1 it also has a `.waiter` file; don't list
  it twice).
- Sent after the login (with the snapshot or like `Usage`, your call, written in Findings) and to every client within
  a second of a change; nothing sent when nothing changed. Records with a dead or reused pid dropped. A missing
  directory is not an error.
- Tests on a test hub with a temp directory: a holder appears, a waiter appears and then becomes the holder, a stale
  record is dropped, a landing changes step, a session link. Lint and tests pass (`AGENTS.md`'s commands).
- The protocol stays readable by older clients (check how `Usage` was added; unknown messages must not break the
  app or TUI).

## Steps

<Written by the worker before any code.>

## Findings
