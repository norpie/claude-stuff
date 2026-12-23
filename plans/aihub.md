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

1. **A headless Codex adapter** in its own crate, and the backend trait on paper (done, 2bc44d8; `briefs/done/aihub-codex.md`).
2. **The hub's backend trait**, with Claude behind it, then Codex (done, 8b9aaa7; `briefs/done/aihub-backend.md`).
3. **little-coder**: `crates/agent-pi`, the same shape (done, 3355ef7; `briefs/done/aihub-little-coder.md`).
4. **The rename.**

## Left open

- From stage 2 (`briefs/done/aihub-backend.md`, Left open): held sessions end at a hub restart (resumable); an
  interrupted Codex command runs on; no notify/ask/review tools in held sessions; little-coder not run from the app.

- The user's `llama-server-progress` extension kills pi on a `/clear` within 3 s of a start (`briefs/done/aihub-little-coder.md`); in their `little-coder-extensions` repo, review item `llama-progress-clear`.

## Log

- 2026-12-23 03:40 Started on the user's go; stage 1 briefed (`briefs/done/aihub-codex.md`).
- 2026-12-23 04:05 Stage 1 built: `crates/agent-codex` drives `codex app-server` (start, resume, prompt and steer,
  interrupt, model and effort, compaction, history, limits, approvals), and a real session passed every stage. The
  backend trait is in `briefs/done/aihub-codex.md`; its first step for stage 2 is moving `protocol.rs` to its own crate, since
  the hub and the adapter can't depend on each other.
- 2026-12-23 04:31 Stage 1 landed (2bc44d8). Stage 3 started ahead of 2, which waits for `commands` (`briefs/done/aihub-little-coder.md`).
- 2026-12-23 04:43 `commands` landed (cce2a4a); stage 2 started (`briefs/aihub-backend.md`).
- 2026-12-23 05:05 Stage 3 built: `crates/agent-pi` drives `little-coder --mode rpc` (start, resume, prompt, steer and follow-up, interrupt,
  model and effort, compaction, history, dialogs, `/clear`), and a real session passed every stage. The corrected table is in the brief. A timer
  in the user's `llama-server-progress` extension ends pi when `/clear` comes within 3 s of a start; not fixed.
- 2026-12-23 05:12 Stage 3 landed (3355ef7). Stage 2 wires it in after Codex.
- 2026-12-23 06:18 Stage 2 built: the hub runs Codex and little-coder behind a `Backend` trait beside Claude, and the TUI and the app start, drive,
  approve and resume both. Live runs passed from the TUI (both) and the Note20 (Codex); 2 Codex sessions, 6 prompts.
- 2026-12-23 06:23 Stage 2 landed (8b9aaa7). Waits on the user's deploy with `codex` and `littleCoder` set. Stage 4, the rename, is last.
