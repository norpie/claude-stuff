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

