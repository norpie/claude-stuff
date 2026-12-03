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

## Findings
