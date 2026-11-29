# Where things are

- `Cargo.toml`: the workspace. Members are every directory under `crates/`; shared dependency versions,
  edition and lints are set here.
- `crates/`: the workspace's crates (none yet).
- `flake.nix`, `rust-toolchain.toml`, `.envrc`: the dev shell and its toolchain.
- `AGENTS.md` (linked as `CLAUDE.md`), `STATUS.md`, `plans/`, `briefs/`: the working notes.
- `.claude/agents/`, `.claude/skills/reflect/`: the agent roles and `/reflect`.
- `workflow/`: the template these notes came from, kept as the reusable copy.
