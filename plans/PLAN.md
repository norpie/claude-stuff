# Plan

The milestones, in order. Each one ends with something measured or demonstrated. `README.md` describes the
design they build; each milestone with a file of its own (`MILESTONE<n>.md` here) has its stages and its log
there, and `../STATUS.md` shows where every stage stands.

0. **Workflow and workspace setup.**
   - Done: the lead-and-workers files from `workflow/` copied to the root (`AGENTS.md`, `STATUS.md`, `plans/`,
     `briefs/`, `.claude/agents/`, `/reflect`); a Rust dev shell in `flake.nix` with the toolchain pinned by
     `rust-toolchain.toml`; an empty workspace in `Cargo.toml` taking members from `crates/*`.
   - Exit: `nix develop -c cargo metadata` succeeds. Met 2026-11-29.
1. **Usage monitor and waybar module.** A daemon that records Claude plan usage and predicts when each limit
   runs out, a waybar module showing it, installed through nix. Stages in `MILESTONE1.md`.
   - Exit: the module shows live numbers from the nix-installed daemon, and the predictor's backtest, scored on
     recorded API samples, beats the linear pace.
2. **Desktop app.** A small app showing the same information persistently. Planned after milestone 1.
3. **Notifications to the phone.** `claude-notify`: Claude Code sessions notify the user's Android phone
   through a self-hosted ntfy on jupiter, and ask questions there whose answers come back into the session
   without blocking it. Stages in `MILESTONE3.md`.
   - Exit: from mars, a session asks a question, keeps working, and acts on the answer tapped on the phone,
     with everything installed through nix.
   - Done (2026-11-30): ntfy on jupiter over the tailnet, the hooks and the MCP tools, deployed on jupiter
     and mars; a tapped answer reaches a working session after its next tool call and wakes an idle one.
