# Brief: `hub` stage 2, clients over TLS with pairing and rotating tokens

Role: worker (large stage: spec by the worker, code by a chore). Branch: `worktree-hub-s2-clients` from `main`.
Files it may touch: `crates/claude-hub/`, `plugins/hub/` (only if the mod's side must change), and in the root
`Cargo.toml` only new entries under `[workspace.dependencies]`, plus `Cargo.lock`. Not `crates/claude-app/`
(app stage 2 builds on this next), not `docs/code.md`, `STATUS.md` or `plans/` (the lead's: report the lines).

## The symptom

What has to exist at the end: stage 2 of `plans/hub.md`, decisions 2, 3, 4 and 7 there.

- **TLS.** The client WebSocket is served over TLS with a self-signed certificate the hub makes on first start
  and keeps (in its state dir, such as `$XDG_STATE_HOME/claude-hub/`). Clients trust it by its fingerprint, not
  by name or a CA. The listener must be reachable over the LAN and Tailscale; nothing reaches the hub's data
  without TLS and a valid token. The mod's Unix socket stays as it is.
- **Pairing.** `claude-hub pair` (talking to the running daemon, for instance over a local admin endpoint on a
  Unix socket, so the daemon owns all credential state) makes a one-time pairing code that expires after a few
  minutes, and prints a QR code in the terminal plus the same payload as text. The payload carries the hub's
  addresses in priority order, the certificate fingerprint, the code and the hub's id and machine name. Its
  format is documented in the crate, since the app parses it next.
- **Addresses.** From the hub's config if set, else detected: LAN addresses and the Tailscale name and address
  when Tailscale runs. The user wants to put both LAN and Tailscale in, in their order.
- **Tokens.** Pairing gives the client a per-device refresh token; each connect replaces it with a new one.
  Losing the connection between issuing a new token and the client saving it must not lock the client out
  (for instance: the old token stays valid until the new one is first used). The hub stores only hashes.
  `claude-hub clients` lists devices (name, paired at, last seen, last address) and revokes one; a revoked
  device's connection is closed and its next connect fails.
- **Catch-up.** A reconnecting client sends the last event number it saw; the hub replays from its buffer
  (`State::events_since`, already in stage 1) or sends a fresh snapshot when that number has left the buffer.
- **Client library.** The client side (connect over pinned TLS, try the addresses as decision 2 says, pair,
  rotate and save the token, reconnect with catch-up) is in the `claude_hub` library, so the app's Rust side
  reuses it in `app` stage 2. It must cross-compile for `aarch64-linux-android`: prefer rustls with the `ring`
  provider over `aws-lc-rs`, and keep server-only dependencies (axum, the QR code) behind a feature or out of
  the client's path. Check with `cargo check --target aarch64-linux-android` in `nix develop .#android`.
- **`claude-hub watch`** becomes a real client: pairs from the payload text, keeps its token in a file, and
  reconnects with catch-up.

## The evidence

- Stage 1 and its findings: `briefs/done/hub-s1-read-side.md`; the code in `crates/claude-hub/`
  (`docs/code.md` lists the files). The client side is already its own axum router in `src/server.rs`.
- The probe's design notes: `investigations/APP_HUB.md`.
- The Android build of the app: `briefs/done/app-s1-android.md`, `nix/android-shell.nix`.

## What was ruled out, and how

- A CA or Let's Encrypt certificate: the user chose a self-signed certificate pinned through the QR code
  (decision 3).
- Plain WebSocket off localhost: not wanted; encrypted on every route, LAN included.

## What a good answer looks like

The stage's exit: `watch` pairs from the payload `claude-hub pair` printed, connects over TLS by a non-localhost
address (the LAN address, and Tailscale's if it's up), reconnects with a new token each time and catches up
without a fresh snapshot after a short drop, and fails once `claude-hub clients` revokes it. A pairing code
can't be used twice or after it expires; a client presenting a different certificate fingerprint is refused by
the client library. Tests cover the token rotation (including the lost-reply case), revocation, code expiry,
catch-up versus snapshot, and the address order, without the network where possible. Lint and tests pass, and
the client library checks for Android. Record what you ran and saw under Findings, with the payload format.

Write the spec into Steps first (numbered steps, files each may touch, the check that ends each), commit it,
then run one `chore` through the steps as `.claude/agents/worker.md` describes.

## Steps

Written by the worker, 2026-12-03 18:15, from the code at fd9dbcb. The chore does steps 1 to 5, one per message,
on branch `worktree-hub-s2-clients` (rebase onto it first); the worker reviews each and does step 6 (the live
check) itself. Every step ends with the lint and the tests passing (`CLAUDE.md`'s commands) and one commit or a
few, `feat(hub): ...` style, with explicit paths.

### Design the steps share

- **Features.** `claude-hub` gets `default = ["server"]`. Without it the library is the client part only:
  `protocol`, `pairing`, `client`. With it: `state`, `title`, `server` (and its new modules), `watch`, and the
  binary (`[[bin]] required-features = ["server"]`). Server-only dependencies (axum, rcgen, qrcode, if-addrs,
  clap, jiff, toml) are optional and named in `server`. TLS is rustls 0.23 with the `ring` provider everywhere,
  never `aws-lc-rs`: `rustls = { default-features = false, features = ["ring", "std", "tls12"] }`,
  `tokio-rustls = { version = "0.26", default-features = false, features = ["ring", "tls12"] }`,
  `rcgen = { version = "0.14", default-features = false, features = ["crypto", "ring"] }`, `ring = "0.17"`
  (SHA-256 and random bytes), `qrcode = { version = "0.15", default-features = false }`, `if-addrs = "0.15"`.
  `cargo tree -p claude-hub -e normal | grep aws` stays empty.
- **State dir.** `--state-dir`, else `$XDG_STATE_HOME/claude-hub`, else `~/.local/state/claude-hub`; made 0700.
  It holds `hub-id` (16 random hex chars, made once), `cert.der` and `key.der` (the key 0600) and
  `clients.json` (0600). Files are written to a temp name in the same dir and renamed.
- **Hub identity.** `HubInfo.hub_id` becomes the persistent id from `hub-id` (the one in the pairing payload);
  a new `HubInfo.run_id` is random per start (what `hub_id` was), so a client can tell a restarted hub.
- **Certificate.** Self-signed, ECDSA P-256 (rcgen's default key), CN `claude-hub <machine>`, made on first
  start and reused after. Its **fingerprint** is the SHA-256 of the certificate's DER, written as 64 lowercase
  hex characters. The client trusts exactly that certificate: its verifier compares the end-entity
  certificate's fingerprint with the pin and ignores names, CAs and dates, but still checks the handshake
  signatures (rustls' `verify_tls12_signature`/`verify_tls13_signature` with the ring provider's algorithms).
- **Client protocol.** One WebSocket at `/ws`, TLS only (no plain listener any more). Default listen
  `0.0.0.0:47810`. Text frames of JSON. The client speaks first; the hub sends nothing before a valid first
  message, and closes a connection that sends none within 10 s. New types in `protocol.rs`:
  - `ClientMsg` (tagged as the others): `Pair { code, name }` (name: the device's, as the user will see it in
    `clients`) or `Auth { token, resume: Option<Resume> }`. `Resume { run_id, seq }`: the last event the client
    saw, from the hub run it saw it in.
  - New `ServerMsg` variants: `Welcome { device_id, token, hub: HubInfo }` (answers both; `token` is the one to
    use next time), `Resumed { from_seq, seq }` (the catch-up follows: the events after `from_seq` up to `seq`,
    as ordinary `Event` messages, then live events), and `Refused { reason }` (`bad_code`, `bad_token`,
    `revoked`, `bad_message`), after which the hub closes.
  - After `Welcome`: when `resume` names this run and `State::events_since(seq)` is `Some`, `Resumed` and the
    events; otherwise a `Snapshot`. The replay and the subscription to the broadcast are taken under one state
    lock, so nothing is lost or doubled between them.
- **Tokens.** A token is 32 random bytes as 64 hex chars; a pairing code 16 characters of lowercase base32
  (80 bits). The hub stores only SHA-256 hashes of tokens. Each device has `current` and `pending` hashes:
  - pairing makes the device with `current` = the new token's hash, no `pending`;
  - `Auth` with the `pending` token: `pending` becomes `current` (the old `current` stops working), and a new
    `pending` is issued;
  - `Auth` with the `current` token: the reply with the last `pending` was lost or not saved; a new `pending`
    replaces it;
  - anything else: `Refused { bad_token }` after a 1 s delay.
  So a lost `Welcome` never locks the client out: its saved token is still `current` or `pending`.
- **Pairing codes** live in the hub's memory only, are single-use (spent on first presentation, right or not
  in the rest), and expire after `--ttl` (default 300 s). A lost `Welcome` on pairing leaves a device with no
  client: the user revokes it and pairs again.
- **Devices** in `clients.json`: `id` (16 random hex), `name`, `paired_ms`, `last_seen_ms`, `last_addr`,
  `current`, `pending`. `last_seen_ms` and `last_addr` change on each connect and on disconnect.
- **Revocation** removes the device from the file; its open connections get `Refused { revoked }` and are
  closed within a second (each authenticated connection holds a `tokio::sync::watch` or oneshot receiver
  registered under its device id in the shared state).
- **Admin**: on the same Unix socket as the mod (the "local socket"), under `/admin/`: `POST /admin/pair
  { ttl_s: Option }` → `{ payload, code, expires_ms }`; `GET /admin/clients` → `{ clients: [ { id, name,
  paired_ms, last_seen_ms, last_addr, connected: u32 } ] }` (no hashes); `POST /admin/revoke { id }` →
  `{ revoked: bool }`. The CLI's `pair` and `clients` talk to these; the daemon owns all credential state.
- **Addresses** (host and port strings, IPv6 in brackets): from `--address` (repeatable) or the config file's
  `addresses`, in the user's order; an address without a port gets the listen port. With none configured,
  detected: the private IPv4 addresses (10/8, 172.16/12, 192.168/16) of interfaces that are up, skipping
  loopback and interfaces named `docker*`, `br-*`, `veth*`, `virbr*`, `tailscale*`, in interface order; then,
  when `tailscale status --json` answers within 2 s, `Self.DNSName` (trailing dot dropped) and the first IPv4
  of `Self.TailscaleIPs`. Detection runs at each `pair`, so the payload follows the network.
- **Config file** `--config`, else `$XDG_CONFIG_HOME/claude-hub/config.toml` (else `~/.config/...`), optional:
  `listen`, `machine`, `addresses = [...]`, `state_dir`. Flags override it.
- **Address racing** (decision 2): start the first address; while none has connected, start the next every
  300 ms. A success is taken at once when every earlier address has failed; otherwise it waits up to 300 ms
  more for an earlier one, then takes the earliest success. Each attempt has 5 s for TCP, TLS and the WebSocket
  upgrade. Only the winner sends a `ClientMsg` (a token must never go out on two connections); the rest are
  dropped. The race is a generic function over a connect closure so it is tested with fakes and paused time.

### The pairing payload (format, documented in `pairing.rs`)

A URI, so a phone camera can hand it to the app:

    claude-hub://pair?v=1&id=<hub id>&m=<machine>&fp=<fingerprint>&c=<code>&a=<address>&a=<address>...

`v` is 1. `id` the hub id, `m` its machine name, `fp` the certificate's SHA-256 as 64 lowercase hex, `c` the
pairing code, and one `a` per address in priority order (`host:port`, IPv6 as `[addr]:port`). Values are
percent-encoded (everything but `A-Z a-z 0-9 - . _ ~`). A parser ignores parameters it doesn't know and refuses
a missing `id`, `fp`, `c` or `a`, a `v` other than 1, or a malformed `fp`.

### 1. Protocol, the pairing payload, the feature split

Files: `crates/claude-hub/Cargo.toml`, `src/lib.rs`, `src/protocol.rs`, `src/pairing.rs` (new), `src/state.rs`,
`src/server.rs`, `src/watch.rs`, `src/main.rs` (only as the new `HubInfo` field and the features need), root
`Cargo.toml` (new `[workspace.dependencies]` entries only), `Cargo.lock`.

- The feature split above (with the dependencies this step needs; later steps add theirs).
- `ClientMsg`, `Resume`, the new `ServerMsg` variants and `HubInfo.run_id`, as above. The server still sends
  only what it did; `hub_id` stays random until step 2 persists it.
- `pairing.rs`: `Pairing { hub_id, machine, addresses: Vec<String>, fingerprint: Fingerprint, code }`,
  `Pairing::to_uri()`, `Pairing::parse(&str) -> Result<Pairing, PairingError>`; `Fingerprint([u8; 32])` with
  `Display`/`FromStr` as hex and serde as that string; the format's doc comment as above.
- Check: tests for `ClientMsg`/the new `ServerMsg` round-trips; the payload: round-trip with an IPv6 address
  and a machine name needing escapes, a hand-written URI parsed, each refusal named above, unknown parameters
  ignored, address order kept. `cargo check -p claude-hub --lib --no-default-features` passes. Lint and tests.

### 2. The hub's credentials: certificate, devices, addresses

Files: `crates/claude-hub/src/server/` (turn `server.rs` into `server/mod.rs` and add `tls.rs`,
`devices.rs`, `addresses.rs`, `config.rs`), `src/lib.rs`, `crates/claude-hub/Cargo.toml`, root `Cargo.toml`,
`Cargo.lock`. No change to how `serve` listens yet.

- `tls.rs`: `HubKeys::load_or_create(state_dir, machine)` → the hub id, certificate, key and fingerprint
  (made on first call, read back after); a `rustls::ServerConfig` from them.
- `devices.rs`: the token and code rules above as plain logic over a `Devices` value with no I/O and no clock
  (every method takes `now_ms`; random bytes come from a `ring::rand::SecureRandom` passed in or held, so
  tests can use the system one and check outcomes): `new_code(ttl, now) -> (code, expires_ms)`,
  `pair(code, name, addr, now) -> Result<(device_id, token), Refusal>`, `auth(token, addr, now) ->
  Result<(device_id, token), Refusal>`, `seen(device_id, addr, now)`, `revoke(id) -> bool`, `list()`;
  `load(path)`/`save(path)` for `clients.json`.
- `addresses.rs`: the ordering above as a pure function from (configured list, listen port, interfaces as
  `(name, IpAddr, up)`, Tailscale status JSON text or none) to the address list, plus the thin functions that
  read the interfaces (if-addrs) and run `tailscale status --json`.
- `config.rs`: the config file (toml) and the state dir and config path defaults.
- Check: tests for: a code works once and not after its TTL, nor twice, nor a made-up one; rotation: pending
  promotes and kills the old current; the lost reply (auth with current twice) keeps working and the last
  pending is the only pending; an old token after promotion is refused; revoke makes both tokens fail; the
  saved file has no token text in it (only hashes) and loads back equal; `HubKeys` made twice in one dir gives
  the same fingerprint and hub id, and the fingerprint is the SHA-256 of `cert.der`; addresses: configured
  order kept and ports added, IPv6 bracketed, detection skips loopback, docker and public addresses, Tailscale
  name then IP after the LAN, none when Tailscale's JSON is absent or garbled. Lint and tests.

### 3. The client library

Files: `crates/claude-hub/src/client.rs` (new, in the library without `server`), `src/lib.rs`,
`crates/claude-hub/Cargo.toml`, root `Cargo.toml`, `Cargo.lock`.

- `PinnedVerifier` (the verifier above) and `client_config(fingerprint) -> rustls::ClientConfig`.
- `race(addresses, stagger, grace, connect)` as above, generic over the connect closure's output.
- `connect_one(address, fingerprint)`: TCP, TLS (server name: the host as a DNS name or IP; the verifier
  ignores it), then the WebSocket upgrade with `tokio_tungstenite::client_async` to `wss://<address>/ws` over
  that stream (tokio-tungstenite with no TLS feature of its own).
- `Credentials { hub_id, machine, addresses, fingerprint, device_id, token }` (serde), with `load(path)` and
  `save(path)` (temp file, fsync, rename, 0600).
- `pair(&Pairing, name) -> Result<(Credentials, Connection)>` and a `Client`: `Client::new(credentials, save:
  impl FnMut(&Credentials) -> anyhow::Result<()> + Send)` with `async fn next(&mut self) -> Update`, where
  `Update` is `Connected { address }`, `Message(ServerMsg)`, `Disconnected { error, retry_in }` or
  `Refused { reason }` (final: `next` keeps returning it). `Client` connects by the race, sends `Auth` with its
  token and its `Resume` (none on the first connect), and on `Welcome` calls `save` with the new token before
  passing anything on (a failed save is a `Disconnected`). It keeps `Resume` from the messages it passes on
  (run id from `Welcome`, seq from `Snapshot`, `Resumed` and `Event`), reconnects after 1 s doubling to 30 s,
  and has `disconnect()` to drop the connection now (the next `next` reconnects at once; for tests and
  `watch`). A client built from `pair` starts connected.
- Check: tests (no network or loopback only): `race` under `tokio::time::pause` with fake connectors (first
  wins when it answers; second taken when the first hangs; earliest success kept within the grace; a later
  success not waited past the grace; all fail gives every error); the verifier against a loopback TLS server
  using an rcgen certificate (dev-dependency): the pinned one connects, another certificate is refused, a
  wrong name still connects; `Credentials` save/load round-trip and 0600.
  `cargo check -p claude-hub --lib --no-default-features` and, for Android, `nix develop .#android -c cargo
  check -p claude-hub --lib --no-default-features --target aarch64-linux-android` (set
  `CC_aarch64_linux_android`/`AR_aarch64_linux_android` to the NDK's clang and llvm-ar if ring's build needs
  them, and write down what it took). Lint and tests.

### 4. The hub serves clients over TLS

Files: `crates/claude-hub/src/server/` (all), `src/main.rs` (the `serve` options), `crates/claude-hub/tests/serve.rs`,
`crates/claude-hub/Cargo.toml`, root `Cargo.toml`, `Cargo.lock`.

- The client side becomes: a TCP accept loop; each connection in its own task does the TLS handshake (10 s
  limit), then `tokio_tungstenite::accept_hdr_async` (path must be `/ws`), then the client protocol above.
  axum stays for the local socket only.
- `Config` gains the state dir, the configured addresses and the pairing TTL; `serve` loads `HubKeys` and the
  devices, and the `Handle` gives the fingerprint and hub id too (for tests). `serve` gets `--state-dir`,
  `--address` (repeatable), `--config`, and the listen default `0.0.0.0:47810`.
- The admin routes on the local socket, as above.
- stderr lines: listening address with the fingerprint; paired (device name and id); client connected (short
  device id, name, address, resumed from N or snapshot); refused (reason, address); revoked; client gone.
- Check: `tests/serve.rs` reworked to go through the client library (and raw `ClientMsg` where it must): the
  old checks still pass over TLS; pair through `/admin/pair`, connect, get `Welcome` then `Snapshot`; three
  reconnects each save a different token, and an older one is then refused; a lost `Welcome` (connect with the
  token, drop before saving, connect again with the same token) still works; the same code twice and an expired
  one (TTL 1 s) refused; revoke closes the open connection with `Refused { revoked }` and the next connect is
  refused; resume after a few events gives `Resumed` and exactly the missed events, resume with another
  `run_id` gives a `Snapshot`, and resume with a seq past the buffer gives a `Snapshot`; a client pinned to
  another fingerprint can't connect; a connection that sends nothing gets nothing and is closed;
  `/admin/clients` shows the device with its last address. Lint and tests.

### 5. The CLI: `pair`, `clients`, `watch`

Files: `crates/claude-hub/src/main.rs`, `src/watch.rs`, `src/server/` (a small admin client for the CLI, if it
lives there), `crates/claude-hub/Cargo.toml`, root `Cargo.toml`, `Cargo.lock`.

- `claude-hub pair [--mod-socket] [--ttl SECS]`: asks the daemon, prints the QR code of the payload
  (`qrcode`'s unicode `Dense1x2` renderer with a quiet zone, dark on light), then the payload text and the
  expiry time.
- `claude-hub clients [--mod-socket]` lists (short id, name, paired, last seen, last address, connected now)
  and `claude-hub clients revoke <id, unique id prefix or exact name>`.
- `claude-hub watch [--pair <payload>] [--credentials FILE] [--name NAME] [--json]`: with `--pair`, pairs
  (name defaults to `watch@<host>`) and saves to the credentials file (default
  `$XDG_STATE_HOME/claude-hub/watch.json`); without, loads it. Then runs a `Client`, printing as now plus one
  line per `Connected` (address), `Resumed` (from and to seq, count), `Disconnected` (error, retry) and
  `Refused` (then exits non-zero). SIGUSR1 calls `disconnect()`, for checking catch-up by hand.
- Check: unit tests for the `clients` table and the new watch lines; a test that the QR text for a sample
  payload is non-empty and square-ish. By hand: `serve` on a temp socket and state dir with `--address
  127.0.0.1`, `pair`, `watch --pair '<payload>'`, a `curl --unix-socket` hello and batch, `kill -USR1` the
  watch (it must say resumed, not print a snapshot), `clients`, `clients revoke`, and the watch's refusal;
  paste the output into the report. Stop every process by PID. Lint and tests.

### 6. The live check (worker)

A hub on the real LAN address (and Tailscale's if it runs) with a temp state dir and local socket, `pair`, and
`watch --pair` with the printed payload's text, connecting by a non-localhost address, logging to a file. A
live `claude` session with the mod (as stage 1's check) so events flow. Pass: the watch connects over TLS by
the first reachable address; each SIGUSR1 reconnects with a new token (the credentials file changes) and
resumes without a snapshot; after `clients revoke` the watch is refused and a restart of it fails; the payload
pasted from `pair` is the one used. Also: the QR shows in the terminal (by eye in a tmux capture), and a
payload with a different fingerprint is refused by the client. Everything stopped after.

## Findings

Worker log, 2026-12-03.

- 18:16 Steps written (0907d09). Chore started on step 1 in its own worktree (branch
  `worktree-agent-a0ab4defa81671776`), resumed for each step; each reviewed and fast-forwarded here.
- Step 1 (184b9be): protocol types, `pairing.rs`, the `server` feature. Parser choices: `m` optional, first
  occurrence of a single-valued parameter wins, empty `a` skipped, `+` not a space, uppercase `fp` refused.
- Step 2 (bfe40ec): `server/` with `tls.rs`, `devices.rs`, `addresses.rs`, `config.rs`; 22 tests. A revoked
  device reconnecting gets `bad_token` (its hashes are gone); `revoked` goes only to open connections. Device
  names trimmed, capped at 64 chars, `unnamed` when empty. A missing or empty cert or key file is remade as a
  pair (new fingerprint: clients must re-pair).
- Step 3 (a0b2adb): `client.rs`, 11 tests (race under paused time, verifier on loopback TLS, credentials,
  `Client` against a fake hub). **Android: `nix develop .#android -c cargo check -p claude-hub --lib
  --no-default-features --target aarch64-linux-android` passes with no extra environment** (a full `cargo
  build` for the target too, ring compiled). The client path has no axum, rcgen, qrcode, if-addrs, clap, jiff,
  toml or aws (`cargo tree`). Resume position: set by `Snapshot`/`Event`; `Resumed` sets it to `from_seq` so a
  drop mid-replay doesn't skip events; a `Welcome` with another `run_id` clears it. Asked in step 4: start the
  next address at once when every started one has failed (it waited out the 300 ms).
- Step 4 (af3b5ba): `server/clients.rs` (TLS accept loop, tungstenite, the login protocol) and
  `server/admin.rs`; `serve` with `--state-dir`, `--address`, `--config`, listen default `0.0.0.0:47810`; the
  race starts the next address at once when all started ones failed. `tests/serve.rs`: 16 tests in ~1.3 s
  (rotation over 3 reconnects, lost `Welcome`, code reuse and expiry, revoke, resume vs snapshot, wrong pin,
  silent/garbage/plain-text connections, admin list, restart keeps identity and devices). 381 workspace tests
  pass; Android check still passes. Additions: `Config::first_message_timeout` and `refuse_delay` (for tests);
  `Refused { server_error }` when `clients.json` can't be saved (the login is undone). A reconnect with nothing
  missed gets `Resumed` with no events.
- Step 5 (278bd1b): `claude-hub pair`, `claude-hub clients` (and `revoke <id|prefix|name>`), `watch` on the
  `Client` (`--pair`, `--credentials`, `--name`, `--json` without the `Welcome`'s token; SIGUSR1 drops the
  connection; `Refused` exits 1). Admin client, table and QR text in `server/ctl.rs`. 385 workspace tests.

### Step 6, live check, 18:33 to 18:38

Hub `serve --mod-socket /tmp/hub-s2/mod.sock --state-dir /tmp/hub-s2/state --listen 0.0.0.0:47911` with no
`--address`, `watch` logging to `/tmp/hub-s2/watch.log`, one interactive haiku session with the mod in tmux
session `hub-s2` (no-op `claude-notify` on `PATH`). All from jupiter itself.

- **Detected addresses**: `192.168.1.94:47911`, `jupiter.tail9cc75d.ts.net:47911`, `100.125.116.5:47911` (LAN,
  then Tailscale name and IP; docker0 and the down virbr0 skipped).
- **Pairing from the printed text**: `watch --pair '<payload>'` paired as `watch@jupiter`, saved
  `watch.json` (0600), connected over TLS to `192.168.1.94:47911` and got the snapshot. The session's hello,
  rows and turns then arrived live.
- **Rotation and catch-up**: three SIGUSR1s: `watch.json` changed each time (three different hashes), each
  reconnect printed `resumed from 8 to 8 (0 events)` and no second board; the hub logged `resumed from 8`.
  A drop with real missed events couldn't be forced from outside (stopping the watch with SIGSTOP and queuing
  SIGUSR1 left the rows in the socket, read before the drop); the exact replay is covered by `tests/serve.rs`.
- **Hub restart**: same certificate fingerprint and hub id, the same device's token still valid; the watch
  retried (1 s, 2 s) and got a fresh snapshot (new `run_id`), as it should.
- **Address order**: a payload with the first address changed to an unused LAN IP (`192.168.1.250`)
  connected by `jupiter.tail9cc75d.ts.net:47911`.
- **Refusals**: a payload with one changed fingerprint digit failed on all three addresses (`invalid peer
  certificate`) and wrote no credentials; the spent code from the first payload got `bad_code`; `clients
  revoke watch@jupiter` closed the running watch (`refused by the hub: revoked`, exit 1) and a restart of it
  got `bad_token`; `clients` then listed only the other device.
- **QR**: the terminal text, turned into an image (filled half-blocks light, blanks dark, as a dark terminal
  shows it; `/tmp/hub-s2/qrtools/topbm.py`), decodes with `zbarimg` to exactly the payload text.
- Everything stopped after: session `/exit`, tmux session killed, hub by PID; the watches had exited.

### Open after stage 2

- **Not checked across machines**: every connection above came from jupiter to its own addresses, which
  doesn't pass the NixOS firewall the way a phone or mars would. Port 47810 likely needs opening on the LAN
  interface (stage 4's module); `tailscale0` is often trusted. No ssh to mars from here (unknown host key).
- **QR on a light terminal** shows inverted (light modules drawn as filled blocks). Many scanners read
  inverted codes; check with the phone in `app` stage 2.
- A pairing whose `Welcome` is lost leaves a device with no client (code spent): revoke it and pair again.
- A hub stopping drops TLS without `close_notify`, so clients log an unexpected-EOF error before retrying.
- The lead's `docs/code.md` lines are in the final report.
