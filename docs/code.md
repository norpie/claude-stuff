# Where things are

- `Cargo.toml`: the workspace. Members are every directory under `crates/`; shared dependency versions,
  edition and lints are set here.
- `crates/claude-usage/`: the usage monitor (milestone 1), one binary with `snapshot`, `daemon`, `waybar`
  and `mcp`.
  - `src/api.rs`: the usage endpoint client and the token (read-only).
  - `src/jsonl.rs`: incremental, deduplicated reading of Claude Code's JSONL logs into per-minute buckets,
    also per project (`project_of`: the git root of the line's `cwd`, worktrees mapped to their repo).
  - `src/store.rs`: SQLite with numbered migrations: readings, scoped shares, buckets by host and project,
    ingest state, the shared-dir offsets and outbox; `Store::open_read_only` for readers.
  - `src/shared.rs`: the exchange of buckets and readings with other hosts through a synced dir.
  - `src/daemon.rs`: the poll loop, backoff, `state.json`; `daemon::forecasts` is the one call into the
    predictor.
  - `src/predict.rs` and `src/predict/`: calibration, per-model factors, profile, projection, the backtest.
  - `src/waybar.rs`: the module JSON from `state.json`.
  - `src/mcp.rs`: the MCP server over stdio (`rmcp`): `usage_now`, `usage_history`, `usage_by_model`,
    `usage_by_project`, from `state.json` and the database opened read-only.
  - Fixtures in `tests/fixtures/`; `examples/` has the JSONL totals, the backtest, and `scoped_replay` (hourly forecasts replayed from a database copy).
- `contrib/waybar/`: the waybar module entry and its CSS.
- `nix/`: the package (`claude-usage.nix`) and the home-manager module (`home-manager.nix`,
  `services.claude-usage`), exported by `flake.nix`.
- `flake.nix`, `rust-toolchain.toml`, `.envrc`: the dev shell and its toolchain.
- `AGENTS.md` (linked as `CLAUDE.md`), `STATUS.md`, `plans/`, `briefs/`: the working notes.
- `.claude/agents/`, `.claude/skills/reflect/`: the agent roles and `/reflect`.
- `workflow/`: the template these notes came from, kept as the reusable copy.
- `crates/claude-notify/`: notifications to the phone (milestone 3), one binary with `send`, `reachable`,
  `hook`, `mcp`, `install` and `uninstall`.
  - `src/config.rs`: `$XDG_CONFIG_HOME/claude-notify/config.toml` (`server`, `topic`, `token_file`, `phone`).
  - `src/ntfy.rs`: publishing in ntfy's JSON form, with action buttons; the token is redacted in `Debug`.
  - `src/reachability.rs`: the phone's state from `tailscale status --json`.
  - `src/hook.rs`: `claude-notify hook`, dispatching on `hook_event_name`; turn starts under the state dir.
  - `src/mcp.rs`: the `notify`, `reachable`, `ask` and `answer` tools, and the reply-topic polling.
  - `src/ask.rs`: publishing a question with its buttons.
  - `src/store.rs`: questions and answers in SQLite, shared by the server and the hooks.
  - `src/process.rs`: the Claude Code process a question belongs to (survives `/clear`).
  - `src/origin.rs`: host and project names for message titles.
  - `src/install.rs`: merging the hooks into Claude Code's `settings.json` and registering the MCP server.
- `nix/`: `claude-usage.nix` and `claude-notify.nix` (packages), `home-manager.nix` and
  `home-manager-notify.nix` (the modules `homeManagerModules.default` imports), `module-checks.nix` (flake
  checks evaluating the modules against stand-in options).
