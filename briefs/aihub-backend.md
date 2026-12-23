# Brief: the hub's backend trait, Claude behind it, then Codex (`aihub` stage 2)

Role: worker. Branch: `worktree-aihub-backend` from `main`. Files it may touch: `crates/claude-hub/`, a new crate for
the wire protocol (`crates/hub-protocol/` or a better name), `crates/agent-codex/` (its dependency on the protocol, and
what the hub needs from it), `crates/claude-app/` and `crates/claude-tui/` only where the protocol change makes them
(showing which backend a session runs, an approval shown as a question), `plugins/hub/` only if the protocol change
reaches it, `Cargo.toml`/`Cargo.lock`, `flake.nix` if a crate needs packaging, `docs/code.md` (its lines),
`briefs/aihub-backend.md`, log lines in `plans/aihub.md`. Not `crates/agent-pi/`: another worker is building the
little-coder adapter there; tell the lead before the protocol move lands so that worker can follow it.

## Where it stands

Started 04:39. Step 1 (the protocol crate) in progress; steps 2 on are being specified.

## What has to exist

Read `plans/aihub.md`, `briefs/done/aihub-codex.md` ("The trait, on paper" and "What follows for stage 2" whole),
`briefs/aihub-survey.md` section 1, `briefs/done/commands.md` (just landed: the model and effort switches go through
the hub, and must become backend calls), then `crates/claude-hub/src/protocol.rs`, the hub's start-session path and
`crates/agent-codex/src/`.

Decided (user, 12-23): Codex and little-coder run headless, driven by the hub; the terminal is only a fallback.

1. **The protocol in its own crate**, re-exported by `claude-hub` so existing paths keep working, and `agent-codex`
   depending on it instead of on `claude-hub`. A mechanical step that lands on its own first, so the little-coder
   worker can follow it: report it to the lead (`SendMessage` to `main`) once its check passes.
2. **The trait in the hub**, `Backend` and `AgentSession` as on paper, corrected where the code says otherwise, with
   Claude behind it and no change in what the clients see. The tests that pass now still pass.
3. **Codex behind it.** A client can start a Codex session in a folder, prompt it, interrupt it, switch its model and
   effort, see its history, and answer its approvals (as an `OpenQuestion` with the decisions as options until there is
   a wire type). `SessionInfo`/`Hello` say which backend a session runs and what it can do, and the clients hide what it
   can't. Limits show where Codex gives them.
4. **The live run**: a test hub of its own (own socket, own state directory, no live variables), a real short Codex
   session started and driven from the TUI in `workflow-tmux -L <name>`, and from the app on the Note20 through
   `workflow-lock --need note20`. Codex runs spend the user's OpenAI plan: keep them short and few, count them in
   Findings. Run Codex in a scratch directory under the worktree, with `-c sandbox_workspace_write.exclude_slash_tmp=true`
   (a Codex run left an empty `/tmp/.git` on 12-23 that broke a landing); check `/tmp` for `.git`, `.codex`, `.agents`
   afterwards, and remove any "trusted" entries a run adds to `~/.codex/config.toml`.

Known and left for later unless cheap: a held session dies with the hub's process (each deploy ends a running Codex turn;
`codex app-server --listen unix://…` in its own unit is the way out, untested); an interrupt can leave a background
command running.

Write your Steps before code; coders build them. `workflow-land --check` before reporting.

## Steps

1. **The protocol crate.** Files: `crates/hub-protocol/` (new: `Cargo.toml`, `src/lib.rs`), `crates/claude-hub/` (`Cargo.toml`,
   `src/lib.rs`, `src/protocol.rs` gone), `crates/agent-codex/` (its `Cargo.toml` and `use` lines), `Cargo.lock`,
   `nix/claude-hub.nix` and `nix/claude-tui.nix` (their source lists name each path dependency), `docs/code.md`.
   - `git mv crates/claude-hub/src/protocol.rs crates/hub-protocol/src/lib.rs`, unchanged; it needs `serde` and `serde_json` only.
   - `claude-hub` has `pub use hub_protocol as protocol;`, so `claude_hub::protocol::…` and `crate::protocol::…` stay.
   - `agent-codex` depends on `hub-protocol` instead of `claude-hub`.
   Check: `workflow-land --check` (lint, all tests, the flake checks, which build both nix packages).
   Built by the worker: a move and a few manifest lines.

## Findings
