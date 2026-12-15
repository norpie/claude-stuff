# claude: working notes for agents

@~/.claude/workflow/RULES.md

This repo holds a personal Claude Code setup and a Rust workspace in `crates/`: `claude-usage` (a daemon that
records Claude plan usage and predicts when each limit runs out, with a waybar module and an MCP server) and
`claude-notify` (notifications and questions to the user's phone through ntfy). Both are packaged with nix.
The setup is `claude-config/` (linked into `~/.claude`) and `workflow/`: the shared workflow rules imported
above, the lead's shared notes and the templates for a repo that adopts the workflow.

Read first, in this order: `STATUS.md` (where things stand), the active milestones' files in `plans/` (their
stages and log), and `docs/code.md` (where things are in the code; the code map). `README.md` is the design.
Briefs and the findings written into them are in `briefs/`: open ones there, finished ones in `briefs/done/`.

## Commands

| What | Command |
| --- | --- |
| Lint (before every commit) | `workflow-lock --build nix develop -c sh -c 'cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings'` |
| Tests | `workflow-lock --build nix develop -c cargo nextest run --workspace` |
| Build | `workflow-lock --build nix develop -c cargo build --workspace` |
| Check a branch before reporting it (runs the steps of `scripts/check` that its changes need) | `workflow-land --check` |
| Land a branch (the lead, from the main checkout) | `workflow-land <branch>` |
| Run (build first, as this one holds no lock) | `nix develop -c cargo run -p <crate>` |
| Build the APK (in the android shell, not the default one) | `workflow-lock --build nix develop .#android -c claude-app-apk` |

The toolchain comes from `flake.nix` and `rust-toolchain.toml`. Run cargo through `nix develop -c` (or a shell
with `.envrc` loaded by direnv), since the system cargo may be a different version.

The lint and tests are for changes to Rust code and its build files: `crates/`, `Cargo.toml`, `Cargo.lock`,
`flake.nix`, `flake.lock`, `rust-toolchain.toml`, `.config/nextest.toml`.

Full paths from a worktree start with `/home/norpie/repos/claude/`. Each worktree builds into its own
`target/`; the first build there is a full one (the disk is ext4, so a reflinked copy of `target/` isn't
possible).

The tests pass with no failures; any failure is real. There are no known skips.

## Project rules

- **Rust**: crates live in `crates/<name>`, take `edition.workspace = true` and `[lints] workspace = true`,
  and get shared dependency versions from `[workspace.dependencies]` in the root `Cargo.toml`.
- **The shared workflow is edited here**: `workflow/RULES.md`, `workflow/LEAD.md` and `claude-config/` are
  read by every repo that uses the workflow, so a change to them is a change to all of those repos.
- **The patched Claude Code**: the installed one is `nix/claude-code-patched.nix`, whose patches match one
  version. Check the version a `flake.lock` update brings before switching (`nix/claude-code-patches/README.md`).

## Shared resources

- **The test phone** (a Note20, on adb by USB or Wi-Fi) goes through `workflow-lock --need note20`, so agents
  queue instead of colliding. Pick it with `ANDROID_SERIAL`. Every app change is checked on it before it lands.
- **The user's own devices** (an S24 at `192.168.1.105` and a Redmi Pad Pro tablet at `192.168.1.97`, both on
  adb over Wi-Fi, port 5555, when reachable) are never used for tests. Only the lead installs on them: the APK
  built from `main` once a batch has landed and passed on the Note20, nothing else (no pairing with test hubs,
  no screenshots, no uninstall). If one can't be reached, its install goes to the review queue as an action.
