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
   to a running subagent. Not ending a session (until 12-04: `plans/polish.md` decision 3 adds it).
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

12. **No teams (user, 2026-12-03).** Agent teams aren't used; subagents show under their session through its
    own mod. Grouping teammates comes back if teams come into use.
13. **Order (user, 2026-12-03).** The first version the user would use: the board, live transcripts and
    questions. Then prompts, abort and notes; then starting sessions; then usage.
14. **Trust dialog (user, 2026-12-03).** A session the hub starts under one of its roots has Claude's "trust
    this folder?" dialog accepted by the hub; the roots are already the folders the user chose to start
    sessions in.

## Stages

Proposed by the lead, 2026-12-03; each ends with the lint and tests, and the `app` stage that uses it follows.

1. **Mod and hub, read side.** A `claude-hub` crate (the daemon, and a library with the protocol types the app
   shares) and the mod in `plugins/hub/`. The mod reports its session (machine, folder, repo, branch, name, tmux
   pane), agents as they appear and every row, tagged; it re-announces after a reload. The hub keeps the live
   state and a short buffer. A test client prints it. Exit: two sessions with a subagent each show live in the
   test client, and a mod reload doesn't lose them.
2. **Clients: TLS, pairing, tokens.** The WebSocket on TLS with the hub's own certificate, `claude-hub pair`
   with the QR code, refresh tokens replaced on connect, `claude-hub clients` to list and revoke, catch-up from
   the buffer on reconnect. Exit: the test client pairs from the QR's payload, reconnects with a fresh token
   each time, and fails once revoked.
3. **Questions.** `AskUserQuestion` raced between the terminal and the hub, with no time limit; the open
   questions as a list any client can answer; a late answer dropped as stale. Exit: a question answered from the
   test client reaches the model, and one answered in the terminal leaves the list.
4. **Packaging.** The nix package and a home-manager module (a user service, the mod enabled), deployed on mars
   and jupiter. Exit: both machines run it from the nix build.
5. **Actions.** Prompt, abort and a note to a subagent, sent down the mod's long-poll loop. Exit: each works
   from the test client on a live session.
6. **History.** Older transcript pages on demand.
7. **Starting sessions.** Roots in the config, folder browsing and creation, `claude` started in the hub's own
   tmux session with a chosen model and agent.
8. **Usage.** The local `claude-usage` daemon's figures forwarded to clients.

## Left open

- A hub restart loses rows the mod sent live but never filed, and agents `agent.list` has dropped; pages from
  the session file cover the rest (stage 6). Parked.
- A new agent's first row can show as `unknown` for up to 2 s (no `agent.spawn` hook yet). Parked.
- Abort leaves a running Bash going in the background; the mod API has no call to stop it. Parked.
- After a mod reload mid-turn, an abort is refused `not_busy` until the next turn starts. Parked.
- Starts live in the hub's memory (the last 64). Parked.
- The trust check reads claude 2.1.332's wording and cursor; a new wording falls back without pressing Enter.
  Watch on claude updates.
- Notifications through the hub instead of `claude-notify`: a milestone of its own (PLAN.md).

## Log

- 2026-12-03 Decisions 1–13 taken with the user after the probe (`briefs/done/hub-probe.md`).
- 2026-12-03 17:35 Stage 1 started (`briefs/done/hub-s1-read-side.md`), as a large stage.
- 2026-12-03 18:06 Stage 1 done (`briefs/done/hub-s1-read-side.md`): `claude-hub serve` (mods over HTTP on `$XDG_RUNTIME_DIR/claude-hub/mod.sock`, clients on `ws://127.0.0.1:47810/ws`) and `claude-hub watch`; the mod in `plugins/hub/` queues events and sends them from timers, backing off 2–60 s with no hub. Live: two sessions with a background subagent each showed live; a mod reload kept the session and its agents; finished agents stayed; with no hub the session ran normally and re-announced within 14 s once it started; `-p` runs took the same time with or without the mod. `/reload-plugins` doesn't reload an unchanged mod. Open: a hub restart loses earlier rows and agents `agent.list` has dropped (stage 6, or re-send on re-announce); a new agent shows as `unknown` for up to 2 s; catch-up on reconnect exists in `State` but isn't wired (stage 2).
- 2026-12-03 18:10 Stage 2 started (`briefs/done/hub-s2-clients.md`), as a large stage.
- 2026-12-03 18:39 Stage 2 done (`briefs/done/hub-s2-clients.md`): clients only over TLS on `0.0.0.0:47810` with the hub's own certificate pinned by fingerprint; `claude-hub pair` (QR and `claude-hub://pair?v=1&id=&m=&fp=&c=&a=...`, codes single-use, 5 min), tokens rotated on each connect with a pending one so a lost reply never locks out, `claude-hub clients` list and revoke; resume from the last event number or a snapshot; the client in `claude_hub::client`, which builds for Android without the `server` feature. Live on jupiter: addresses detected LAN, Tailscale name, Tailscale IP; three drops resumed with new tokens; restart kept cert and token; fallback to the second address; wrong fingerprint, spent code and revoked token refused; the QR decodes to the payload. Open: nothing yet from another machine (firewall port 47810, stage 4); the QR is drawn for a dark terminal; a lost pairing reply leaves a device with no client (revoke and pair again).
- 2026-12-03 18:40 Stage 3 started (`briefs/done/hub-s3-questions.md`).
- 2026-12-03 19:04 Stage 3 done (`briefs/done/hub-s3-questions.md`): the mod races `AskUserQuestion`'s dialog against `/mod/ask`; the hub lists open questions to every client (`QuestionOpened`, `QuestionClosed`, `SessionState.questions`) and takes `ClientMsg::Answer`, refusing late ones as `stale`. Live: answered from `watch` after 57 s and the model acted on it; a terminal answer closed it and a late client answer was refused; Esc cleared it at once; free text reached the model; one question stayed open 146 s with no limit hit; a mod reload waits for the open hook. Open: not tried live with a subagent's question or two sessions at once; Esc reports `gone` then `aborted` (clients take the last); a client answer accepted in the moment the terminal won is corrected by a second `QuestionClosed`.
- 2026-12-03 19:10 Stage 4 started (`briefs/done/hub-s4-packaging.md`), with fresh addresses on login and a client keepalive added.
- 2026-12-03 19:26 Stage 4 built (`briefs/done/hub-s4-packaging.md`): `packages.claude-hub` (113 hub tests run in the nix build), `services.claude-hub` (user service, options `listen`, `addresses`, `machine`), the mod's `plugin.json`. Also: `Welcome.addresses`, the client saves the hub's current list on login; keepalive ping after 10 s of silence, dropped after 15 s more; `Handle::stop` closes clients. Run from the nix build under the user manager on jupiter: served both sides, a stale saved list was replaced on login, a frozen hub was dropped after ~25 s and reconnected on resume. The exit (both machines on the nix build) waits on the `~/repos/nix` lines, a push, and the switch.
- 2026-12-03 19:50 Stage 5 started (`briefs/done/hub-s5-actions.md`).
- 2026-12-03 20:14 Stage 5 done (`briefs/done/hub-s5-actions.md`): `ClientMsg::Command` (prompt, abort, note to a subagent, idempotent by the client's id) through the mod's poll, `ServerMsg::Command` with status pending, delivered, queued, done, refused or lost to every client. Live: a prompt while idle ran at once; one mid-turn showed `queued` 67 s, then ran; abort ended the turn at once but the running Bash went on in the background (no API to stop it; Esc kills it); a note reached a running subagent, which acted on one that fit its task and declined one that didn't; refusals `agent_gone`, `not_busy`. `$.prompt.submit` resolves when its turn starts, not when queued (2.1.332). Commands aren't in the numbered event log: the app needs a `ServerMsg::Command` arm. Open: abort leaves the tool running; after a mid-turn mod reload, abort is refused until the next turn and the old copy's queued prompts show `lost`.
- 2026-12-03 20:14 Stage 6 started (`briefs/done/hub-s6-history.md`).
- 2026-12-03 20:54 Stage 6 done (`briefs/done/hub-s6-history.md`): `ClientMsg::History` (session, agent, before a row, limit ≤ 500) answered by `ServerMsg::History(HistoryPage)` from the transcript files, the rows as the mod would send them. Live: pages reached the first row of a main and a subagent conversation; every live row that is in a file matched (41 of 44; queue rows and one interrupt note are never written); an ended session paged after a hub restart; a 126 MB transcript (10557 rows) paged end to start in 106 pages, median 2 ms, max 85 ms. Two conversion mistakes found and fixed (local command notices, typed `/compact`). Not built: the mod fallback, since only `-p` sessions can lack a transcript and they don't poll the hub. Open: a client whose oldest row isn't in the file gets `unknown_row` and asks with the next; `/compact` adds rows to pages that never arrived live, so clients merge by uuid.
- 2026-12-03 20:54 Stage 7 started (`briefs/done/hub-s7-start.md`).
- 2026-12-03 21:28 Stage 7 done (`briefs/done/hub-s7-start.md`): `Roots`, `Folder`, `CreateFolder`, `Start` from clients; `StartInfo` (starting, launched, ready, failed) to every client; the hub picks the session id (`--session-id`). Live: listing with branches and agents, symlink, `..` and unconfigured roots refused, a created folder, a start with a project agent that answered in character, a prompt to the new session ran. Under systemd: `tmux` and `claude` resolve; stopping the service killed its sessions (tmux makes panes `PartOf` the server's unit), fixed by a scope for the tmux server; an empty `TERM` broke the user's tmux.conf, fixed. Open: started sessions run in the default permission mode unless `claudeArgs` says otherwise; a git repo never opened by hand shows the trust dialog (reported as `untrusted`); plugin and built-in agents not listed; starts aren't kept across a hub restart; not tried on the user's own tmux server.
- 2026-12-03 21:30 Decision 14 (auto-trust under roots) taken with the user; stage 8 started with it (`briefs/done/hub-s8-usage.md`).
- 2026-12-03 21:49 Stage 8 done (`briefs/done/hub-s8-usage.md`): `ServerMsg::Usage(UsageInfo)` carries `claude_usage::view::load`'s JSON (the desktop window's payload, ~110 KB with 4 weeks) after login, on each change of `state.json` (under a second) and on `ClientMsg::Usage`; `no_daemon` when it's missing. Auto-trust (decision 14) by keys in the hub's own pane: Down, look again, Enter only with the cursor on Yes (Enter alone would pick 'No, exit'); a fresh repo went launched, trusted, ready in 3 s. `StartInfo.trusted` added. Open: the trust check depends on 2.1.332's wording and `❯` cursor (a change fails safe); usage messages go to every client at most every 5 min.
- 2026-12-03 23:50 Closed: the user uses the app against the real hubs and prefers it to Remote Control.
