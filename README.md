# Personal Claude Code Setup

> This repo contains my personal preferences in how I use CC and any other apps that may be of use.

## Tools

`crates/` is a Rust workspace, packaged with nix (`nix/`, home-manager modules for both):

- `claude-usage`: a daemon that records Claude plan usage and predicts when each limit runs out, with a waybar
  module, an MCP server (`usage_now`, `usage_history`, `usage_by_model`, `usage_by_project`), and a window with
  the usage history (`claude-usage-app`, opened by a click on the module; Linux only).
- `claude-notify`: notifications and questions from Claude Code sessions to the phone through a self-hosted
  ntfy, with hooks and an MCP server (`notify`, `reachable`, `ask`, `answer`).

`docs/code.md` says where things are in the code.

## Mods

`plugins/self-compact`: a `context` tool for its own context size, a `rename` tool that names the session, and a
`compact` tool the model calls to compact its own session; the compaction runs once
its turn ends, and the session then continues. Install it with
`/plugin install self-compact --marketplace norpie/claude-stuff`, or from a clone with
`claude plugin marketplace add <clone>` and `claude plugin install self-compact@claude-stuff`, which reads the
plugin straight from the clone.
