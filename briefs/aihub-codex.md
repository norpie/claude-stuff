# Brief: a headless Codex session the hub can drive (`aihub` stage 1)

Role: worker. Branch: `worktree-aihub-codex` from `main`. Files it may touch: a new crate
`crates/agent-codex/` (in the workspace, following the project's Rust rules), `Cargo.toml`/`Cargo.lock` for it,
`docs/code.md` (its lines), `briefs/aihub-codex.md`, log lines in `plans/aihub.md`. Not `crates/claude-hub/src`:
the `commands` worker is changing it; read it only.

## Where it stands

Not started (03:40).

## What has to exist

Read `plans/aihub.md`, then `briefs/aihub-survey.md` whole, then `crates/claude-hub/src/protocol.rs` (the rows
and actions the clients see).

Decided (user, 12-23): Codex and little-coder run headless, driven by the hub; the terminal is only a fallback.

1. **The adapter.** A library crate that runs `codex app-server` (the installed `codex-cli 0.174.0`) and gives:
   start in a directory, resume, a prompt, a prompt during a turn, interrupt, the model and effort, compaction,
   history, usage, and approval requests with a way to answer them. Its events map onto the hub's row and
   block types (a conversion function, tested on recorded `app-server` output). A small binary or test that
   runs one real short session in a scratch directory proves it.
2. **The trait, on paper.** In this brief, the `Backend` (host side: launch, history, spend) and session
   adapter split the survey suggests, checked against what Codex really did in 1 and what little-coder's pi
   `--mode rpc` offers. The hub's side of it is stage 2, after `commands` lands.
3. If time is left: the same adapter for little-coder (`~/repos/little-coder`; it bundles pi 1.10.0).

A real Codex session spends the user's OpenAI plan: keep runs short and few, and count them in Findings.

Write your Steps before code; coders build them.

## Findings
