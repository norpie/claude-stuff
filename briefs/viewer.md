# Brief: a better full-screen image viewer in the app (zoom, pan)

Role: worker. Branch: `worktree-viewer` from `main`. Files it may touch: a new `crates/claude-app/ui/viewer.js`,
`crates/claude-app/ui/transcript.js` (only the viewer code and its callers), `crates/claude-app/ui/index.html`
(the `img-view` element and the script tag), `crates/claude-app/ui/style.css` (the viewer's rules),
`docs/code.md`, this brief. Not `queue.js`: the `attach` worker uses the viewer from there later.

## Where it stands

**Paused at 21:00 at the user's word.** Branch `worktree-agent-a931a767c6b0fe345`.

- **Done:** step 1 is built (coder, `a468235` `feat(app): zoom and pan in the image viewer`), reviewed and checked
  in headless Chrome (see Findings). Step 3's `docs/code.md` entry is in `735355f`. The notes are in `4c1a5b3`,
  `3bdb29a` and `735355f`. An APK from `3bdb29a` is at `target/claude-app.apk` in this worktree.
- **Landing check, open.** The first `workflow-land --check` (20:34) ran lint and then the tests for
  `claude-app`/`claude-transcript`/`claude-hub` from a cold `target/`. `workflow-lock`'s 20-minute `--build`
  limit stopped it 76 tests in, so no test had failed. The log is
  `~/.local/state/workflow-land/claude-0e01cf3f/logs/20261222-203437-worktree-agent-a931a767c6b0fe345-735355f89.log`.
  A rerun on the now warm `target/` was started at 20:59 and stopped at the pause (its stray nextest killed by
  PID). Run `workflow-land --check` again; it should fit in the limit now.
- **Note20 check (step 2), open.** At 20:32 the phone couldn't be reached (Findings). The lead has asked the user
  for it. To resume, bring the temp hub and test session back up as described in the last Findings entry, then
  run step 2. That includes checking whether save does anything on Android, and hiding the button there if it
  doesn't. Screenshots go in `briefs/viewer-shots/`.
- Nothing of mine is running. The temp hub, the test tmux, the adb server and both checks are stopped, and the
  test project's `~/.claude/projects/` folder is removed. `/tmp/viewer-run/` (config, grid maker, `proj/grid.png`)
  and `/tmp/viewer-check/` (the Chrome harness) are kept for the resume.

## The deliverable

The viewer today is `openViewer` in `crates/claude-app/ui/transcript.js` (near line 519) and the `img-view`
element: it shows one image fitted to the screen, and a tap or back closes it. Move it to its own
`viewer.js`, exposed as a global (`Viewer.open(url, { label })`), so other screens can use it, and make it
better on a phone:

- pinch to zoom (about 1× to 8×), anchored at the fingers; double-tap to zoom in at that point and again
  to fit;
- drag to pan when zoomed, kept within the image's edges;
- a mouse wheel or trackpad zooms on the desktop build, drag pans;
- back (Android's back and the history state the current code uses) closes it; a tap closes it only at fit
  size, so a tap while zoomed doesn't lose the place; a close button in a corner;
- the image's label or file name and a save button that downloads the image (what the platform allows; on
  Android, to Downloads or the share sheet, whichever the app already has a path for).

Keep the existing callers (`thumbNode`, `toolImages`, the `[Image: <path>]` lines) working through
`Viewer.open`.

## What a good answer looks like

Checked on the Note20 (`workflow-lock --need note20`, `ANDROID_SERIAL`; never the user's S24 or tablet): a
transcript image opens, pinch and double-tap zoom, pan stays in bounds, back and the close button close it,
a tap at fit closes it. Screenshots in `briefs/viewer-shots/`. `docs/code.md` updated.

## Steps

1. **The viewer** (`ui/viewer.js` new, `ui/index.html`, `ui/style.css`, `ui/transcript.js`).
   - `viewer.js`: `const Viewer = (() => { ...; return { open }; })();`, loaded before `transcript.js` in
     `index.html`. Uses `document.getElementById`, not the page's `$`/`h` helpers (it loads before them).
     `open(url, { label } = {})` sets the image, label text (empty hides it), shows the element, resets to fit
     once the image has loaded (`img.decode()` or `load`), and pushes `{ ...history.state, img: true }`.
     `close()`: `history.back()` when `history.state.img`, else hide. `popstate` hides it.
   - Markup: `<div class="img-view" id="img-view" hidden>` holding `<img class="iv-img" alt="" draggable="false">`
     and a top bar `.iv-bar` with `.iv-label` (ellipsised), a save button `.iv-save` and a close button
     `.iv-close` (inline SVGs, 40px targets, the bar over a dark gradient, `env(safe-area-inset-top)`).
   - Geometry: the image is `position:absolute; left:0; top:0; transform-origin:0 0`, sized to its natural
     size, transformed `translate(tx,ty) scale(fit*z)`; `fit` = min(vw/nw, vh/nh) (so small images
     are scaled up to the screen too); `z` from 1 to 8. Clamp after every change: on each axis, if the
     scaled size is under the viewport, centre it; else keep the image's edge at or past the viewport's.
     Refit on `resize` while open.
   - Gestures with pointer events on the element (`touch-action:none`, pointer capture): one pointer drags
     (pans; at fit it's clamped to centre so does nothing); two pointers pinch, zoom by the ratio of their
     distances anchored at their midpoint, with the midpoint's movement panning. Zoom at a point keeps the
     image point under it fixed. A tap (pointer up within 10px and 300ms of down, one pointer, no pinch in
     the gesture): a second tap within 300ms and 30px of the first is a double-tap: at z>1.01 back to fit,
     else to z=2.5 at that point (animated with a 180ms transform transition, off during gestures). A single
     tap waits 300ms for a second; then closes if z is at fit (z<1.01), else nothing. Taps on the bar's
     buttons don't count (the bar stops propagation of pointerdown).
   - Desktop: `wheel` (passive:false, preventDefault) zooms at the cursor by `exp(-deltaY*0.0015)` (with
     `ctrlKey`, the trackpad pinch, `0.01`); mouse drag is the one-pointer pan; Escape closes.
   - Save: a temporary `<a download="<label or image.png>" href=url>` clicked. If the device run shows it
     doing nothing on Android, hide the button there (the app has no file or share path; one needs a Rust
     command, outside this brief's files) and record it as open.
   - `transcript.js`: remove `openViewer`, its listeners and the `viewer` const; `thumbNode`'s `show` calls
     `Viewer.open(url, { label })`.
   Check: `node --check ui/viewer.js ui/transcript.js`; no `openViewer` left; then my review and a desktop
   check of the page in Chrome (a `/tmp/viewer-check/` harness with the CSS and `viewer.js`): wheel zoom,
   drag bounds, Escape, double-click.
2. **On the Note20 (me)**: APK from the branch, a temp hub with a test session that `Read`s a PNG (as
   `briefs/done/polish-images.md` did), paired by typed payload over `adb reverse`, under
   `workflow-lock --need note20`. Pinch, double-tap, pan bounds, back, close button, tap at fit, tap while
   zoomed, save; screenshots in `briefs/viewer-shots/`. Clean up by PID, unpair, `adb reverse` removed.
3. **Notes (me)**: `docs/code.md`'s app entry, Findings; `workflow-land --check`.

Who builds: step 1 goes to a `coder` (it writes the code); steps 2 and 3 and the review stay with me (runs
and notes).

## Findings

- 20:00 No adb server was running; `adb devices` started one (PID 433339, mine, to stop at the end). No device
  attached on USB; the Note20's Wi-Fi address in earlier briefs is `192.168.1.19:5555`.
- **Step 1 (coder, `a468235`, reviewed).** `viewer.js` as specified; the image stays `visibility:hidden` until it
  loads; a second `open` while open pushes no history entry; `hide` clears the src. The label passed by
  `thumbNode` is also the download name.
- 20:01 Desktop check: `/tmp/viewer-check/index.html` (the page's `style.css` and `viewer.js`, a 400x200
  canvas image, synthetic pointer/wheel/key events, `setPointerCapture` stubbed), headless Chrome
  `--dump-dom`. Fit at 2x, centred; wheel zooms at the cursor; drags far either way stop at the image's edges
  (left/top 0, right/bottom at the viewport); a tap while zoomed doesn't close; double-tap zoomed goes to
  fit and at fit to 2.5x keeping the tapped point (tx -300 at x 200); a pinch back to fit; a tap at fit
  closes; Escape and the close button close.
- 20:03 Device-run setup (to clean up): temp hub, the installed `claude-hub` (nothing hub-side changes), PID
  436472, `/tmp/viewer-run/{config.toml,mod.sock,state}`, `127.0.0.1:47993`; test tmux `workflow-tmux -L viewer`
  session `t` (pane PID 437810): a Haiku session in `/tmp/viewer-run/proj` with the worktree's mod
  (`--plugin-dir`, `hub@claude-stuff` off, remote control off, `CLAUDE_HUB_SOCKET` the temp socket), which read
  `grid.png` (1200x800 labelled grid, red corners). Its folder in `~/.claude/projects/` is
  `-tmp-viewer-run-proj` (delete at the end). Claude Code asked to make auto mode the default; answered No.
- 20:22 The first APK build (a fresh worktree: rust-std for the Android targets, the Gradle download) hit
  `workflow-lock`'s 20-minute limit and was stopped; restarted with `--limit 45`.
- 20:31 APK built from `3bdb29a` (`target/claude-app.apk` in this worktree, 49 MB).
- 20:32 The Note20 is unreachable. I held `workflow-lock --need note20` and found no device on USB.
  `adb connect 192.168.1.19:5555` timed out and the address doesn't answer ping. This machine's Wi-Fi is now on
  `192.168.33.x` (`ip neigh`: .1, .3, .5), so the briefs' `192.168.1.x` addresses don't apply. I didn't scan the
  LAN, because a guessed adb address could be the user's S24 or tablet. The lock was given back at 20:33.
- 20:36 The setup is stopped, and this is how to bring it back up:
  `mkdir -p /tmp/viewer-run/{state,locks,proj}`. Write `/tmp/viewer-run/config.toml` with `listen`/`addresses`
  `127.0.0.1:47993`, `machine = "viewer-test"`, `state_dir`/`locks_dir` under `/tmp/viewer-run` and `tmux_socket`
  `/tmp/viewer-run/tmux.sock`. Start the hub with `setsid claude-hub serve --mod-socket /tmp/viewer-run/mod.sock
  --state-dir /tmp/viewer-run/state --listen 127.0.0.1:47993 --config /tmp/viewer-run/config.toml &` and save its
  PID. For the test image, the grid PNG comes from `/tmp/viewer-run/mkgrid.html` (headless Chrome `--dump-dom`,
  base64-decode the data URL) into `proj/grid.png`. For the session, run `workflow-tmux -L viewer new-session -d -s t -c
  /tmp/viewer-run/proj "env CLAUDE_HUB_SOCKET=/tmp/viewer-run/mod.sock claude --model haiku --plugin-dir
  <worktree>/plugins/hub --settings '{\"enabledPlugins\":{\"hub@claude-stuff\":false},\"remoteControlAtStartup\":false}'"`.
  Trust the folder (Down Enter) and answer No to auto mode (Down Enter). Then prompt `Use the Read tool on
  grid.png ...`. On the phone, run `adb reverse tcp:47993 tcp:47993`, pair with `claude-hub pair --mod-socket
  /tmp/viewer-run/mod.sock` by typed payload (the part after `?` first), then `ANDROID_SERIAL=<serial>
  claude-app-install` from this worktree. To clean up, unpair in the app, run `adb reverse --remove tcp:47993`,
  kill-server the `viewer` tmux, stop the hub by its PID and remove `~/.claude/projects/-tmp-viewer-run-proj`.
