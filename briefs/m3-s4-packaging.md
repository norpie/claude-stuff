# Brief: milestone 3 stage 4 (this repo's part), nix packaging and `claude-notify install`

Role: worker. Branch: `worktree-m3-nix` from `main`. Files it may touch: everything under
`crates/claude-notify/`, `nix/` (new files, and `nix/home-manager.nix` only as described below), `flake.nix`,
`Cargo.lock`, and this brief. Not `~/repos/nix`: the lead writes that part. Not `~/.claude/settings.json`,
`~/.claude.json` or any real Claude Code config: test `install` against temporary files only.

## The symptom

What has to exist at the end: the flake builds `claude-notify`; a home-manager option set writes its config
and puts it on `PATH`; `claude-notify install` registers the hooks and the MCP server for the user on a
machine, idempotently. Context: `plans/MILESTONE3.md`, stage 4 and the log for stages 1–3 (which hooks are
needed: PostToolUse on every tool, UserPromptSubmit, Notification, Stop).

## The evidence

- `nix/claude-usage.nix`, `nix/home-manager.nix` and `flake.nix` package `claude-usage` the same way; follow
  them. `~/repos/nix` imports `homeManagerModules.default` from this flake (input `claude-stuff`) and sets
  `services.claude-usage`, so `default` must keep providing that while adding the new options.
- Secrets in `~/repos/nix` are plain files outside the store, written by hand (the user's convention). The
  ntfy tokens will be files like `~/.config/claude-notify/token` and `.../reply-token`, so the module takes
  their paths as strings, never their contents.
- `~/.claude/settings.json` is a plain file the user and Claude Code both edit (not managed by nix), so the
  hooks can't be written by home-manager. Its hook format:
  `{"hooks": {"<Event>": [{"matcher": "*", "hooks": [{"type": "command", "command": "..."}]}]}}` (matcher
  only for tool events). The `claude-usage` MCP server was registered with
  `claude mcp add -s user claude-usage -- claude-usage mcp`.
- The permanent server will be `https://jupiter.tail9cc75d.ts.net:2587` (nginx with the Tailscale cert in
  front of ntfy, as `qbittorrent.nix` does in `~/repos/nix`). That's only an example value here.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- `nix/claude-notify.nix` and `packages.claude-notify` in `flake.nix`; `nix build .#claude-notify` works
  and its tests pass in the build (or are skipped there with a reason, as `claude-usage.nix` does if it does).
- `homeManagerModules.claude-notify` with `services.claude-notify`: `enable`, `package`, `server`, `topic`,
  `phone`, `tokenFile`, `replyTokenFile`, `longTurnSecs` (null means the binary's default). It writes
  `$XDG_CONFIG_HOME/claude-notify/config.toml` and adds the package to `home.packages`. `default` imports
  both modules, so the existing `services.claude-usage` config keeps working unchanged.
- `claude-notify install`: merges the four hook entries, each running `claude-notify hook` by name (on
  `PATH`, so updates don't leave a stale store path), into the settings file (default
  `~/.claude/settings.json`, `--settings <path>` to override), keeping every other key and hook; running it
  twice changes nothing; it writes a backup next to the file before changing it and prints what it changed.
  Then it registers the MCP server by running `claude mcp add -s user claude-notify -- claude-notify mcp`
  unless it's already listed (`claude mcp get claude-notify`), or with `--no-mcp` prints that command
  instead. `--dry-run` prints the changes and writes nothing. `claude-notify uninstall` removes exactly
  what `install` added.
- Old questions: pruned when `ask` runs, anything settled or expired over 7 days ago.
- Tests: install into an empty file, a missing file, a file with other hooks (kept, including another hook on
  the same event), twice (no change), uninstall; the module evaluates (`nix flake check` or a small
  evaluation test, whatever this flake already does); pruning. Lint and
  `nix develop -c cargo nextest run --workspace` pass.
- In Findings: `nix build .#claude-notify` output path, `nix flake check` result, and a `--dry-run` against
  a copy of the real `~/.claude/settings.json` (copy it into your scratch dir; never write the original),
  showing only the hook lines.

## Findings
