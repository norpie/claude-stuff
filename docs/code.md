# Where things are

- `Cargo.toml`: the workspace. Members are every directory under `crates/`; shared dependency versions,
  edition and lints are set here.
- `crates/claude-usage/`: the usage monitor (milestone 1). `src/api.rs` is the usage endpoint client,
  `src/jsonl.rs` reads Claude Code's JSONL logs, `src/main.rs` the CLI. Fixtures in `tests/fixtures/`.
- `flake.nix`, `rust-toolchain.toml`, `.envrc`: the dev shell and its toolchain.
- `AGENTS.md` (linked as `CLAUDE.md`), `STATUS.md`, `plans/`, `briefs/`: the working notes.
- `.claude/agents/`, `.claude/skills/reflect/`: the agent roles and `/reflect`.
- `workflow/`: the template these notes came from, kept as the reusable copy.
