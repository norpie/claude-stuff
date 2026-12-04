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
- Pairing with the temp hub on port 47830 timed out. **Correction (lead, 00:45):** the firewall wasn't the
  cause (it is inactive on jupiter, INPUT policy ACCEPT); the phone's old network (192.168.0.x) couldn't route
  to 192.168.1.94 at all. The phone was moved to jupiter's LAN (`192.168.1.19:5555`).
- Paused at the user's request at 00:43: lock released, temp hub (port 47830, `/tmp/n2s1/`) stopped, nothing
  paired on the phone; my build is left installed. Helper: `/tmp/n2s1/bin/ev hello|start|end|pair` drives the
  temp hub through its mod socket.

### Second phone session, 00:49 to 01:07 (Note20 at 192.168.1.19, temp hub on 47830)

- Paired by paste at 00:50:25; logcat `service: start`, `dumpsys activity services` shows `HubService`
  `isForeground=true`, notification on channel `connection`.
- **Background, screen on, 60 s** (HOME at 00:50:34): the hub's `turn_start` sent at 00:51:34.030 was
  logged by the app at 00:51:34.244 (214 ms), no drop; process state 4 (foreground service, was 20 cached
  without the service in `app-s2`'s run).
- **First Doze try was spoiled by the fake unplug**: `dumpsys battery unplug` at 22% battery turned on the
  Note20's maximum power saving (`low_power=1`, `mpsm_partial_state=1`, the emergency launcher), whose
  `MPSMPackageManager kill Recent Task ... local.claude.app` killed the app with its service at 00:51:46.
  `dumpsys battery reset` turned it off again. Not a fault of the service; later runs don't fake the unplug
  (the phone stays on its charger, Doze forced with `force-idle`).
- **Forced Doze, screen off, on the charger** (00:58:18 and 01:04:33): the connection breaks. Timed in the
  second run: the phone suspended; at 01:06:24 a usage update from the hub woke it (`resumed from suspend`,
  01:06:24.096) and 0.5 s later the hub's read failed (`client gone` 01:06:24.669). The app logged nothing
  until Doze was lifted (`deviceidle unforce` at 01:04:13 in the first run: `retry in 1s` at 01:04:13.237,
  connected again with `resumed from 8` 2 s later). So in deep idle the Rust side gets no CPU time, even with
  the service in the foreground (net policy for the uid: `blocked=DOZE, allowed=FOREGROUND, effective=NONE`,
  so the network itself isn't blocked). The phone's Samsung freezer (`FreecessController`) didn't touch the
  app.
- A claim taken back: I read the phone's socket table with the wrong port in hex (`BAF6`; 47830 is `BAD6`) and
  said the socket was gone; it was there (ESTABLISHED) after `force-idle` at 01:04:58.
- Where the reset comes from is not known (the phone's TCP stack or the hub; no packet capture here without
  root). Next: a partial wake lock held by the service (ntfy does the same), to see whether the link then
  survives forced Doze, and what it costs in the hour run.
- 01:07: phone restored (`deviceidle unforce`, `svc power stayon true`, setting back to 7 as noted, battery
  reset), app data cleared with `pm clear` (removes the pairing), lock released.

### Third phone session, 01:08 to 01:28: wake lock and the Doze allowlist

Commit `fix(app): hold a partial wake lock while the hub service runs`: `HubService` takes a
`PARTIAL_WAKE_LOCK` (`claude-app:hubs`) in `onCreate`, releases it in `onDestroy`; `WAKE_LOCK` in the
manifest. Clocks: the phone runs 0.39 s behind jupiter (`adb shell date` against the host's, 01:20), so the
latencies below are within that measurement's ~0.5 s error.

- **Wake lock, not allowlisted**, forced deep idle from 01:09:32, screen off, on the charger: the hub dropped
  the app at 01:11:30, again on a usage update. `dumpsys power` showed the lock `DISABLED`: Doze disables the
  wake locks of apps not on its allowlist, foreground service or not. 102 `resumed from suspend` lines in the
  5 minutes. Fix didn't hold on its own.
- **Wake lock and the Doze allowlist** (`dumpsys deviceidle whitelist +local.claude.app`, what Samsung's
  battery setting "Unrestricted" does), forced deep idle from 01:15:04: the lock stayed held (`ACQ ... LONG`),
  0 suspends in 5 minutes, a usage update at 01:16:36 went through, and the `turn_start` sent at 01:20:07.248
  (host) was logged by the app at 01:20:06.836 (phone), i.e. within the clock error.
- **Wi-Fi drop** (60 s, run on the phone in the background, still in forced idle): the client backed off
  1 → 30 s while Wi-Fi was off; on its return the network callback logged `default network now 104` at
  01:21:31.324 and the app was connected (`resumed from 16`) at 01:21:31.539. The hub kept the dead old
  connection until its next write failed (01:21:44), harmless. The Note20 has no mobile data, so a Wi-Fi to
  mobile switch wasn't tried; the same callback covers it.
- **Allowlist without the wake lock**: `cmd appops set local.claude.app WAKE_LOCK ignore` and an app restart
  did not stop the lock (still held, 0 suspends in 5 min), so that run (event arrived, 01:27:47) says nothing
  about the wake lock. A build with the `acquire()` taken out is the next check.
- 01:28: restored (unforce, appops default, allowlist entry removed, `pm clear`, stay-on 7, battery reset),
  lock released for the polish worker.

### Fourth phone session, 01:32 to 01:38: the allowlist without the wake lock

- A build with the `acquire()` taken out (`/tmp/n2s1/nowl.apk`, not committed): no `claude-app:hubs` lock in
  `dumpsys power`. Allowlisted, forced deep idle from 01:33:02, screen off, on the charger: the phone
  suspended (111 `resumed from suspend` in 5 min), yet the link held: a usage update went through at
  01:36:59, and the `turn_start` sent at 01:38:05.403 (host) was logged at 01:38:05.102 (phone, 0.39 s
  behind), about 0.1 s.
- So **the Doze allowlist is what keeps the link; the wake lock isn't needed**, and it would keep the CPU from
  suspending all night. Dropped in `fix(app): ask for the battery exemption instead of holding a wake lock`.
  The cost: with the phone asleep the client's ping timer doesn't run, so a link that dies silently (the hub's
  machine dropping off the network without a FIN) is noticed only when the phone next wakes; a change of the
  phone's own network is caught by the network callback.
- Why the non-allowlisted link broke on the hub's first write isn't pinned down (the uid's net policy showed
  the network allowed for the foreground service); allowlisting fixed it in both builds.
- **Battery exemption**: the app now asks for it (`ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`, permission
  `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`) once, the first time the service starts with the exemption missing;
  on Samsung, allowing it is "Unrestricted". Declined, it isn't asked again (the user can set it in the app's
  battery settings). Not yet seen on the phone: the next session checks the dialog.
- 01:38: restored (unforce, allowlist entry removed, `pm clear`, stay-on 7, battery reset), lock released.

### The hour with the screen off, from 01:42 (final build, rebased on 062b7e0)

- Install, `pm clear`, pair by paste (the polish change moved the buttons: Pair a machine at y 835, the field
  at 715, Pair at 926 on the 1080x2316 screen). The **battery dialog** came up right after pairing ("Stop
  optimising battery usage? ... Allow"); Allow put the app on the Doze allowlist (`user,local.claude.app`),
  as Samsung's Unrestricted does.
- `batterystats --reset`, stay-on off, HOME, screen off at 01:42:12, on the charger (battery 59%). Schedule
  (`/tmp/n2s1/bin/hour`, log `/tmp/n2s1/hour.log`): an event at +15 and +30 min with only the real screen-off
  idle (the charger keeps real Doze away, but the CPU suspends), deep idle forced at +30, events at +45 and
  +60.

### What the user should check on the S24 (Android 17) in the morning

Android 13 on the Note20 doesn't enforce service types; Android 14+ does, so these are the S24's to settle:

1. Install the build, open the app: the board connects as before. Pairing a hub (or the first start with one
   already paired, if the exemption isn't there yet) brings up "Stop optimising battery usage?": Allow.
   Settings > Apps > Claude > Battery should then read Unrestricted.
2. The service starts without a crash: Android 14+ throws at `startForeground` if the type isn't declared and
   permitted; a crash on pairing or on opening the app with a hub paired would be that. Settings > Apps >
   Claude shows it as running in the device care list / "Active apps" in the notification shade's footer.
3. The notification: no `POST_NOTIFICATIONS` yet (stage 3), so it isn't shown; on Android 14+ a foreground
   service runs without it. Once stage 3 asks for the permission, the channel "Connection to your machines"
   can be turned off in the app's notification settings.
4. Leave the phone with the screen off for a while, then send something from a session (or watch the hub's
   log: `journalctl --user -u claude-hub` should show no `client gone` for the phone while it sleeps).
   `adb logcat -s claude-app` shows each board change with its time.
5. A switch from Wi-Fi to mobile data: logcat shows `default network now ...` and a reconnect within a second.
6. Swipe the app away from recents: with a foreground service the process should stay (not tried: on the
   Note20 the swipe wasn't tested); if the hub logs `client gone` on a swipe, that's a gap for stage 3.

### Lines for `docs/code.md`

- `crates/claude-app/src/keepalive.rs`: keeping the hubs connected in the background: the `keepalive` plugin
  (Android: `KeepAlivePlugin`), starting and stopping `HubService` while any hub is paired, reconnecting on a
  change of the default network, and the logcat lines (tag `claude-app`).
- `crates/claude-app/gen/android/app/src/main/java/local/claude/app/HubService.kt`: the foreground service
  (`specialUse`) and its notification channel `connection`. `KeepAlivePlugin.kt`: the plugin's `start`,
  `stop`, `setNetworkHandler`, and the one-time battery exemption request.

### The hour's results (01:42:12 to 02:42:25)

| Event (host time sent) | Idle state | Logged by the app (phone clock, 0.53 s behind) | Latency |
| --- | --- | --- | --- |
| `turn_start` 01:57:20.070 | screen off, real idle (charger: deep ACTIVE) | no board change (session already busy) | n/a |
| `turn_end` 02:12:20.081 | same, 30 min in | 02:12:20.078 | ~0.5 s |
| `turn_start` 02:27:20.690 | deep idle forced at 02:12:20 | 02:27:20.796 | ~0.6 s |
| `turn_end` 02:42:20.702 | deep idle (still IDLE at 02:42:25) | 02:42:20.690 | ~0.5 s |

- The ~0.5 s is mostly the clock offset's error (phone 0.53 s behind at 02:43, 0.39 s at 01:20, each read
  through one adb round trip); "within a second" is what the figures support.
- **No reconnect all hour**: the hub logged no `client gone` or `client connected`, its 13 usage updates
  (every ~5 min) went through, and the app logged no state change besides the events.
- The phone suspended 1620 times in the hour (`resumed from suspend` in logcat), so nothing kept it awake.
- **Battery, roughly**: batterystats records nothing on the charger (`Computed drain: 0`), and faking the
  unplug turned on this phone's maximum power saving, so there is no mAh figure. Instead: the app's process
  used 10.2 s of CPU (utime 6.01 s, stime 4.17 s) over its 62 minutes, launch and pairing included, at most
  ~0.3% of one core; the WebView's renderer 4.5 s, mostly at launch. Network for the app's uid can't be told
  apart from the other workers' runs (same package, same uid). On the S24, Settings > Battery after a day.
- **Stage 1's exit met on the Note20**: an event sent after an hour with the screen off (the last half in
  forced deep idle) reached the app within a second, on the same connection.
- 02:43: phone restored (unforce, allowlist entry removed, `pm clear`, stay-on 7, battery reset), lock
  released, temp hub (port 47830) stopped by PID, the log timestamper stopped. `/tmp/n2s1/` keeps the logs.

### Open

- The S24 checks above (service type enforcement on Android 17, the dialog, a real night off the charger).
- A swipe from recents, or the process killed: `START_NOT_STICKY`, so after a kill the link is gone until the
  app is opened (Tauri needs the activity for the Rust side). Not tried.
- Why the link broke in Doze without the allowlist (the uid's net policy showed the network allowed) is not
  pinned down; it matters only if the user declines the exemption.
- A link that dies silently (the hub's machine gone without a FIN) is noticed only when the phone next wakes,
  since the client's ping timer doesn't run in suspend.
- The wake lock add and removal are two commits on the branch; squash them at landing if wanted.
