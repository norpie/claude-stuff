# Brief: `app` stage 2, pairing and the sessions board

Role: worker. Branch: `worktree-app-s2-board` from `main`. Files it may touch: `crates/claude-app/`, and in the
root `Cargo.toml` only new entries under `[workspace.dependencies]`, plus `Cargo.lock`. Not `crates/claude-hub/`
or `plugins/hub/` (the `hub` stage 3 worker's; if the client library needs a change, message the lead with
what and why), not `docs/code.md`, `STATUS.md` or `plans/`.

## The symptom

What has to exist at the end: stage 2 of `plans/app.md`.

- **Pairing.** The app scans the QR code `claude-hub pair` prints (a camera scan; also a paste of the
  payload text, which helps testing), pairs through `claude_hub::client`, and keeps each hub's credentials
  in the app's private storage. Several hubs: one per machine (mars, jupiter). A hub can be removed.
- **Connections.** The app's Rust side holds one `Client` per hub (addresses tried in order, token rotation,
  resume on reconnect, all already in the library) and reconnects when the network comes back or the app
  returns to the foreground. Each hub shows whether it is connected.
- **The board.** Every session across the hubs, live: project (repo or folder name), branch, machine, the
  session's name, connected or not, busy or idle, and its running agents (type and description), the parent
  showing its subagents. Ended and disconnected sessions are shown apart or dimmed. No transcripts yet
  (stage 3), but a tap may open an empty placeholder.
- The page keeps the desktop window's look (stage 1's `ui/`), light and dark.

## The evidence

- The client library and the pairing payload: `crates/claude-hub/src/client.rs`, `src/pairing.rs` (format in
  `briefs/done/hub-s2-clients.md`), the wire types in `src/protocol.rs`. Build it without the `server` feature
  (`default-features = false`); it already checks for `aarch64-linux-android`.
- The app: `crates/claude-app/`, built with `nix develop .#android -c claude-app-apk` and installed with
  `claude-app-install` (`briefs/done/app-s1-android.md`). The phone is attached over adb at times.
- Decisions: `plans/app.md` 1 to 4; `plans/hub.md` 2 to 4 and 8.
- The hub runs on this machine (jupiter) with `nix develop -c cargo run -p claude-hub -- serve`, listening on
  `0.0.0.0:47810`. The firewall may block that port from the phone: `adb reverse tcp:47810 tcp:47810` lets the
  phone reach it as `127.0.0.1:47810`, and a pairing payload's addresses can be edited for that (or check
  whether the port is open; don't change the system firewall).
- The other worker is on `hub` stage 3 (questions) at the same time and may add message types to
  `protocol.rs`; unknown events must not break the app.

## What was ruled out, and how

- iOS: not wanted. Camera scanning: Tauri's barcode-scanner plugin is the obvious first try; if it fights the
  nix build, say so in Findings before working around it.

## What a good answer looks like

On the phone, the app pairs with the hub on jupiter from the QR code, shows the board with the live sessions
(start a session with a subagent, as the hub stage 1 check did, and watch it appear, go busy, and its agent
show and finish), survives the app going to the background and back, and reconnects after the hub restarts.
If the phone isn't attached, get as far as the APK and a desktop run of the same page against the hub, and say
what the user should try. Lint and tests pass in the default shell. Write under Findings what you ran and saw,
and the lines for `docs/code.md`.

## Findings
