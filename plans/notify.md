# Plan: `notify`, notifications to the phone (2026-11-30)

PLAN.md's `notify`: Claude Code sessions notify the user's phone and other devices, and can ask a question
there and get the answer back without stopping work.

## Where it starts

- `crates/claude-usage` exists and serves MCP over stdio with `rmcp`. This milestone adds the second crate.
- The phone is Android. The user doesn't always have Remote Control on, so the built-in push notification
  isn't enough, and it can't ask questions.
- Machines: jupiter (always on, hosts the server) and mars, both running Claude Code. Claude Code is 2.1.332.
- What Claude Code offers for getting a late answer into a session, from its docs on 2026-11-30:
  - Hooks can add text to the model's context (`additionalContext`) on PostToolUse, PostToolBatch,
    UserPromptSubmit, Stop and others. A Stop hook can block the end of a turn (`decision: "block"`), up to
    8 times in a row, and the count resets when Claude calls a tool. Not a preview feature.
  - Channels (`notifications/claude/channel` from an MCP server) reach the session as a message, waking an
    idle one in the docs' own example. Research preview: a custom server needs
    `claude --dangerously-load-development-channels server:<name>` on every launch.
  - MCP tasks run a tool call in the background, but are turned on by Anthropic per session kind, need
    protocol revision 2026-07-28, and a server negotiating that revision doesn't register as a channel.
  - An `async` hook with `asyncRewake` that exits 2 wakes an idle session. The docs don't say which events
    accept it.

## Decisions

1. **Transport (user, 2026-11-30).** ntfy, self-hosted on jupiter with NixOS's `services.ntfy-sh`. On Android
   it delivers without a Google or ntfy.sh relay.
2. **Reaching the server (user, 2026-11-30).** The phone subscribes through jupiter's tailnet name, with
   Tailscale as an always-on VPN on the phone. Tailscale takes the direct LAN path at home and the internet
   elsewhere, so one URL covers both. ntfy caches messages (12h by default), so a phone that is briefly
   unreachable gets them late rather than never.
3. **Crate name (user, 2026-11-30).** `claude-notify`, one binary: `hook` and `mcp` subcommands.
4. **Reachability.** Before sending, the binary reads the phone's peer in `tailscale status --json`
   (`Online`, `LastSeen`) and reports it. It can't tell whether the ntfy app is running; the app runs as a
   foreground service with battery optimisation off.
5. **Asking doesn't block (user, 2026-11-30).** `ask` sends the question and returns an id at once; Claude
   keeps working. The answer reaches the session when it arrives, or Claude can choose to wait for it.
6. **How the answer gets back (default).** Hooks, since they aren't a preview and need no launch flag:
   - PostToolUse and UserPromptSubmit inject any answers that arrived since the last injection, so a busy
     session sees an answer by its next tool call.
   - A Stop hook, when the session has unanswered questions not yet timed out, blocks the end of the turn
     with a reason naming them, so Claude decides whether to wait (`answer(id, wait)`) or stop; once Claude
     has already been held once for the same questions, it lets the turn end.
   - An idle session isn't woken; the answer is injected when the user next types. Stage 5 tries waking it.
   Channels stay out unless stage 5 shows hooks can't wake an idle session and the user accepts the launch
   flag (question for the user, below).
7. **Timeouts.** `ask` takes a timeout (default 30 minutes). On timeout or an unreachable phone, Claude gets
   that as the answer and goes on with the plan's default, as it does when the user is away.

## Design

- **ntfy messages.** Title, body, priority, tags and a click URL. The body names the host and project. One
  topic for notifications (`claude`); each question carries action buttons (`http` actions) that publish the
  chosen option to a per-question reply topic (`claude-reply-<id>`). The buttons carry a token whose user has
  write-only access to `claude-reply-*` (checked by hand at 15:07), so the token in the notification can't
  read anything or publish elsewhere. Options only to start; whether free text
  is possible from the ntfy app is checked in stage 3.
- **State.** Questions and answers live in SQLite under `$XDG_STATE_HOME/claude-notify/`: id, session, host,
  question, options, asked at, timeout, answer, answered at, injected at. The MCP server and the hooks are
  separate processes of the same binary and share it. The MCP server subscribes to the reply topics of its
  open questions and writes the answers there; a hook only reads and marks them injected.
- **Which session a question belongs to.** Hooks get `session_id`; the MCP server doesn't. Stage 3 settles
  how to link them: the Claude Code process both descend from (the MCP server's parent, the hook's nearest
  `claude` ancestor) is the first candidate.
- **MCP tools.** `notify(title, body, priority)`, `ask(question, options, timeout)`, `answer(id, wait)` (wait
  in seconds, capped), `reachable()`.
- **Hook mode.** `claude-notify hook` reads the hook JSON from stdin. On Notification it sends "waiting for
  you" with the message; on Stop it sends "turn finished" only when the turn ran longer than a threshold
  (default 2 minutes), so short exchanges at the keyboard don't ping the phone.

## Stages

1. **Crate, ntfy client and reachability** (done). `crates/claude-notify`: config (server URL, topic, token, the
   phone's tailnet name) from a TOML file; publish with the fields above; the Tailscale check;
   `claude-notify send` and `claude-notify reachable` for trying it by hand. Tests against a stub HTTP server
   and saved `tailscale status` JSON. Exit: a message from jupiter arrives on the phone, at home and away.
   - [x] Checked on the phone at home and away, and a button answer
2. **Hook mode and `notify`** (done). The Notification and Stop hooks, and the MCP server with `notify` and
   `reachable`. Exit: a permission prompt and a long turn each ping the phone; a session calls `notify` and
   gets the reachability back.
   - [x] Checked from real sessions on the phone's topic
3. **`ask` and answers** (done). Questions in SQLite, reply topics, `ask` and `answer`, the session link, and the
   PostToolUse, UserPromptSubmit and Stop injection of decision 6. Exit: in a real session, Claude asks,
   keeps working, and acts on an answer tapped on the phone at its next tool call; a timed-out and an
   unreachable question each come back as such.
   - [x] Checked with a tap on the phone
4. **Nix packaging and deploy** (done). Package and home-manager options here (hooks and MCP registration in the
   Claude Code settings, the config file); `services.ntfy-sh` on jupiter, listening only on the tailnet, with
   auth and the cache duration, in `~/repos/nix`. The user switches jupiter and mars and sets up the phone.
   Exit: the stage 3 check passes from mars against jupiter's server, using the nix build.
   - [x] Package, home-manager options, `claude-notify install`, question pruning
   - [x] ntfy behind nginx on jupiter (`:2587`, Tailscale cert) and the client options in `~/repos/nix`; secrets generated
   - [x] Deployed on jupiter, the phone subscribed to the new server
   - [x] Deployed on mars; a session there asked and got the tapped answer
5. **Waking an idle session** (done). Try an `asyncRewake` hook that waits for answers; if no event takes it, write
   up channels (launch flag, preview status) for the user to decide on. Exit: either an answer wakes an idle
   session, or the decision is with the user.
   - [x] An `asyncRewake` hook wakes an idle session (checked by hand)
   - [x] The waiter, installed by `claude-notify install`
   - [x] Checked live: an answer wakes an idle session

## Questions for the user

- Channels, if stage 5 needs them: is a launch flag on every session acceptable (an alias would hide it)?

## Log

- 14:35 Discussed with the user: ntfy on jupiter over Tailscale, an Android phone, reachability from
  Tailscale, asking without blocking. Checked Claude Code's docs for hooks, channels and MCP tasks (above);
  chose hooks for delivery (decision 6). Plan written.
- 14:42 User: start now, before the desktop app. Stage 1 to a worker (`briefs/m3-s1-ntfy-client.md`).
- 14:44 Stage 1 merged (`briefs/done/m3-s1-ntfy-client.md`): `claude-notify send` and `reachable`, 29 tests,
  a live run against a local ntfy 2.38.1 including action buttons. The phone's Tailscale host name is
  `Cepheus`, offline since 2026-11-20. The phone check waits on the phone's setup.
- 15:07 Stage 1's exit met with a temporary ntfy on `jupiter.tail9cc75d.ts.net:2586` (auth deny-all, a
  `phone` user): a test arrived on the phone on Wi-Fi and over mobile data (Tailscale direct from a public
  address), and a question with three `http` buttons came back as `stage 2` on its reply topic about 6 s after
  publishing. The phone is `cepheus`. The worker's local ntfy was still running after it reported stopping it,
  and its cache (in the shared session scratchpad) was what the phone first received; stopped by PID. User
  chose to go on to stage 2.
- 15:21 Stage 2 merged (`briefs/done/m3-s2-hooks-notify.md`): `claude-notify hook` (UserPromptSubmit,
  Notification, Stop) and `claude-notify mcp` (`notify`, `reachable`); 222 tests on `main`. Checked by the
  lead with `claude -p --settings/--mcp-config` on the `claude` topic: `notify` arrived, and a 10 s turn with
  `long_turn_secs = 5` sent `turn finished`. One run before that sent nothing and logged nothing; its settings
  had been edited with sed, likely broken, not confirmed. A skipped event (under the threshold, no start
  record) logs nothing, which made that slow to tell apart. For stage 3: Stop has to decide whether it
  blocks before sending `turn finished`.
- 15:21 Stage 3 to a worker (`briefs/m3-s3-ask-answer.md`).
- 15:47 Stage 3 merged (`briefs/done/m3-s3-ask-answer.md`), 252 tests on `main`. Changes from the plan: Stop
  continues the turn with `additionalContext` rather than `decision: "block"` (which shows the user a hook
  error); questions link to the session by `CLAUDE_CODE_SESSION_ID` and by the Claude Code process, since
  `/clear` gives the hooks a new session id while the MCP server keeps the old one. Checked by the lead on the
  phone: a `claude -p` session asked on topic `claude`, the user tapped `green`, and the session reported it
  after its first `sleep 20` without calling `answer`. Open: old questions are never pruned; ntfy has no
  free-text answers (its actions are `view`, `broadcast`, `http`, `copy`). Stage 4 registers PostToolUse (all
  tools), UserPromptSubmit, Notification and Stop on `claude-notify hook`.
- 15:51 User: secrets in `~/repos/nix` are plain files outside the store. Stage 4 split: this repo's part to a
  worker (`briefs/m3-s4-packaging.md`; pruning old questions goes with it); the lead writes the ntfy service
  in `~/repos/nix`, behind nginx on `:2587` with the Tailscale cert as `qbittorrent.nix` does. Claude Code's
  `settings.json` is a plain file, so hooks are registered by `claude-notify install`, not home-manager.
- 16:03 Stage 4, this repo's part merged (`briefs/done/m3-s4-packaging.md`): `packages.claude-notify`,
  `services.claude-notify` in `homeManagerModules.default`, `claude-notify install`/`uninstall`, pruning;
  267 tests on `main`. In `~/repos/nix`, uncommitted: `hosts/common/optional/services/ntfy.nix` (jupiter;
  ntfy on `[::1]:2586`, nginx on `:2587` with the Tailscale cert, tailnet only; users, access and tokens from
  `/ntfy-sh.env`, checked on a throwaway server: the reply token can't read or publish elsewhere, anonymous
  gets 403; systemd keeps the `$` of the bcrypt hashes) and `hosts/common/optional/claude-notify.nix`
  (jupiter and mars). Both hosts evaluate with `--override-input claude-stuff path:.`. Secrets generated:
  the env file and phone password in the session scratchpad, the tokens in `~/.config/claude-notify/` on
  jupiter. Deploy, by the user: push this repo; `nix flake update claude-stuff` and commit in `~/repos/nix`;
  install the env file as `/ntfy-sh.env` (root, 600); switch jupiter; copy the two token files to mars and
  switch it; `claude-notify install` on both; resubscribe the phone at `https://jupiter.tail9cc75d.ts.net:2587`.
  Then the lead stops the temporary server and runs the exit check from mars.
- 16:21 Jupiter deployed: `ntfy-sh` and nginx up, `:2587` checked with the token, the reply token (403 on
  `claude`), anonymous (403) and the phone's login (auth, poll, WebSocket over HTTP/1.1: 101). The app's
  "unexpected server response 400" was `http://` in its user entry: nginx answers plain HTTP on the TLS port
  with 400. `claude-notify install` run by the user (four hooks, MCP connected). Temporary server stopped; a
  test through `:2587` sent with the phone online. `flake.lock` in `~/repos/nix` still uncommitted.
- 16:22 User ran a normal mars session (first noted as jupiter by mistake) with the installed setup: `reachable` online, `ask` with three options, `answer` with a wait returned the tapped "Yes 👍".
- 16:23 Stage 4 done: that session was on mars, so the exit's path (a question from mars, answered on the
  phone, everything from nix) works. The session waited with `answer` rather than working on; the
  keep-working path is the same code, checked on jupiter in stage 3. The lead couldn't ssh to mars (host key
  not known), so mars rests on the user's transcript. `flake.lock` committed by the user (`cbc889b`).
  Stage 5 is left.
- 16:29 Stage 5 started. A throwaway Stop hook with `asyncRewake: true` (sleep 30 s, then exit 2) woke this
  idle session at 16:28 with its stderr as a system reminder, so channels aren't needed. The real waiter to a
  worker (`briefs/done/m3-s5-rewake.md`).
- 16:39 Stage 5's waiter merged (`briefs/done/m3-s5-rewake.md`): `claude-notify hook --wait`, a fifth hook
  entry (Stop, `asyncRewake`, timeout 12 h 10 min), the newest waiter per Claude Code process taking over.
  279 tests on main. Left: the live check in a real idle session, and `install` again on each machine.
- 16:40 Stage 5 done. Live check on jupiter with the waiter from `target/debug` as a temporary fifth Stop hook:
  `ask`, turn ended, the user tapped "Woke it 🔔", and the idle session woke with the answer under the
  `rewakeMessage` prefix ("answer from the phone" in the terminal). Temporary hook removed. Left for the
  user: the new build through `~/repos/nix`, then `claude-notify install` on each machine.
