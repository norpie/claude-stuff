# Brief: `hub` stage 5, actions: prompt, abort, a note to a subagent

Role: worker. Branch: `worktree-hub-s5-actions` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`. Not `crates/claude-app/` (app stage 4 adds the buttons after this), not `nix/`, `docs/code.md`,
`STATUS.md` or `plans/`.

## The symptom

What has to exist at the end: stage 5 of `plans/hub.md`, decision 6 there. A client can, on a session:

- **send a prompt**: submitted as if typed, queued until the session is idle when a turn is running;
- **abort the turn** that is running (as Esc does);
- **send a note to a running subagent**, which it reads at its next step.

Commands reach the mod through its long-poll (`/mod/poll`'s reply already has a `commands` list reserved for
this). Each command has an id and a result the client sees (done, queued, refused with a reason such as the
session or agent being gone). Not ending a session. Additions only to the protocol, as before.

## The evidence

- The mod API: the types in `/tmp/claude-1000/bundled-skills/2.1.332/*/plugin-authoring/types/claude-code.d.ts`
  (stage 1 read them there; if the path moved, find the current copy), and the probe's notes on `$.prompt.submit`
  and `$.turn.abort` in `investigations/APP_HUB.md` and `briefs/done/hub-probe.md`. Find what the API offers for
  a message to a running subagent; if nothing fits, say so and propose the nearest thing rather than faking it.
- The hub and mod as they are: `crates/claude-hub/`, `plugins/hub/hooks/register.ts`, and the findings of
  stages 1–4 in `briefs/done/hub-s*.md`. Every `$.http.fetch` is cut at 30 s; a reload kills in-flight fetches.
- The user's sessions run in bypass-permissions mode.
- The hub may be running as a user service on this machine (`systemctl --user status claude-hub`) and the mod
  is enabled in every session: test on a temp socket and port as earlier stages did, and don't stop or
  restart the user's service.

## What was ruled out, and how

- Ending a session from a client: not wanted (decision 6).

## What a good answer looks like

The stage's exit: from the test client (`watch` commands on stdin, as for answers), on a live interactive
session in tmux: a prompt sent while idle runs; one sent mid-turn runs after the turn ends; abort stops a
running turn; a note reaches a running background subagent and it acts on it. Unit tests for the command
queue and results, `tests/serve.rs` round trips without a live session. Lint and tests pass. Findings has what
you ran and saw, the new protocol messages, and the lines for `docs/code.md`.

## Findings
