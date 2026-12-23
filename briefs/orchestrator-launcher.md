# Brief: can the orchestrator start a repo's lead unattended? (`orchestrator` stage 4, survey)

Role: explorer. Branch: `worktree-orchestrator-launcher` from `main`. Files it may touch: this brief only. Read-only
otherwise: no sessions started in real repos, no hub restarts, nothing sent to the user's hub.

## Where it stands

Not started (05:30).

## Questions

Read `plans/orchestrator.md` (stage 4), `workflow/ORCHESTRATOR.md`, `claude-config/agents/orchestrator.md`, then the
hub's start-session path (`crates/claude-hub/src/server/start.rs`, `config.rs`, and how a client asks for a start in
`crates/claude-hub/src/protocol.rs` or `crates/hub-protocol/` once it exists).

1. How does a start through the hub work today, step by step (who asks, what runs, in which tmux, with which
   arguments, the session id, the agent and model chosen)? With paths and lines.
2. Could a local session (the orchestrator, running `claude --agent orchestrator` in this repo) ask the hub to
   start a session in another repo's folder with no client and no user? Through which door (the plugin's tools, a
   socket the hub listens on, a CLI)? What would need adding, and what it should be allowed to start (only folders
   that run the workflow? only with a slot taken?).
3. What does the started lead need for a first prompt (its role, the slot it holds, "read STATUS.md and continue")
   and how does the orchestrator see it running and finished (workflow-slots, the hub's session list)?
4. Risks: a start that loops, two leads in one repo, a lead started while the user has one open there, a start
   that spends past the weekly limit. What guards exist already (`workflow-slots`, the usage advice) and what is
   missing.
5. The smallest stage 4 that would work, as numbered steps with the files each touches, for a worker to build.

Only read and reason; don't run a hub or a session. Answer each with paths and line numbers. Commit this brief on
your branch when done.

## Findings
