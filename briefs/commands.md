# Brief: the terminal's commands from the app and the TUI (`commands` stages 1 and 2)

Role: worker. Branch: `worktree-commands` from `main`. Files it may touch: `plugins/hub/` (and its version),
`crates/claude-hub/src/` (protocol, state, the mod server), `crates/claude-app/` (ui and Rust),
`crates/claude-tui/src/`, `docs/code.md` (its lines for what you add), `briefs/commands.md`, log lines in
`plans/commands.md`. Another worker (`flakes`) works on test timing in the same crates: keep away from the
login path and the test hubs' timeouts, and tell the lead if you must touch them.

## Where it stands

Not started (03:40).

## What has to exist

Read `plans/commands.md`, then section 4 of `briefs/aihub-survey.md`, then `docs/code.md` for the map.

The user works only from the app and TUI and goes to tmux for what they don't support, such as `/model` and
`/goal`. Headless is the goal: everything needed works from the clients.

1. **The sort.** Every built-in slash command of the installed Claude Code (`nix/claude-code-patched.nix`
   gives the version) sorted, in this brief, into: runs as is; needs an argument (refuse it bare); needs a
   client screen; terminal-only (and why). Check by running them in a test session in `workflow-tmux -L
   <name>` with its own hub, not the user's. `/goal` is the user's example.
2. **Pass-throughs.** The plugin's allow list (`plugins/hub/hooks/register.ts:53`) grows to the first two
   groups; the clients show `unknown_command` in words.
3. **Model and effort.** A switch from a client: the "Switch model?" confirm answered (a hook if one exists,
   else as `exit.rs` answers dialogs), the session's model changed without writing the shared default in
   `claude-config/settings.json` (it is tracked in this repo; find how, or say it can't be done), the current
   model shown in the app and TUI and kept current after a switch in the terminal. A picker in both clients.
   Name the protocol pieces for any backend: `aihub` adds Codex and little-coder behind them.

Write your Steps before code; coders build them (`worker.md`). App changes are checked on the Note20
(`workflow-lock --need note20`). Plugin and hub changes need the user's deploy: say so in the report.

## Findings
