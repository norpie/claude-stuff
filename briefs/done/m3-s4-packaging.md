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

16:00, worker, branch `worktree-m3-nix` (from `main` at 187890f).

**What exists.**

- `nix/claude-notify.nix`, like `claude-usage.nix` (`-p claude-notify` for build and tests), and
  `packages.claude-notify` in `flake.nix`. The crate's 114 tests run in the nix build and pass there; none is
  skipped (the stub ntfy binds 127.0.0.1, the tailscale tests use saved JSON, the fake `claude` is a
  `#!/bin/sh` script). `nix build .#claude-notify`:
  `/nix/store/6ddm7rqrwvzkli7xrsskrgh27j0q2k3z-claude-notify-0.1.0`.
- `nix/home-manager-notify.nix`: `services.claude-notify` with `enable`, `package`, `server` (no default),
  `topic` (default `claude`), `phone`, `tokenFile`, `replyTokenFile`, `longTurnSecs` (all three null by
  default; null keys are left out of the file, so the binary's defaults apply). It writes
  `xdg.configFile."claude-notify/config.toml"` with `pkgs.formats.toml` and adds the package to
  `home.packages`. The token options are strings, so only the paths reach the store. A relative token path
  resolves against `~/.config/claude-notify` (config.rs takes the config path's directory, and the path isn't
  canonicalised to the store).
- `flake.nix`: `homeManagerModules.claude-notify`; `default` is now `{ imports = [ claude-usage
  claude-notify ]; }`, so `services.claude-usage` keeps working as before. `nix/home-manager.nix` is
  unchanged. New `checks`: both packages (so their tests run) and `claude-notify-module` from
  `nix/module-checks.nix`, which evaluates `default` with `lib.evalModules` against stand-ins for
  `home.packages`, `xdg.configFile` and `systemd.user.services` (the flake has no home-manager input, and
  adding one would change `flake.lock`). It asserts that both packages land on `home.packages`,
  claude-usage's service is still defined and nothing is set when disabled, then parses the generated TOML
  with Python's `tomllib` for a full and a minimal config. `nix flake check`: `all checks passed!` (x86_64-linux;
  the other systems omitted as usual; `homeManagerModules` is an "unknown flake output" warning, as before).
- `claude-notify install [--settings <path>] [--no-mcp] [--dry-run]` (`src/install.rs`, `src/main.rs`):
  - Adds one group per event that doesn't already have a `claude-notify hook` command in any of its groups:
    `PostToolUse` with `"matcher": "*"`, `UserPromptSubmit`, `Notification`, `Stop`, each
    `{"type": "command", "command": "claude-notify hook", "timeout": 30}`. 30 s is above the hook's own worst
    case (Tailscale check 5 s plus a 4 s publish). Groups go after whatever the event already has.
  - The default settings path is `$CLAUDE_CONFIG_DIR/settings.json`, else `~/.claude/settings.json`. A
    missing or empty file counts as `{}`; invalid JSON, or `hooks`/an event of the wrong type, is an error
    and nothing is written. A symlink is edited through (its target is written).
  - Key order is kept: the crate now enables serde_json's `preserve_order` (adds `foldhash 0.2.0` to
    `Cargo.lock`; feature unification turns it on for claude-usage too, whose tests still pass). Output is
    2-space pretty JSON with a trailing newline, which is what Claude Code writes: install then uninstall on a
    copy of the real file gave back a byte-identical file.
  - Before a change, the old file is copied to `<file>.bak-<YYYYmmdd-HHMMSS>` (`-1`, `-2`... if taken); the
    new one is written to a temporary file in the same directory and renamed, with the old permissions. When
    nothing changes, nothing is written and no backup is made.
  - MCP: `--dry-run` prints `would run, unless claude mcp get claude-notify finds it: claude mcp add -s user
    claude-notify -- claude-notify mcp` and runs nothing at all; `--no-mcp` prints the command; otherwise
    `claude mcp get claude-notify` and, on a non-zero exit, `claude mcp add ...`.
  - It prints a note when the config file is missing.
- `claude-notify uninstall` (same flags): removes every hook whose command is exactly `claude-notify hook`
  (trimmed), then any group, event array and `hooks` object that removal left empty (an event that was
  already empty stays), and `claude mcp remove -s user claude-notify` when `claude mcp get` finds it.
- Pruning: `Store::prune(before)` deletes questions answered before the cutoff or whose deadline passed
  before it. The MCP `ask` calls it with now minus 7 days before sending; a failure there logs to stderr and
  doesn't stop the question.

**Checks on `claude mcp get`** (Claude Code 2.1.332, run with `CLAUDE_CONFIG_DIR` set to a scratch
directory, so `~/.claude.json` wasn't read or written; its mtime was unchanged): a missing server exits 1
(`No MCP server named "claude-notify"`). With a user-scope entry written into the scratch `.claude.json` by
hand, it exits 0 even though the server failed to connect. `claude mcp get` does try to start the server to
report its status, so on a machine where it's registered, install briefly starts a `claude-notify mcp`.
`claude mcp add` was never run.

**Dry run against a copy of the real `~/.claude/settings.json`** (nix build binary, `--dry-run --no-mcp`;
the copy's sha256 was the same before and after). The real file already has `Notification`, `Stop`,
`UserPromptSubmit`, `SessionStart` and `SessionEnd` hooks; ours would go beside them:

```
settings.json: would add PostToolUse hook `claude-notify hook`
settings.json: would add UserPromptSubmit hook `claude-notify hook`
settings.json: would add Notification hook `claude-notify hook`
settings.json: would add Stop hook `claude-notify hook`
would run, unless `claude mcp get claude-notify` finds it: claude mcp add -s user claude-notify -- claude-notify mcp
```

On a second copy, without `--dry-run`: install added the four and made one backup, a second install said
`the hooks are already there` and wrote nothing, and uninstall gave back a file byte-identical to the
original.

**Tests.** 15 new (114 in the crate, 267 in the workspace): `tests/install.rs` (into `{}`; other keys, hooks
and key order kept, including another `Stop` hook; twice changes nothing; an existing entry in another
group counts; uninstall gives back the original, also from `{}`; only events it emptied are dropped; wrong
shapes refused; through the binary with a fake `claude` on `PATH`: a missing file at the default path
(`HOME` set to a temp dir) with `mcp get` then `mcp add`, again with only `mcp get`, then uninstall with
`mcp remove`; an empty file with its backup and kept 0600 mode; a file with other hooks twice and uninstall
with two backups; `--dry-run` writes and runs nothing, also for a missing file; invalid JSON untouched; a
symlink), `tests/store.rs` and `tests/ask.rs` (pruning). Lint clean; `nix develop -c cargo nextest run
--workspace`: 267 passed.

Processes: the only ones started were the two `claude mcp get` runs (exited by themselves) and the
binaries under test; `pgrep -x claude-notify` finds nothing.

**Open.**
- The lead's part: `~/repos/nix` sets `services.claude-notify` (server, phone, the two token files) and the
  user runs `claude-notify install` on jupiter and mars. Nothing here checks the module against the real
  home-manager; the stand-in only covers the three options it sets.
- `nix flake check` only built x86_64-linux.
- `docs/code.md` doesn't list `install.rs` or the new nix files yet (not in this brief's files).
