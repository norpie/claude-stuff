# Brief: probe the mod API for the session hub, with a mod and a stub hub that logs

Role: worker. Branch: `worktree-hub-probe` from `main`. Files it may touch: `plugins/hub-probe/` (new),
`probes/hub/` (new), this brief. Nothing in `crates/`, and not `investigations/APP_HUB.md` (the lead folds the
answers in).

## The symptom

`investigations/APP_HUB.md` designs a hub: a mod in each interactive Claude Code session reports to one service,
and a phone app talks to the service. All of it comes from the mod API's type declarations; nothing has been run.
Before the hub is designed further, four questions need answers from a live session (Claude Code 2.1.332, the
installed version):

1. Do a subagent's rows arrive at the `session.append` hook live (while the subagent runs, not when it reports),
   tagged with the right `agentId`? Compare against `$.agent.list()` and the turn events' tags.
2. How long does a long-poll `$.http.fetch` stay open when the hub doesn't answer? Find what cuts it (a timeout in
   the fetch, the mod runtime, a reload) and whether an `AbortSignal` or a timeout option changes it. Try both TCP
   on localhost and a Unix socket via `socketPath`.
3. Can a `tool.check` hook wait a minute or more (try 60 s and 5 min) on a `$.http.fetch` to the hub before
   answering, without the session misbehaving? Check: the 10-second hook budget really excludes the wait, the
   terminal stays usable, Esc during the wait does something sane, a subagent's tool call can be held the same
   way, and a hub that is down gives `ask` quickly.
4. Can a `tool.call` hook (or anything else in the API) answer `AskUserQuestion` in the person's place, so the
   answer reaches the model without the terminal dialog?

Also note anything that changes the design in `APP_HUB.md`: a limit not listed there, a capability that makes
the long-poll or helper-process choice obvious, a hook that behaves differently from its declaration.

At the end there must be: the mod in `plugins/hub-probe/` and the stub hub in `probes/hub/` (a small script that
logs every request as a JSON line and can hold or answer requests; Python or Node, outside the cargo
workspace), a `probes/hub/README.md` saying how to run it again, and the answers in Findings below.

## The evidence

- Design and the API summary: `investigations/APP_HUB.md`.
- A working mod to copy the layout from: `plugins/self-compact/` (`hooks/hooks.json` names `register.ts`,
  `.claude-plugin/`), published through the `claude-stuff` marketplace (`.claude-plugin/marketplace.json` at the
  repo root) and enabled in `claude-config/settings.json`.
- The API reference for this build: `/tmp/claude-<uid>/bundled-skills/2.1.332/.../plugin-authoring/`
  (`types/claude-code.d.ts`, `reference.md`, `examples/`). Note `"plugin-authoring": "off"` in
  `claude-config/settings.json`; the files may still be on disk.

## What was ruled out, and how

Nothing yet.

## How to run it

- Test sessions run in a tmux session of your own (`tmux new-session -d -s hub-probe`), driven with
  `tmux send-keys` and read with `tmux capture-pane`. Don't touch the user's other tmux sessions or panes.
- Load the probe mod only into the test sessions (a per-session plugin dir or a project-level setting in a
  scratch folder), not into `~/.claude/settings.json` or `claude-config/`: the user's live sessions must not
  pick it up.
- Keep test prompts small and use a cheap model for them (`--model haiku` or `/model`), since they spend the
  user's plan. The subagent test needs one real subagent turn; a few is enough.
- Stop every test session, the tmux session and the stub hub before the final report.

## What a good answer looks like

Each of the four questions answered yes, no or "partly, because ...", with the log lines (from the stub hub's
JSON log, kept under `probes/hub/logs/` or quoted) that show it, and the figures (how long a fetch stayed open,
how long a hook waited). Where an answer is no, say what the hub design would do instead.

## Findings


Worker log, 2026-12-03, Claude Code 2.1.332, test sessions on `--model haiku` in tmux session `hub-probe`, each
started in `/tmp/hub-probe/scratch` with `--plugin-dir plugins/hub-probe`, `--settings
'{"remoteControlAtStartup":false}'` and a no-op `claude-notify` first on `PATH` (so the user's settings hooks
send nothing to the phone). Hub logs: `probes/hub/logs/`; `probes/hub/timeline.py <log>` prints them as a
timeline.

- 16:33 Setup notes. The user's settings start a session in bypass-permissions mode (the footer says so), so
  `tool.check`'s core verdict was `allow` in run 1. The engine writes `.claude-plugin/types/` into the mod's
  folder at load (with its own `.gitignore`). `AbortSignal.timeout` is declared in the types but is not a
  function in the hooks environment (`hooks worker: a promise a plugin did not await rejected:
  AbortSignal.timeout is not a function`, `/tmp/hub-probe/debug-s1.log`).

### Q1: a subagent's rows at `session.append`, live and tagged — yes

Run 1, log `probes/hub/logs/hub-20261203-163247.jsonl`, 16:33:56 to 16:34:40. One background general-purpose
subagent ran `echo probe-sub`, `sleep 5` and a Read. Every row of its conversation reached `session.append` as it
was stored, tagged `agentId: a259503a6dff9ec31`, the same id `$.agent.list()` gave it and the same tag on its
`turn.start`, `turn.complete`, `tool.call`, `tool.check` and `agent.report`:

```
16:33:59.352 turn.start      a259503a6dff9ec31  "Do these steps in order ..."
16:33:59.359 session.append  a259503a6dff9ec31  user (prompt)
16:34:00.120 agent.list      [a259503a6dff9ec31 running general-purpose parentId=null]
16:34:00.716 session.append  a259503a6dff9ec31  assistant tool_use Bash   (main turn had already ended at 16:34:00.687)
16:34:00.935 check-start     a259503a6dff9ec31  Bash "sleep 5"
16:34:05.953 session.append  a259503a6dff9ec31  user tool_result (the sleep's, 5 s later)
16:34:07.220 session.append  a259503a6dff9ec31  assistant tool_use Read
16:34:08.458 session.append  a259503a6dff9ec31  assistant text "Step 1 output ..."
16:34:08.474 turn.complete   a259503a6dff9ec31  reason answer
16:34:08.498 agent.report    a259503a6dff9ec31
16:34:08.502 session.append  -                  user <task-notification> (door queue), on main
16:34:09.128 agent.list      [a259503a6dff9ec31 completed]
16:34:40.158 agent.list      []   (dropped from the list ~31 s after it completed)
```

Rows arrive with the order and spacing of the work (the sleep's result 5 s after its call), not as a batch at
the report. Thinking blocks arrive as a block of kind `thinking` (no text in the summary the mod sends). Notes
for the design: the subagent's attachment rows (environment, instructions, skill listing) arrive too, so the
mod should filter by `door`/`message.type`; `agent.list` forgets a finished agent after about 30 s, so the mod
must report agents as they appear, not rely on listing them later; `parentId` is absent for an agent the main
loop spawned.

### Q2: how long a long-poll `$.http.fetch` stays open — 30 s, fixed

Runs 1 and 2, logs `hub-20261203-163247.jsonl` (16:33 to 16:36) and `hub-20261203-163635.jsonl` (16:36:48 on).
The mod starts one poll loop per variant from `session.start` (each poll in a `$.clock.after` callback, the next
1 s after the last ends); the hub holds `/poll` until released.

- Every held fetch is cut at 30 s by the host, whatever the transport or option. The mod's error:
  `HooksError: hub-probe: $.http.fetch(http://127.0.0.1:47800/poll?variant=tcp&n=1) aborted: no complete answer
  within 30000ms`; the hub sees the client close at 30.01 s (`held-end ... client-closed 30.012`). Same for the
  Unix socket (`... over /run/user/1000/hub-probe/hub.sock aborted: no complete answer within 30000ms`).
- `timeoutMs` in the init (20 000 in run 1, 120 000 in run 2) changes nothing: 30.00 s both times. It is not in
  `HttpInit`; the host ignores it silently.
- `signal` is ignored too: an `AbortController` aborted at 10 s by `$.clock.after` left the fetch open to 30 s
  (`tcp-abort10 n=1 ms 30001`). `AbortSignal.timeout` does not exist in the environment (see setup notes).
- A streamed answer doesn't help: the hub sent headers at once and a chunk every 5 s; the fetch was still cut at
  30.00 s (`tcp-trickle ... aborted: no complete answer within 30000ms`). The cap is on the whole body, and the
  mod sees nothing until the body is complete (`resolves ... once the body is read`).
- An answer inside the window arrives normally: `hub.py ctl release` at 16:37:27 answered four held polls, and
  the mod logged `poll-end ... ms 8205, answer {"cmd":"noop"}` for each, TCP and Unix alike.
- A reload of the mod kills its in-flight fetches and re-runs `session.start`: at the save-triggered reload
  (16:36:04) all three held polls closed at once (`client-closed 5.402`), with no `poll-error` from the old
  environment, and the new copy logged `session.start` and started its loops again. The plugin-dir watcher was
  idle and polling every 30 s then (`plugin-dir watch ... idle, polling every 30000ms`), so the reload came
  about 10 s after the save. `/exit` also closes them (`session.end` then `client-closed`).

For the design: long-poll works with no extra process, as a loop of fetches each answered or cut within 30 s
(the hub should answer an empty poll at about 25 s rather than let the host cut it, and queue commands that
arrive between polls). Latency to a command is the hub's answer time plus the gap the mod leaves between
polls. A helper process from `$.process.spawn` is only needed if something must reach the session faster than
that or while the mod is reloading.

### Q3: a `tool.check` hook waiting on the hub — yes, in fetches under 30 s each

Run 2 (session in manual mode via shift+tab), log `hub-20261203-163635.jsonl` 16:37:59 to 16:48:42, debug log
`/tmp/hub-probe/debug-s2.log` (not kept). The hook posts `/check` and, while the hub answers `wait`, posts again;
the hub holds each request `check_chunk` seconds.

| Case | What happened | Figures |
| --- | --- | --- |
| One fetch held 60 s (`check_chunk=0`) | The host cut the fetch at 30 s; the hook answered `ask` and the terminal dialog showed `hub-probe: the hub could not be reached [plugin:hub-probe]` | `check-hub-down ms 30001`; `tool.check settled in 30001.8ms` |
| 60 s in 25 s chunks | Held, then allowed; the tool ran | `check-end ms 60029 rounds 3`; `settled in 60029.7ms` |
| 5 min in 25 s chunks | Held, then allowed | `check-end ms 300133 rounds 12`; `settled in 300134.4ms` |
| Esc at 20 s | `next.signal` aborted (`HooksError: user-cancel`), the host closed the in-flight fetch at once (hub `client-closed 20.208`), the tool result was an error and the turn ended `aborted` with "Interrupted · What should Claude do instead?" | `check-aborted ms 20130` |
| A subagent's Bash, 60 s in chunks | Held the same way, tagged with the subagent's `agentId`; the main loop's turn had ended and the session stayed idle meanwhile | `check-end a87391bd80d8bd5ed ms 60028 rounds 3` |
| Hub down (process stopped) | Connection refused; the hook answered `ask` and the dialog appeared | `tool.check settled in 1.1ms` |

- The 10 s budget does exclude the wait: hooks of 30, 60 and 300 s settled with no `.catch` call, no timeout or
  lingering line in the debug log (`grep -i 'hub-probe.*(budget|timed out|outran|lingering|skipped)'`: 0).
- The terminal stays usable during a wait: the spinner runs and text typed into the prompt during the 60 s hold
  (`typed during the wait`) stayed in the prompt box after the tool ran. Esc needs pressing twice in this user's
  setup: the first leaves vim insert mode.
- Once the signal aborted, the hook's own `$.http.fetch` to report it was dropped (no `check-hub-down` line after
  the Esc), so a mod should tell the hub about a cancel from the abort listener, before its next `$` call, or
  let the hub notice the closed connection, as this hub did.
- Hub down meant `ask` in about 1 ms here because localhost refuses the connection. A hub on another machine
  that is off the tailnet may not refuse, and then the ask comes only at the 30 s cap: the mod should keep a
  short "is the hub there" fetch first, or remember a recent failure.
- `tool.check`'s input carries `approver: "person"` in an interactive session, the subagent's included.

### Q4: answering `AskUserQuestion` in the person's place — yes, from `tool.call`

Logs `hub-20261203-164910.jsonl` (16:49) and `hub-20261203-165024.jsonl` (16:50 to 16:51), session 2.

- **`{ result }` from `tool.call` (ask_mode `result`): yes.** The hook answered
  `{ result: { questions, answers: { "Which colour?": "Blue" } } }` without calling `next`. No dialog was drawn;
  the transcript showed `Answered Claude's questions: · Which colour? → Blue` and the model replied `You answered
  "Blue".` Debug log: `tool.call AskUserQuestion toolu_011UNcWMD1vsqk6TpVSNNZi2: resolved by a hooks module
  (result)`. `tool.check` was not raised at all (an answer at `tool.call` skips the permission check). 5 ms from
  the call to the answer.
- **Filling the input's `answers` and calling `next` (ask_mode `prefill`): no.** The filled input reached
  `tool.check` (`"answers": {"Which size?": "Large"}`), core's verdict was `ask` ("Answer questions?"), the
  dialog was drawn as usual, and the person's pick (Medium) replaced the prefilled one.
- **Both at once (ask_mode `race`): yes.** The hook starts `next(e)` (the dialog) and a held fetch to the hub,
  and returns whichever settles first. Hub first: the dialog was on screen for 15 s, then closed by itself
  when the hook returned the hub's `{ result }` (`ask-race by hub ms 15054`, answer `Plum`, the model read it).
  Person first: picked Monday after 4.7 s (`ask-race by dialog ms 4703`), the model read Monday. The losing hub
  fetch was not cancelled: the hub held it to the end and answered at 25 s (`/ask-wait held-end answered 25.01`),
  and the mod dropped that answer. So the hub must treat an answer that arrives after the question was settled
  as stale; the settled answer reaches it anyway as the tool_result row at `session.append`.
- A hub answer that takes longer than 30 s needs the same loop of short fetches as Q3 (not run for this tool;
  the hook budget and fetch cap are the same).

This makes the phone a peer of the terminal for questions: the mod shows the dialog and asks the hub at the
same time, and the first answer wins. `investigations/APP_HUB.md`'s "for tools that need the person a
`tool.check` hook only tightens" still holds for `tool.check`; the way round it is `tool.call`. Plan approval
(`ExitPlanMode`) was not tried.

### Other things that change the design

- `$.http.fetch` has a fixed 30 s cap on the whole response, and ignores `signal` and `timeoutMs` (Q2). Every
  wait on the hub (long-poll, permission, question) is a loop of fetches the hub answers within about 25 s.
- `next.signal` is the only cancel the mod gets: on Esc the host closes the hook's in-flight fetch itself, and the
  hub sees the connection close. Outside a dispatch (a `$.clock.after` loop) nothing cancels a fetch early.
- A reload of the mod (any save in a watched plugin folder, or an update) kills its in-flight fetches and runs
  `session.start` again in a fresh environment: the mod must re-announce the session and restart its loops,
  and the hub must expect a session to reconnect with no state.
- `$.agent.list()` drops a finished agent about 30 s after it completes; the mod reports agents as it sees
  them.
- `AbortSignal.timeout` is declared but absent at run time.
- In an interactive session every `tool.check` input has `approver: "person"`, main loop and subagents alike.
- None of this needs a helper process: long-poll in a loop, held checks and raced questions all worked with
  `$.http.fetch` alone, over TCP and over a Unix socket alike.
