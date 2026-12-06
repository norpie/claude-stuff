# Brief: the app's finished agents in one row, and queue projects named by folder

Role: worker. Branch: `worktree-app-done` from `main`. Files it may touch: `crates/claude-app/`,
`crates/claude-hub/src/protocol.rs` (`QueueProject`) and what it needs in `crates/claude-hub/`, and
`docs/code.md`. Not `crates/claude-tui/` (another worker is on it), `plans/` or `STATUS.md`.

## The symptom

1. **Finished agents stack up in the app's agents tree.** The user asked for them to be collapsed; 5795207
   (`feat(app): finished agents collapse in the tree`, `ui/agents.js`) collapsed each finished agent's own
   subtree instead. What they want: all of a session's finished agents in one row, `N done`, closed by default,
   opening on a tap. Running and idle agents stay listed as they are. Replace the 5795207 behaviour rather than
   adding to it.
2. **Queue project names (the user's decision, 2026-12-06: "match the folder name everywhere").** The hub's
   `QueueProject::of` names a project by the last part of its git remote (`claude-stuff`), or of the folder
   when there's no remote (`agent-…` for a worktree). The board and notifications name it by its folder,
   with a worktree under `.claude/worktrees/` resolved to its repo's folder (`claude`): see
   `crates/claude-tui/src/board.rs` `project_name`, which the TUI's queue now uses. Make the hub's `name`
   the same; keep `id` as it is (remote-based, so one repo on two machines stays one project). Check what the
   app and `claude-transcript`'s `queue.rs` do with the name (they keep the newest item's name per project)
   and that nothing else depends on the old name.

## What a good answer looks like

Item 1: the app's JS tests if `crates/claude-app/tests` covers `agents.js`, else a new one; then checked on
the Note20 (`flock /tmp/note20.lock`, `ANDROID_SERIAL`), with a screenshot of a session with several finished
agents, closed and open. Never the S24. Item 2: unit tests in the hub for a repo with a remote, without, and a
worktree. Lint clean, workspace tests pass, the five nix packages build (claude-hub, claude-notify,
claude-tui, claude-usage, claude-workflow). The hub change reaches the user only on their deploy; say so in
the report.

## Steps

## Findings
