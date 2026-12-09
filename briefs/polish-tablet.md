# Brief: `polish` item 28: the app on tablet and landscape screens

Role: worker. Branch: `worktree-polish-tablet` from `main`. Files it may touch: `crates/claude-app/` (not
`gen/`), this brief. **Hold**: another worker (`briefs/polish-board-usage.md`) is changing `ui/app.js` and
`ui/usage.js` now. Until the lead messages you that it has landed, edit only this brief: read the app, look
at it sideways on the Note20, and write the Steps. Then rebase onto `main` and build. Not `docs/code.md`,
`STATUS.md`, `plans/` or other briefs: list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

From `plans/polish.md` item 28; decision 2 holds (states by look, no hint prose). The app is laid out for a
phone held upright. On a tablet, or a phone turned sideways, it should use the width: for instance the board
(or a session list) beside the open transcript, and the usage chart wider. Decide the breakpoints and which
screens pair up, and say why in Findings. Navigation (`plans/polish.md` item 12: session → tree → one agent,
going up returns to the screen already there) must still hold with two panes, and Back must make sense.
Check whether the Android side locks the orientation (the manifest under `gen/` is generated: find where
Tauri's config sets it) and whether the WebView resizes on rotation without losing state.

## The evidence

`docs/code.md` (the app section), `ui/index.html`, `ui/style.css`, `ui/app.js` (routing and screens),
`briefs/done/polish-quick.md` (each screen scrolls inside its own element, no scrollbars),
`briefs/done/polish-agents2.md` (navigation).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or live sessions. Usage from a copy
  of the daemon's state in `/tmp`, never the live files.
- **The test phone** is the Note20, on adb over Wi-Fi as `192.168.1.19:5555` (model SM-N986B). Never the S24
  (SM-S928B). `ANDROID_SERIAL` on every adb command. Take `flock /tmp/note20.lock` for one check and give
  it back between checks. Pair only with your temp hubs and unpair at the end.
- **A tablet on the Note20**: there is no tablet on adb. Landscape is the phone turned
  (`settings put system accelerometer_rotation 0` and `user_rotation 1`); a tablet size can be had with
  `wm size` and `wm density`. **The phone already has overrides**: physical 1440x3088, override size
  1080x2316, density 420. Record `wm size`, `wm density` and both rotation settings before changing them and
  put back exactly those values (not `wm size reset`) after each check, before giving the lock back.
- Screenshots into `/tmp/polish-tablet/`; copy the ones that show the result into `briefs/polish-tablet/`.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

On the Note20 upright: unchanged. Sideways and at a tablet size: the width used, every screen reachable,
Back and the item-12 navigation correct, rotation keeping the open screen and its scroll. Lint and all tests
pass. Findings: the layout chosen and why, screenshots, lines for `docs/code.md`, what is left open.

## Steps

## Findings
