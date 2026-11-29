# Plan

The milestones, in order. Each one ends with something measured or demonstrated. `README.md` describes the
design they build; each milestone with a file of its own (`MILESTONE<n>.md` here) has its stages and its log
there, and `../STATUS.md` shows where every stage stands.

0. **Workflow and workspace setup.**
   - Done: the lead-and-workers files from `workflow/` copied to the root (`AGENTS.md`, `STATUS.md`, `plans/`,
     `briefs/`, `.claude/agents/`, `/reflect`); a Rust dev shell in `flake.nix` with the toolchain pinned by
     `rust-toolchain.toml`; an empty workspace in `Cargo.toml` taking members from `crates/*`.
   - Exit: `nix develop -c cargo metadata` succeeds. Met 2026-11-29.
1. **<To be decided.>** <What it adds.>
   - Exit: <the check that ends it>.
