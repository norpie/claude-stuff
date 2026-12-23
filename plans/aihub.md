# Plan: `aihub`, Codex and little-coder sessions in the hub (2026-12-23)

PLAN.md's `aihub`.

## Where it starts

`briefs/aihub-survey.md`: the plugin protocol is close to agent-neutral; launching, dialog answers, history and
spend are Claude-only. Codex has `codex app-server`; little-coder has pi's `--mode rpc` and extensions.

## Decisions

1. **Headless (user, 12-23).** The hub drives them; the terminal is only a fallback.
2. **Starts early (user, 12-23).** The adapters are built beside the hub while `commands` changes it; the hub's
   side waits for `commands` to land.
3. **The rename to `ai-hub` comes last**, as a stage with a migration (app id, state paths, keystore, nix
   options).

## Stages

1. **A headless Codex adapter** in its own crate, and the backend trait on paper (`briefs/aihub-codex.md`).
2. **The hub's backend trait**, with Claude behind it, then Codex (after `commands`).
3. **little-coder.**
4. **The rename.**

## Left open

## Log

- 2026-12-23 03:40 Started on the user's go; stage 1 briefed (`briefs/aihub-codex.md`).
- 2026-12-23 04:05 Stage 1 built: `crates/agent-codex` drives `codex app-server` (start, resume, prompt and steer,
  interrupt, model and effort, compaction, history, limits, approvals), and a real session passed every stage. The
  backend trait is in `briefs/aihub-codex.md`; its first step for stage 2 is moving `protocol.rs` to its own crate, since
  the hub and the adapter can't depend on each other.
