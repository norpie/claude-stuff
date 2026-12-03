# A phone app for multi-agent sessions, through a hub

Investigated 2026-12-01 against Claude Code 2.1.332, from the mod API's type declarations and reference and
from Anthropic's support articles on billing. The open questions were probed live on 2026-12-03 (Probed, below).

## The idea

An Android app of my own that handles multi-agent work better than Remote Control in the Claude app. Claude Code
keeps running interactively in tmux panes. A mod in each session reports to one hub service, and the app
connects to the hub. This note covers the Claude Code side only, not the Android side.

## Billing

Interactive sessions count against the subscription (Ultra), so running in tmux keeps the work on plan limits.

`claude -p` and the Agent SDK were announced to move to a separate monthly credit on June 15, 2026; that change
was paused. The support articles now say that when signed in with a Claude plan, both still draw from the
subscription's limits, and the monthly API credits apply only to runs with an API key from the linked Console
organization. The policy has moved before, and the support articles' dates don't quite agree with each other.
Keeping the sessions interactive avoids the question.

- [Use the Claude Agent SDK with your Claude plan](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan)
- [Monthly API credits for Max, Ultra, and Team plans](https://support.claude.com/en/articles/17154008-monthly-api-credits-for-max-ultra-and-team-plans)
- [Use Claude Code with your Pro, Max, or Ultra plan](https://support.claude.com/en/articles/11145838-use-claude-code-with-your-pro-or-max-plan)

## The mod API

Mods are plugins whose `hooks/hooks.json` names a TypeScript module exporting `register(on)`; `plugins/self-compact`
is one. The API is early access and changes between releases. Its reference is the declaration file Claude Code
writes for the build in use: beside a mod under development as `.claude-plugin/types/claude-code/index.d.ts`,
and with the bundled plugin-authoring skill under `/tmp/claude-<uid>/bundled-skills/<version>/.../plugin-authoring/`
(`types/claude-code.d.ts`, `reference.md`, `examples/`).

In short, `$` has `ui`, `theme`, `model`, `audio`, `mcp`, `session`, `turn`, `prompt`, `tool`, `command`, `config`,
`telemetry`, `agent`, `fs`, `store`, `state`, `clock`, `http`, `process`, `settings`, `env`, `vcs` and `wasm`.
Mods can redraw most of the terminal UI (27 render sites, a docked `Pane`, `Client` modules with their own input),
but not the prompt box or the engine's own confirmation dialogs, and not the layout. For a UI of my own the
session's events are the useful part, not the drawing.

### What a session can report

- `session.append`: every row a conversation stores (prompts, reply blocks, tool calls and results, compaction
  summaries), in the main conversation and in every subagent's, a subagent's tagged with its `agentId`.
- Turn start, each model request (`turn.step`) and `turn.complete` with token usage, also tagged per agent.
- `agent.report`: a subagent's report before it reaches the parent.
- `$.agent.list()`: every agent with `id`, `type`, `description`, `status`, `parentId` (for the tree), `name`
  and `kind`.
- `$.session.messages({ agentId, last, after })`: a transcript read, the main one or a subagent's, finished ones
  included; `after` a row's `uuid`, for catching up.
- `$.session.usage()`: context breakdown and cost estimates.

Teammates in a terminal pane of their own are separate processes: this session knows only their name and status,
and their content comes from the mod in their own process.

### What a session can be told to do

- `$.prompt.submit`: queue a prompt; it starts a turn once the session is idle and never interrupts one.
- `$.turn.abort`: stop the running turn.
- `$.agent.spawn`: start a subagent; `$.agent.register` adds agent types.
- `$.session.append({ agentId, message })`: a note a running subagent reads at its next request.
- `tool.check` hook: answer `allow`, `deny` or `ask` for any tool call, a subagent's included. A hook's budget is
  10 seconds, but time spent waiting on a `$` call doesn't count, so the hook can wait on the hub while I decide
  on the phone.
- `$.session.compact`: what self-compact uses.

Limits:

- For tools that need the person (`AskUserQuestion`, plan approval) a `tool.check` hook only tightens, but a
  `tool.call` hook can answer `AskUserQuestion` itself (Probed). Plan approval isn't needed (no plan mode).
- `$.http.fetch` gets 30 s for the whole response, whatever the options (Probed).
- `$.ui.view`, which switches the agent shown in the terminal, works only in answer to the person's own input.
- A mod can't listen on a port or socket. It reaches out with `$.http.fetch` (to a URL, or a Unix socket with
  `socketPath`) and can start a long-lived child with `$.process.spawn`, reading its output as a stream; the
  child lives until the session ends or the mod reloads.

## The hub

One service that every session's mod reports to and the app connects to.

Why a hub:

- The phone keeps one connection per machine while sessions come and go.
- The hub keeps the event log while the phone is offline; the app catches up from it on reconnect.
- Pending permission questions from all sessions and agents sit in one queue.
- It matches what already runs here: a Rust service like `claude-usage`, SQLite, Tailscale, ntfy for pushes.

Design points:

- **Mods connect out.** Commands reach a session either by a long-poll (the mod keeps a fetch to the hub open and
  the hub answers it with a command) or through a small helper the mod spawns, which prints commands as lines.
  Long-poll it is: no extra process, as a loop of fetches the hub answers within about 25 s (Probed).
- **One hub per machine** (user, 2026-12-03). Each machine that runs Claude Code (mars, jupiter) runs its own
  hub, and its mods report to it over localhost or a Unix socket. The app connects to every hub. A machine that
  is off takes only its own sessions with it.
- **A permission wait blocks that agent.** The mod gives up after a timeout and answers `ask`, so the terminal
  dialog appears. A hub that can't be reached also means `ask`, never `allow`. A remote hub that has gone silent
  (rather than refusing) costs a 30 s fetch before the `ask`, so the mod remembers a recent failure.
- **Questions race.** The mod shows the terminal dialog and asks the hub at once; the first answer wins, and the
  hub drops a late one as stale.
- **Reloads.** A mod reload kills its fetches and runs `session.start` again, so the hub expects a session to
  reconnect with no state. `$.agent.list()` forgets a finished agent after about 30 s, so the mod reports agents
  as they appear.
- **The hub can approve tool calls**, so it is as powerful as me at the terminal: tailnet only, and the app
  authenticates.
- **Session identity:** the session id, host, working folder and tmux pane, so the app can tell sessions apart
  and I know where to attach.
- **Keep the mod thin** and the hub's protocol my own, so a Claude Code release that changes the API means
  changing the mod alone.

## Where it goes (user, 2026-12-03)

In order: a better multi-agent experience in an Android app of my own; usage in the app when the
`claude-usage` daemon is there; starting a new session from any folder on the machine, not only joining running
ones; then every session in a hidden tmux pane, orchestrated from one TUI built on tuidom-ui (`~/repos/tuidom`).
Later the hub takes over the phone notifications from `claude-notify`. Plan mode isn't used, so plan approval
needs no support. The milestones are `hub`, `app` and `tui` in `plans/PLAN.md`.

## An alternative (dropped)

Dropped 2026-12-03: the user has other plans that build on the hub.


Mod UI also draws on a `mobile` surface, which seems to be the Claude app through Remote Control. A multi-agent
pane written as a mod might show in the official app with no Android code. How well that works on the phone is
unchecked.

## Probed

2026-12-03, Claude Code 2.1.332, with the mod in `plugins/hub-probe/` and the stub hub in `probes/hub/` (how to
run them: `probes/hub/README.md`). Log lines and figures: `briefs/done/hub-probe.md`.

1. **Subagent rows arrive live and tagged: yes.** Each row reaches `session.append` as it is stored, with the
   subagent's `agentId`, the same id as in `$.agent.list()` and on the turn and tool events. Attachment rows
   (environment, instructions) come too and need filtering.
2. **A fetch stays open 30 s, no more.** The host cuts every `$.http.fetch` at 30 s, over TCP or a Unix socket,
   streamed or not; `signal` and `timeoutMs` are ignored, and `AbortSignal.timeout` is missing at run time.
3. **A `tool.check` hook can wait as long as needed, in fetches under 30 s.** Held 60 s and 5 min (12 fetches)
   with no budget trouble; the terminal stayed usable, Esc aborted cleanly and the host closed the fetch, and a
   subagent's call held the same way. A single fetch past 30 s fails and the hook answers `ask`.
4. **A `tool.call` hook can answer `AskUserQuestion`: yes.** Returning `{ result: { questions, answers } }`
   skips the dialog and the model reads the answer. Racing it against the dialog (`next`) works, first answer
   wins. Prefilling the input's `answers` doesn't.

Still unchecked: a hub-held question answered after more than 30 s (expected
to work with the same loop as 3).
