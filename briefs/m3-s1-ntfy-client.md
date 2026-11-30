# Brief: milestone 3 stage 1, `claude-notify` crate, ntfy client and reachability

Role: worker. Branch: `worktree-m3-ntfy` from `main`. Files it may touch: everything under
`crates/claude-notify/` (new), the root `Cargo.toml` only to add workspace dependencies, and this brief.
Nothing in `crates/claude-usage/`.

## The symptom

What has to exist at the end: a new crate `crates/claude-notify` (one binary, `claude-notify`) that publishes
to an ntfy server and reports whether the phone is reachable over Tailscale, with `send` and `reachable`
subcommands for trying it by hand. Context is in `plans/MILESTONE3.md` (decisions 1–4, the Design section,
stage 1). Later stages add `hook` and `mcp` subcommands and a SQLite store to the same crate, so keep the
ntfy client and the reachability check as library modules the binary calls, not code inside `main`.

## The evidence

- ntfy publishing: `POST <server>/<topic>` with the body as the message, or `POST <server>/` with a JSON
  object (`topic`, `message`, `title`, `priority` 1–5, `tags`, `click`, `actions`). Prefer the JSON form,
  since stage 3 needs `actions` (`http` action buttons). Auth with `Authorization: Bearer <token>`. Docs:
  https://docs.ntfy.sh/publish/. Never print or log the token.
- A local ntfy for trying it: `nix run nixpkgs#ntfy-sh -- serve --listen-http 127.0.0.1:<port>` (pick a
  free port; stop it by PID afterwards). Reading a topic back: `GET <server>/<topic>/json?poll=1`.
- Tailscale: `tailscale status --json` works on jupiter without root. `.Peer` is a map of peers with
  `HostName`, `DNSName`, `OS`, `Online` and `LastSeen`; `.Self` is this machine. The phone is probably the
  Android peer `cepheus` (last seen 9 days ago when checked, so offline now); the user hasn't confirmed that,
  so it is a config value, not a constant. If you save a fixture from real output, keep only jupiter, mars
  and cepheus and replace keys, IPs and IDs with fake ones: the tailnet has other people's devices.
- Workspace dependencies already available: anyhow, clap, jiff, serde, serde_json, ureq 3 (json),
  tempfile (dev). A TOML parser (`toml`) will need adding to `[workspace.dependencies]`.
- Crate setup rules are in `CLAUDE.md` (Rust section): `edition.workspace = true`, `[lints] workspace = true`.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- Config from `$XDG_CONFIG_HOME/claude-notify/config.toml` (overridable with `--config`): `server` URL,
  `topic` (default `claude`), `token_file` (optional path holding the access token, so nix can point it at a
  secret), `phone` (the Tailscale host name, optional). A missing file or field gives a clear error naming it.
- A `Message` type (title, body, priority, tags, click, actions) and a publish function taking the config's
  server and token, so tests can point it at a local stub HTTP server.
- Reachability: `Online`, `Offline { last_seen }` or `Unknown` (no `phone` configured, `tailscale` missing or
  failing, peer not found), parsed from the JSON separately from running the command so it can be tested on
  fixtures.
- `claude-notify send --title ... [--priority N] [--tag ...] [--click URL] <body>` publishes and prints the
  reachability after; `claude-notify reachable` prints it alone. `--json` on both.
- Tests: publishing against a stub server (the request's path, JSON and auth header); reachability for each
  case on fixtures; config parsing with and without optional fields. Lint and
  `nix develop -c cargo nextest run --workspace` pass.
- In Findings: one `send` against a local ntfy with the message read back from the topic, and the output of
  `claude-notify reachable` on jupiter. The phone check (a message arriving on it) is done by the lead with
  the user afterwards.

## Findings
