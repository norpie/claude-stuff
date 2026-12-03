# Brief: `notify2` stage 1, the app stays connected in the background

Role: worker. Branch: `worktree-notify2-s1` from `main`. Files it may touch:
`crates/claude-app/gen/android/`, `crates/claude-app/src/lib.rs` and new files in `crates/claude-app/src/`,
`crates/claude-app/Cargo.toml`, `crates/claude-app/tauri*.json`, `crates/claude-app/capabilities/`,
`nix/android-*.nix`. Not the rest of `crates/claude-app/src/` or `ui/` (another worker is there tonight;
if you need a change in them, say so to the lead), `crates/claude-hub/`, `docs/code.md`, `STATUS.md` or
`plans/`.

## The symptom

`plans/notify2.md` stage 1 (read the whole plan; decision 2). Android drops the app's hub connections
~25 s after it goes to the background and nothing reconnects until it resumes
(`briefs/done/app-s2-board.md`). The app should keep them, as the ntfy app does for a self-hosted server:
a foreground service keeping the process, and so the Rust client, alive with the screen off; its permanent
notification on its own channel the user can hide. Find the foreground-service type the user's S24
(Android 17) will accept for this (Android 14+ requires one; `dataSync` is time-limited on 15+; consider
`remoteMessaging` and `specialUse`, sideloaded so Play policy doesn't apply) and whether a battery
optimization exemption is needed or can be asked for. Start/stop: while any hub is paired, or a user setting;
your call, written down. Notifications themselves are stage 3: this stage only keeps the link.

## The evidence

The Android project in `crates/claude-app/gen/android/` (Tauri 2, Kotlin), the client in
`crates/claude-hub/src/client.rs` (keepalive: ping after 10 s, drop after 15 s more),
`crates/claude-app/src/hubs.rs` (how the app reconnects on resume and `online`),
`briefs/done/app-s1-android.md` (the build: proguard keep rules, `ACCESS_LOCAL_NETWORK`).

## Testing on a phone

The test phone is a Galaxy Note20 Ultra (Android 13, SDK 33), adb over Wi-Fi at `192.168.1.19:5555` (it was `R5CN807MWEY` on USB), on a charger for the night.
Run every adb command, `claude-app-install` included, with `ANDROID_SERIAL=192.168.1.19:5555` (or `-s`): the
user's own S24 must never be touched. It has no hubs paired; pair it only with temp hubs of your own (own
socket, port and state dir, the mod switched off in test sessions with `enabledPlugins: {"hub@claude-stuff":
false}` beside `--plugin-dir`), and don't touch the user's `claude-hub` service, its paired devices or their
sessions. Screenshots with `adb exec-out screencap -p`. Package lists need `--user 0` (a Secure Folder is
user 150). Build the APK with `nix develop .#android -c claude-app-apk` from your worktree.

**The phone is shared by three workers tonight**, and every install replaces the same app. Hold the lock for
the whole of each phone session (install, pair, check, screenshots), and keep sessions short:
`flock /tmp/note20.lock -c '<your commands>'`, or for a longer interactive spell take it with
`exec 9>/tmp/note20.lock; flock 9` in one shell and release it by closing that shell. Install your own build
at the start of each session, since another worker's may be on it; remove the temp hubs you paired before
releasing. Do builds and everything else outside the lock.

The Note20 is Android 13, which doesn't enforce service types: write down what would differ on Android 17
and what the user must check on the S24 in the morning.

The hour with the screen off holds the phone for an hour: do it last, once the others have had theirs (ask
the lead), and during it nobody else installs.

## What a good answer looks like

On the Note20 against a temp hub (on this machine, reachable over the LAN): with the screen off for an hour
(through Doze: `adb shell dumpsys deviceidle force-idle` for a forced check besides the real wait), an
event the hub sends reaches the app within seconds; logged with times, e.g. the app logging each event it
receives to logcat. A Wi-Fi drop and return (`svc wifi disable/enable`) reconnects (adb runs over that Wi-Fi: run the drop on the phone in the background, e.g. `adb shell 'nohup sh -c "svc wifi disable; sleep 60; svc wifi enable" >/dev/null 2>&1 &'`, then `adb connect 192.168.1.19:5555` again; if adb doesn't come back, stop and tell the lead). Battery used over the
hour, roughly (`dumpsys batterystats` for the package). Lint and tests pass. Findings: the service type and
why, the figures, the S24 checks for the user.

## Findings

Worker log, 2026-12-04, from 00:34.

### Design (commit `feat(app): keep the hub connections in a foreground service on android`)

- **Service type: `specialUse`**, with the `PROPERTY_SPECIAL_USE_FGS_SUBTYPE` property saying why. No runtime
  prerequisites, no time limit. `dataSync` is cut to 6 h a day on Android 15+; `remoteMessaging` is meant for
  moving text messages between devices (the /e/ fork of ntfy moved its subscriber service from
  `remoteMessaging` to `specialUse` for the same job); `connectedDevice` needs a Bluetooth/USB/NFC style
  prerequisite. Play review of `specialUse` doesn't apply to a sideloaded app. Nothing found in Android 16/17's
  changes that touches `specialUse` (17 hardens background audio only).
- **Kotlin** (`gen/android/app/src/main/java/local/claude/app/`): `HubService` (the foreground service, a
  notification on its own channel `connection`, importance MIN, tap opens the app; `START_NOT_STICKY`, since
  a restart without the activity has no Rust side to keep alive) and `KeepAlivePlugin`, a Tauri Android
  plugin with `start`, `stop` and `setNetworkHandler` (a default-network callback that tells Rust when the
  default network becomes a different one, so the hubs reconnect at once rather than at the next ping).
  Manifest: `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_SPECIAL_USE`, the service.
- **Rust** (`src/keepalive.rs`, wired in `lib.rs`): registers the plugin, reconnects on a network change,
  starts the service when the first hub is paired (or at start with saved hubs) and stops it when the last is
  removed, starts it again on every resume (a start refused from the background is made good there). It logs
  to logcat under tag `claude-app` (setup, service start/stop, and a one-line board summary whenever it
  changes: each hub's state, live sessions, busy, questions), so an event's arrival has a logcat time.
- **Start/stop rule**: the service runs while any hub is paired. No setting yet.
- **Notification on Android 13+**: the app doesn't hold `POST_NOTIFICATIONS` yet (stage 3), so the service's
  notification isn't shown in the shade; the service runs regardless (it shows in the task manager's active
  apps). The channel is there for the user to hide once stage 3 asks for the permission.
- **No wake lock** for now: an incoming packet wakes the phone, and the client's timers use the monotonic
  clock, which stops in suspend. To be checked by the screen-off run; ntfy holds a partial wake lock.
- **Battery optimization**: not asked for in the app; decision 2 has the user set the app to Unrestricted.

### On the phone, 00:41 to 00:43 (Note20, adb over Wi-Fi)

- Installed; logcat showed `setup, data in /data/user/0/local.claude.app` and `service: stop` (no hubs): the
  plugin registers and its commands run.
- Pairing by paste: Samsung's keyboard puts a space after the `?` of the payload when it is typed with
  `adb shell input text`; deleting it (ctrl+home, 18 x right, forward-delete) fixed the text.
- **Blocked**: pairing with a temp hub on port 47830 timed out. This machine's firewall opens only 47810
  (`~/repos/nix/hosts/common/optional/claude-hub.nix`), which the user's own `claude-hub` service holds, and
  the phone has no Tailscale. Options for the lead: open a test port in the firewall (the user's call), stop
  the user's hub for the test (not allowed by the brief), or `adb reverse tcp:47830 tcp:47830` with the
  address `127.0.0.1:47830`, which works but sends the hub's traffic through adbd over the same Wi-Fi, so it
  says less about Doze and suspend (adbd's own traffic and wakeups mix in).
- Paused at the user's request at 00:43: lock released, temp hub (port 47830, `/tmp/n2s1/`) stopped, nothing
  paired on the phone; my build is left installed. Helper: `/tmp/n2s1/bin/ev hello|start|end|pair` drives the
  temp hub through its mod socket.
