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

Worker log, 2026-12-03, from 18:50.

### Design

- **Rust side** (`crates/claude-app/src/`): `board.rs` keeps one hub's sessions from its `ServerMsg`s (no
  transcript rows) and makes the views the page renders; `hubs.rs` holds the paired hubs: one credentials file
  per hub (`<app data>/hubs/<hub id>.json`, `Credentials::save`, so 0600 and atomic), one tokio task per hub
  running a `claude_hub::client::Client`, a status per hub (connecting, connected, disconnected with the retry,
  refused). `lib.rs` wires it to Tauri: commands `board`, `pair`, `remove_hub`, `reconnect`; the whole board
  goes to the page as the `board` event, coalesced to one per 100 ms.
- **Reconnecting**: `reconnect` drops every hub's connection and connects at once with resume (cheap: the hub
  replays only what was missed, and a connected hub keeps showing connected meanwhile). Called on the
  activity's resume (`WindowEvent::Resumed`, Android), on the page's `online` event, and on desktop on
  `visibilitychange`. Otherwise the library's backoff (1 s doubling to 30 s) runs. Dropping `Client::next`
  mid-login is safe: the saved token stays valid until the new one is used.
- **Unknown messages**: the library skips frames that don't parse as `ServerMsg` (`client.rs` `receive`), so a
  new event type from hub stage 3 is dropped there; `board.rs` matches with `_` arms, so new variants compile.
- **Removing a hub** stops its task and deletes its file. The protocol has no client-side revoke, so the hub
  keeps listing the device until `claude-hub clients revoke`. Pairing again with the same hub replaces it.
- **Device name** the hub lists: `phone (<ro.product.model>)` on Android (from `getprop`), `claude-app@<host>`
  on desktop.
- **Board**: running sessions sorted by project then age; ended and disconnected ones in a folded "Ended or
  away" list, dimmed; sessions of a hub the app isn't connected to are dimmed in place ("hub offline").
  Project: the repo root's folder name (a `.claude/worktrees/<x>` path counts as its repo), else the cwd's.
  Agents: running ones plus the last 3 finished, each under its parent when that is on show, with an "N earlier
  finished" count; an agent's "working" comes from `Turn` events with its id. A tap opens a placeholder.
- **Page**: `ui/app.js`, plain JS with `withGlobalTauri`; screens by URL hash so Android's back gesture works;
  everything from a hub is put in as text nodes. The desktop app has paste only; Android also scans.
- **Scanning**: `tauri-plugin-barcode-scanner` 2.5.3 (CameraX and Play services ML Kit), an Android-only
  dependency, its capability in `capabilities/android.json` (`platforms: ["android"]`, so the desktop build
  ignores it). Windowed mode: the camera under a transparent page with a frame and Cancel.
- **Tests**: `board.rs` unit tests; `tests/hubs.rs` against a real hub on loopback (`claude-hub` with
  `server` as a dev-dependency): pair, session and agent appear, a forced reconnect rotates the token and
  resumes, the hub restarting on the same port, a second `Hubs` on the same directory from the saved file,
  remove, a revoked device shows refused. It builds `claude_hub::server::Config` by its fields, so a new field
  from hub stage 3 needs a line there.
- Found on the way: `claude_hub::server::Handle::stop` ends the listener but not open client connections (a
  real hub's exit ends both); the test drops the connection itself.

### Builds

- The barcode-scanner plugin built under `nix develop .#android -c claude-app-apk` with no change to the
  nix files (Gradle fetched CameraX and ML Kit); APK 16.5 MB (was 12.8), about 2 minutes.
- The phone reaches the hub's port 47810 on the LAN (`adb shell nc -z 192.168.1.94 47810` connects; a closed
  port is refused), so `adb reverse` wasn't needed and the firewall wasn't touched.

### On the phone, 18:51 to 18:56 (Galaxy S24 Ultra, Android 17)

Hub `serve --mod-socket /tmp/app-s2/mod.sock --state-dir /tmp/app-s2/state` (default listen
`0.0.0.0:47810`), one interactive haiku session with the mod in tmux session `app-s2` from a scratch repo
`/tmp/app-s2/demo-project` on branch `board-test`, `--name board-demo`, a no-op `claude-notify` on `PATH`.

- **Empty board** (dark mode): "No machine paired yet" and a Pair button.
- **Pairing by paste** (the payload typed in with `adb shell input text`): the hub logged `paired phone
  (SM-S928B)` and `client connected ... snapshot`; the page went back to the board, jupiter connected. The
  keyboard inset works with the first text field (the textarea stays above the keyboard).
- **Live board**: the session appeared as `demo-project` / `board-test` / `jupiter`, then its name
  `board-demo`; the background Explore agent "survey the demo folder" showed as working, then done (dimmed);
  a `sleep 20` turn showed the session as working, then idle.
- **Background and back**: with the app in the background for 25 s the hub logged `client gone` (Android or
  the network dropped the socket while backgrounded); on return the app reconnected at once with `resumed
  from 37` and the board caught up (the turn that ended meanwhile showed idle).
- **Hub restart**: with the hub stopped, the board dimmed the session ("hub offline, may be out of date"), the
  title went to Offline and the machine to retrying with the error (the raw rustls text was too long: now
  clipped, URL dropped). The restarted hub had the app back 4 s after it started, with a fresh snapshot.
- **LAN address not used**: every connection came over Tailscale (`100.100.113.123`, the phone's Tailscale IP)
  although the LAN address is first in the payload. The phone's Tailscale VPN excludes `192.168.1.0/24`
  (a `throw` route in `dumpsys connectivity`), so LAN traffic would go straight to Wi-Fi; the cause is Android
  17's local network protection for apps targeting SDK 37: `ACCESS_LOCAL_NETWORK` exists on the phone and the
  app didn't hold it. Without Tailscale the app couldn't have reached a hub at all. Fixed: the permission in
  `AndroidManifest.xml` and a request on start in `MainActivity.kt`.
- After the fix (18:57): connected by `192.168.1.94:47810`, the hub saw `192.168.1.105` (the phone's Wi-Fi
  address), `resumed from 2`. The credentials survived the reinstall (`adb install -r` keeps app data).
- **The scanner crashed the app** at its first frame: a `NullPointerException` in
  `com.google.android.gms.internal.mlkit_vision_common` (found with R8's `mapping.txt` under
  `gen/android/app/build/outputs/mapping/universalRelease/`), called from the plugin's `analyze`. The release
  build runs R8 (`optimization { enable = true }`), which broke ML Kit. Fixed with keep rules for
  `com.google.mlkit.**`, `com.google.android.gms.internal.mlkit_vision_**` and `com.google.android.gms.vision.**`
  in `gen/android/app/proguard-rules.pro`. After: the camera ran under the page with the frame and Cancel for 8
  s with no crash; Cancel went back to the pairing page with no error shown.
- **Permissions**: both `CAMERA` and `ACCESS_LOCAL_NETWORK` show `granted=true, USER_SET` on the phone. I saw no
  dialog in my screenshots; my blind taps (driving the app through `adb shell input tap`) most likely hit
  "Allow" on them. The user can revoke them in the app's settings to see the prompts.
- **Not tried: decoding a real QR code with the camera**: that needs someone to point the phone at the
  terminal. The paste path, which the scan result goes through, is checked.
- **Session placeholder**: a tap opens it (project, branch, state, name, machine and id, agents); an empty
  agent list showed as the text "null", fixed. **Remove**: two taps; the app went back to "No machine paired
  yet" and the hub logged the connection gone.
- **Last build, 19:01**: paired again by paste (LAN), two background Explore agents ("read HEAD", "read
  config") showed and finished; light mode (`adb shell cmd uimode night no`, put back to `yes` at once)
  matches the desktop palette. Then the hub was removed from the app, the session `/exit`ed, the tmux session
  killed and the hub stopped by PID. The app is left installed with no hub paired.
- Lint and the workspace tests pass in the default shell: 392 tests (the app's 7 among them).
- A slip of mine: the first hub "stop" sent SIGTERM to the wrapper shell's PID (`cd && nohup ... &` made `$!`
  the subshell), so the hub kept running and the app rightly stayed connected; stopped by its real PID after.

### For the user to try on the phone

Build in the main checkout after landing (`nix develop .#android -c claude-app-apk`, then
`claude-app-install`). On jupiter run the hub (`claude-hub serve`) and `claude-hub pair`; in the app tap
"Pair a machine", then "Scan the code", and point the camera at the terminal. Worth seeing: whether the QR
decodes from the terminal (light or dark terminal theme: stage 2 noted a light theme draws it inverted), the
board with real sessions, and the app after a while in the background. Then mars the same way.

### Open

- A real camera scan of the terminal's QR code (above).
- **No keepalive**: the hub sends nothing while idle and the client library has no ping, so a connection that
  dies silently while the app is in the foreground (Wi-Fi to mobile data, for instance) isn't noticed until
  the next resume or `online` event. A ping every 20 to 30 s with a timeout in `claude_hub::client::Client`
  would fix it: a client library change, for the `hub` worker.
- Android dropped the socket while the app was in the background (25 s); nothing reconnects until the app is
  resumed. Fine for a board; notifications while away remain `claude-notify`'s.
- Removing a hub in the app doesn't revoke the device on the hub (no client-side revoke in the protocol);
  `claude-hub clients revoke` does. The two test devices (`phone (SM-S928B)`) were in the temp hub's state only.
- New `ServerMsg` or `Event` variants from hub stage 3 are skipped by the library (a frame that doesn't parse
  is dropped). For stage 3 the app needs them, so the protocol's enums should stay parseable when extended, or
  the app is landed after them and updated.
- `tests/hubs.rs` builds `claude_hub::server::Config` field by field: a new field from hub stage 3 breaks its
  build until a line is added there.
- `Handle::stop` in `claude_hub::server` leaves client connections open (test harness only).
- The fonts and palette are still copies of `crates/claude-usage-app/ui/`.

### Lines for `docs/code.md`

- `crates/claude-app/src/hubs.rs`: the paired hubs: credentials per hub in `<app data>/hubs/<hub id>.json`
  (`CLAUDE_APP_DATA_DIR` overrides the data dir on desktop), one `claude_hub::client::Client` task per hub,
  each hub's status, `reconnect` (on resume and `online`), and the `BoardView` sent to the page.
- `crates/claude-app/src/board.rs`: one hub's sessions and agents from its messages (no transcript rows), and
  the session and agent views (project name, agent tree, finished agents folded).
- `crates/claude-app/src/lib.rs`: Tauri commands `board`, `pair`, `remove_hub`, `reconnect`; the `board`
  event (coalesced, 100 ms); the barcode-scanner plugin on Android.
- `crates/claude-app/ui/app.js`: the page: board, machines, pairing (scan on Android, paste everywhere),
  session placeholder; screens by URL hash for Android's back.
- `crates/claude-app/tests/hubs.rs`: the app's hub side against a real hub on loopback.
- `crates/claude-app/gen/android/`: also `ACCESS_LOCAL_NETWORK` (Android 17 blocks LAN connections without it)
  in the manifest and requested in `MainActivity.kt`, and ML Kit keep rules in `app/proguard-rules.pro` (R8
  broke the scanner); `capabilities/android.json` grants the scanner on Android only.
