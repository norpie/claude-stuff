# Brief: `hub` stage 1, the mod and the hub's read side

Role: worker (large stage: spec by the worker, code by a chore). Branch: `worktree-hub-s1-read-side` from
`main`. Files it may touch: `crates/claude-hub/` (new), `plugins/hub/` (new), `.claude-plugin/marketplace.json`
(to list the mod), and in the root `Cargo.toml` only new entries under `[workspace.dependencies]`, plus
`Cargo.lock`. Not `flake.nix` (the `app` worker is changing it), not `docs/code.md`, `STATUS.md` or `plans/`
(the lead's: report the lines instead).

## The symptom

What has to exist at the end: stage 1 of `plans/hub.md`.

- A crate `crates/claude-hub` with a library (the protocol types, serde, which the phone app and later the TUI
  will share) and a binary `claude-hub` running the hub daemon on the local machine.
- A Claude Code mod in `plugins/hub/` that reports its session to the hub: machine, folder, repo, branch, the
  session's name, the tmux pane when there is one (`$TMUX_PANE`), agents as they appear and end, and every
  transcript row tagged with its agent. After a mod reload it announces itself again and the hub keeps the
  session (same session id).
- The hub keeps the live state (sessions, agent trees, recent rows) and a short event buffer, and serves it to
  clients over a WebSocket. Plain WebSocket on localhost is fine for this stage; TLS, pairing and tokens are
  stage 2, so keep the client-facing side easy to put behind them.
- A test client (a subcommand such as `claude-hub watch`, or an example) that connects and prints the state
  and the events live.

## The evidence

- The design: `investigations/APP_HUB.md`. The decisions: `plans/hub.md` (1, 7, 8, 12 bear on this stage).
- The probe, with log lines and figures: `briefs/done/hub-probe.md`. Its mod `plugins/hub-probe/` and stub
  hub `probes/hub/hub.py` show every mechanism this stage needs working on Claude Code 2.1.332: rows arrive
  live tagged with `agentId`; `$.http.fetch` (with `socketPath` for a Unix socket) is cut at 30 s for the whole
  body whatever `signal` or `timeoutMs` say, so any wait on the hub is a loop of fetches the hub answers within
  about 25 s; a reload kills in-flight fetches and runs `session.start` again; `$.agent.list()` forgets a
  finished agent after about 30 s, so the hub must keep finished agents itself.
- An existing mod for layout and the marketplace entry: `plugins/self-compact/`, `.claude-plugin/marketplace.json`.
- Crate conventions: `CLAUDE.md` (Rust rules) and the existing crates.

## What was ruled out, and how

- Permission holds: not wanted (decision 5); the hub never holds a tool call.
- Teams: not used (decision 12).

## What a good answer looks like

The stage's exit: two live Claude Code sessions, each running a subagent, show live in the test client
(sessions, agents, rows as they arrive), and reloading the mod in one of them (`/reload-plugins`) doesn't lose
it or its agents. Check it with real `claude` sessions as the probe did, then record what you ran and saw under
Findings. Unit tests cover the hub's state (sessions, agents, the buffer, re-announce after reload) without a
live session. The lint and tests pass. The mod reaching a hub that isn't running must not slow or break the
session: it gives up quietly and retries later.

This is a large stage. Write the spec into Steps below first (numbered steps, the files each may touch, the
check that ends each), commit it, then run one `chore` through the steps as `.claude/agents/worker.md`
describes, reviewing each before sending the next.

## Steps

## Findings
