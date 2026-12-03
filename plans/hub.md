# Plan: `hub`, session hub on each machine (2026-12-03)

PLAN.md's `hub`: a Rust service on each machine that runs Claude Code, and a thin mod in every session reporting
to it, with a protocol of the repo's own for the app now and the TUI later.

## Where it starts

- The design and the probe's answers are in `investigations/APP_HUB.md`; the probe's logs and figures in
  `briefs/done/hub-probe.md`. The probe mod (`plugins/hub-probe/`) and stub hub (`probes/hub/`) are throwaway
  but show every mechanism the hub needs working on Claude Code 2.1.332.
- From the probe: every `$.http.fetch` gets 30 s, so every wait on the hub is a loop of fetches the hub answers
  within about 25 s; a mod reload drops its fetches and runs `session.start` again; `$.agent.list()` forgets a
  finished agent after about 30 s; a `tool.call` hook can answer `AskUserQuestion`, raced against the dialog.
- `claude-notify` sends questions to the phone through ntfy and stays in place for now.

## Decisions

1. **One hub per machine (user, 2026-12-03).** mars and jupiter each run their own; the mods on a machine report
   to its hub over localhost or a Unix socket. Clients connect to every hub.
2. **Addresses (user, 2026-12-03).** A hub is reachable under several addresses (LAN IP, Tailscale name or IP).
   The client tries them in the user's order and uses the first that answers. Lead's default for how: start the
   first, and start each next one if the earlier hasn't connected within about 300 ms, keeping the earliest in
   the list that succeeds.
3. **Transport (user, 2026-12-03).** WebSocket over TLS with a self-signed certificate the hub makes; the
   pairing QR carries its fingerprint and the client trusts only that certificate. Encrypted on every route,
   LAN included.
4. **Pairing and credentials (user, 2026-12-03).** A small CLI on the hub registers a client (the app first,
   later the TUI) and shows a QR code with the addresses, the certificate fingerprint and a one-time pairing
   code. Pairing gives a per-device refresh token, replaced on each connect; the CLI lists clients and revokes
   one.
5. **Questions only, never permissions (user, 2026-12-03).** The user's sessions run in bypass-permissions mode.
   The hub answers `AskUserQuestion` (raced against the terminal dialog, first answer wins, no time limit), and
   never holds a tool call. Plan mode isn't used.
6. **Actions on a session (user, 2026-12-03).** Send a prompt (queued until idle), abort the turn, send a note
   to a running subagent. Not ending a session.
7. **History (user, 2026-12-03).** The hub keeps a short event buffer so a reconnecting client catches up, and
   reads older transcript pages on demand from the session (the mod's transcript read) or its files. No full
   copy of every transcript.
8. **Sessions (user, 2026-12-03).** Every session whose mod reports appears, started by hand or by the hub; the
   hub records its tmux pane when it has one. Sessions the hub starts go into a tmux session of the hub's own.
   Each is identified by machine, repo or folder, branch, and the session's own name.
9. **Starting sessions (user, 2026-12-03).** The hub's config names roots (such as `~/repos`). A client browses
   folders under them, can create a new folder there for a new project, and picks the model and agent before
   the hub starts `claude` in a new tmux pane.
10. **Usage (user, 2026-12-03).** The hub reads the local `claude-usage` daemon when it runs and forwards its
    figures over the same connection.
11. **Notifications (user, 2026-12-03).** `claude-notify` stays for now; tapping its notification opens the app
    at that question. The hub takes notifications over later, as a milestone of its own.

## Stages

Not planned yet.

## Left open

## Log

- 2026-12-03 Decisions 1–11 taken with the user after the probe (`briefs/done/hub-probe.md`).
