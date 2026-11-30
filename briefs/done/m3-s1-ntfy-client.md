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

14:43, worker, branch `worktree-m3-ntfy`.

**What exists.** `crates/claude-notify`: library modules `config`, `ntfy` and `reachability`, and a binary
with `send` and `reachable` (`--config` global, `--json` on both). `toml = "1"` (default features off, `std`,
`serde`, `parse`) added to `[workspace.dependencies]`.

- `config`: `Config::load(path)` / `Config::parse(text, path)`. `server` is required and must start with
  `http://` or `https://`; `topic` defaults to `claude`; `token_file` is read at load time, trimmed, and a
  relative one resolves against the config file's directory; `phone` is optional. Unknown keys are an error
  (`deny_unknown_fields`), so a typo isn't silently ignored. Every error names the config file and the key.
- `ntfy`: `Message` (title, body, priority, tags, click, actions), `Action::{View, Http}` serialised as ntfy
  expects (`"action": "http"`, ...), `publish(server, topic, Option<&Token>, &Message) -> Published` (id, time,
  topic from the server's answer). JSON form, `POST <server>/`. `Token`'s `Debug` is redacted and no error
  includes it. 401/403 become `NtfyError::Unauthorized`; a priority outside 1-5 is refused before sending.
- `reachability`: `from_status_json(json, phone)` (pure, tested on fixtures) and `check(Option<&str>)`, which
  runs `tailscale status --json` with a 5 s timeout. `Reachability` serialises as
  `{"state": "online" | "offline" | "unknown", "last_seen"?, "reason"?}`.

**Found on the way.**
- The phone's `HostName` is `Cepheus` (capital C); its `DNSName` is `cepheus.<tailnet>.ts.net.`. The match is
  case-insensitive against `HostName` or the first label of `DNSName`, so `phone = "cepheus"` works.
- `Self.LastSeen` is the zero time `0001-01-01T00:00:00Z`; any such value is treated as no last-seen time.
- A `BackendState` other than `Running` gives `Unknown` ("tailscale is Stopped"), since peers' `Online` means
  nothing then. Should two peers share the name, an online one wins, else the most recently seen.
- `send` publishes first and checks reachability after, so a slow `tailscale` never delays the message.
- `--title` is optional on `send` (ntfy falls back to the topic name), a small loosening of the brief's usage.

**Tests.** 29 in `crates/claude-notify/tests/`: `ntfy.rs` (stub server: `POST /`, the exact JSON including an
`http` action, the bearer header, no header without a token, 403, 429 with body, priority 6, connection
refused), `reachability.rs` (offline with last seen, online, host name case, DNS label, zero and missing
`LastSeen`, Self not matched, unknown peer, no peers, backend stopped, bad JSON, duplicate names, no phone
configured, JSON shape), `config.rs` (all fields, defaults, token redacted, missing `server`, no scheme,
unknown key, missing token file, missing config file). The fixture `tests/fixtures/tailscale-status.json` has
only jupiter, mars and Cepheus, with fake keys, IDs, IPs, user ID and tailnet name. Lint clean;
`cargo nextest run --workspace`: 182 passed.

**Live run (14:42) against a local ntfy 2.38.1** (`ntfy serve --listen-http 127.0.0.1:28586` with
`NTFY_AUTH_DEFAULT_ACCESS=deny-all`, an admin user and a token from `ntfy token add`; stopped by PID after):

```
$ claude-notify --config config.toml send --title "Stage 1 test" --priority 4 --tag robot --click https://example.com "jupiter: claude-notify live run"
sent mgOMkffmPXuy to claude
phone cepheus: offline, last seen 2026-11-20 23:31 (9d ago)
$ claude-notify --config config-notoken.toml send "no token"
Error: ntfy refused the token or its access to the topic (HTTP 403)
$ curl -H "Authorization: Bearer <token>" 'http://127.0.0.1:28586/claude/json?poll=1'
{"id":"mgOMkffmPXuy",...,"topic":"claude","title":"Stage 1 test","message":"jupiter: claude-notify live run","priority":4,"tags":["robot"],"click":"https://example.com"}
{"id":"w4wEhDn0OOSX",...,"topic":"claude","message":"second message"}
```

The 403 message blamed a token when none was sent; it now reads "ntfy refused access to the topic (HTTP 403);
check `token_file` and the token's permissions". The same server accepted the `actions` JSON the serialiser
produces (an `http` action with headers, body and `clear`, and a `view` action) and echoed both back, so
stage 3's buttons should go through as built.

**`claude-notify reachable` on jupiter (Tailscale 1.104.7), 14:42:**

```
phone cepheus: offline, last seen 2026-11-20 23:31 (9d ago)
$ claude-notify reachable --json
{ "phone": "cepheus", "reachability": { "state": "offline", "last_seen": "2026-11-20T22:31:41.1Z" } }
```

**Open.**
- The phone check (a message arriving on it, at home and away) is for the lead with the user. The phone has
  been offline on the tailnet since 2026-11-20, so Tailscale needs turning back on there first.
- Whether `cepheus` is the phone is still for the user to confirm; it is only a config value.
- No config file exists on jupiter yet; stage 4 writes it through nix. To try it by hand before then, write
  `~/.config/claude-notify/config.toml` with `server` and `phone`.
