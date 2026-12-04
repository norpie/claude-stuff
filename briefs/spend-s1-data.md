# Brief: `spend` stage 1: each session's share of the plan, and the window's expected mark

Role: worker. Branch: `worktree-spend-s1` from `main`. Files it may touch: `crates/claude-usage/`,
`crates/claude-usage-app/`, `crates/claude-hub/`, and in `crates/claude-app/` only what a protocol change
forces to compile (exhaustive matches, test literals). Not the app's `ui/` or `src/board.rs` beyond that:
another worker (`notify2` stage 3) is on the app. Not `docs/code.md`, `STATUS.md`, `plans/` or other
briefs: list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

What has to exist (`plans/spend.md`, stage 1 and decisions 2–4):

- **Per session and per agent:** the weighted usage in the current weekly window, as percent of each weekly
  limit (all models, and Fable for the Fable-scoped one), using the daemon's per-model weights so it agrees
  with the by-project figures. For each agent its own share and its share with everything under it, at any
  depth; for the session, the lead plus every agent. Decide where it's computed: the daemon (it has the
  weights and already reads every transcript; it keeps no session dimension today) or the hub (it knows the
  sessions and agents and reads their transcript files) with the daemon's weights. Say why in Findings.
  Keep it cheap: the user's lead transcript is 15 MB, and figures every few seconds for every live session
  must not reread whole files.
- **To clients:** the hub sends it with each session and agent (serde-default fields, older apps ignore
  them), updated as the session runs; how often is your call, with the cost in Findings.
- **The desktop window's expected mark** (`crates/claude-usage-app/ui/`): on both weekly bars, a tick at the
  share of the window that has passed (even pace, decision 2). The user's screenshot of the window had a
  hand-drawn orange mark on the all-models bar; the mockup's tick (`/tmp/spend-mock/mock.html`, `.exp`) is
  the look for the app; match the window's own style. Check it in the window (screenshot).

## The evidence

`plans/spend.md` (where it starts), `docs/code.md` (usage, hub), `crates/claude-usage/src/predict.rs`
(`Weights`), `view.rs` and `mcp.rs` (by-project figures), `jsonl.rs` (reading transcripts),
`crates/claude-hub/src/server/usage.rs`, `briefs/done/polish-agents.md` (agents' tokens and context),
`plans/usage.md` and `plans/desktop.md` (decisions on the daemon and window).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- **The daemon**: don't stop or replace the user's running `claude-usage` daemon or write to its database.
  Read its database read-only, or run a second daemon on a copy with its own paths.
- No phone needed.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

Tests for the attribution (a recorded session with a subagent and a sub-subagent, the window boundary).
A live run: a temp hub with the figures from `watch` for a session with agents, matching the daemon's
by-project figure for a project that had only that session in the window; the user's own sessions' figures
read once, read-only, for a sanity check. The window's mark in a screenshot. Lint and all tests pass.
Findings: where it's computed and why, the cost, the protocol fields for stage 2, lines for `docs/code.md`.

## Steps

## Findings
