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

The layout (why: Findings, "The layout"). **Wide** is `(min-width: 720px)`; **short** is `(max-height: 500px)`.
Upright phones (411 px on the Note20) match neither, so nothing changes there.

1. **Two panes** (`ui/app.js`, `ui/style.css`, `ui/index.html`). A `matchMedia("(min-width: 720px)")` sets
   `html.wide` and calls `route()` on change. In `route()`, when wide, `#home` stays shown on every route but
   `#usage`, `#scan` and the scanner; `html.detail` is set while a screen other than home is open, `html.full`
   on `#usage`. CSS under `html.wide`: `--side: clamp(320px, 36vw, 400px)`; `#home` a fixed left pane of
   that width with a rule on its right; the open `.screen` beside it (`margin-left: var(--side)` or body as a
   flex row, whichever keeps each screen scrolling inside itself); `.transcript` and `.gscreen` with
   `left: var(--side)`; the toast inside the right pane. With nothing open, the right pane is empty: the
   desk colour and the logo mark faint in the middle, no words (decision 2). `html.full` hides `#home`.
   `route()` doesn't reset `#home`'s scroll when wide (it's on screen beside the detail). Check:
   `node --check` on each changed file; the existing `node --test` files pass.
2. **Back and the side pane** (`ui/app.js`). Every history entry gets `history.state.depth`, the number of
   entries above home: `route()` fills it in where missing (home 0, else the previous entry's + 1), `go()`
   carries it through `pushState` (+1) and `replaceState` (same), `openFromLink` and `takeLink`'s home case
   reset it to 0 on the home entry they write. When wide with a detail open, a tap inside `#home` (a capture
   listener sets a flag) that changes the hash unwinds to home first: `history.go(-(depth))` from the new
   entry back to the home entry, then `location.hash = target`, so Back from the new screen returns home and
   no entries of the old detail are left under it. The item-12 chain (session → tree → agent, `go()`) is
   untouched inside the right pane. Check: `node --check`; a `node --test` for the depth bookkeeping if it can
   be pulled into a pure function, else the phone run (step 5).
3. **Usage across the width** (`ui/style.css`, `ui/index.html` if the cards need a wrapper; `ui/usage.js`
   only if the chart's height must be set from script). Under `html.wide`, `#usage` takes the whole window in
   two columns: hero and the chart card in the left, wider one (about 62%), Pace, Projects and Machines in
   the right. Under `short`, `#u-chart`'s height fits the window (e.g. `clamp(150px, 100vh - 170px, 240px)`)
   so the chart is seen without scrolling past the hero; the `ResizeObserver` already redraws it. Check:
   `node --check`; phone run.
4. **Short windows and wide transcripts** (`ui/style.css`). Under `short`: the transcript's `t-bar` tighter
   (less padding, `min-height` 44px), the spend block (`.t-treebtn.spend`) on one row (halves, then count and
   chevron), the composer's bottom padding 8px; the same for `.gscreen`'s bar. When the transcript pane is
   wider than about 900px, its items and composer are capped at 820px and centred, so lines stay readable.
   Check: phone run, landscape: the list gets at least half the height (before: about 40%,
   `briefs/polish-tablet/before-07-transcript-land.png`).
5. **On the Note20** (mine). APK from the branch; temp hub as in Findings. Upright: home, transcript, usage
   look as the `before-*` shots. Landscape (`user_rotation 1`) and tablet (`wm size 1600x2560`,
   `wm density 320`, both rotations): every screen reachable from home opens in the right pane; usage full
   width; Back closes the pane to home; session → tree → agent → Session › → Back home; a sidebar tap with
   an agent open, then Back, lands home; rotating with a transcript scrolled mid-way keeps the screen and
   its place; rotating to upright with a detail open shows the detail alone. Lint, `cargo nextest run
   --workspace`, `nix develop -c cargo build -p claude-app`. Screenshots to `briefs/polish-tablet/`.

Who builds: steps 1 to 4 write code in four places, so a `coder` builds them, one step at a time; the phone
runs and step 5 stay with me.

## Findings

### The app as it is (13:16 to 13:20, before any change)

Installed APK of 12-08 on the Note20, temp hub (`claude-hub serve` 0.1.0, `/tmp/polish-tablet`, socket
`mod.sock`, `127.0.0.1:47971` through `adb reverse`, `--address 127.0.0.1:47971`, machine `ptbox`, usage from a
copy of the daemon's state in `/tmp/polish-tablet/usage`), two haiku sessions (`alpha`, `beta`) in
`tmux -S /tmp/polish-tablet/tmux.sock` with this worktree's mod and `hub@claude-stuff` off.

- **Orientation is not locked.** `tauri.conf.json` sets none, and the generated manifest has no
  `screenOrientation`; its `configChanges` include `orientation|screenSize|smallestScreenSize|screenLayout`,
  so rotating doesn't recreate the activity: the WebView only resizes. Seen: a transcript scrolled mid-way
  stayed open at about the same place when turned (`before-07-transcript-land.png`). A `wm density` change
  does recreate it (density isn't in `configChanges`), so a tablet-size test starts again from home; a real
  tablet never changes density.
- **Sizes**: upright 411 x ~860 CSS px; landscape `w856dp h387dp` (67 px of the left is the cutout inset), so
  the page is about 830 x 360; the tablet setting gives `sw800dp`, 800 x 1230 upright, 1280 x 750 sideways.
- **What it looks like**: every screen is the phone's, stretched. Sideways, the transcript's header, meters,
  agent line and composer leave the list about 40% of the height; the usage chart is below the fold under
  the two hero meters (`before-09-usage-land.png`); home is one long column of full-width cards. On the
  tablet size the board card is mostly empty space (`before-10-tablet-up.png`).
- Phone settings before (and put back at 13:20, read back): `wm size` override 1080x2316, density 420 (no
  override), `accelerometer_rotation` 1, `user_rotation` 0. Not touched: dark mode on, screen timeout 600000.
- Restoring the phone: the first `settings put system accelerometer_rotation 1`, sent right after `wm size`
  and `wm density`, read back 0; sent again it held. Read every value back before giving the lock up.

Left running for step 5, while the hold lasts: the hub (PID in `/tmp/polish-tablet/hub.pid`), the two
sessions in the tmux server at `/tmp/polish-tablet/tmux.sock`, `adb reverse tcp:47971`, and the Note20's
pairing with `ptbox`. All of it is stopped, unpaired and removed at the end, along with
`~/.claude/projects/-tmp-polish-tablet-root-alpha` and `-beta`.

### Progress

- 13:2x: rebased onto main 9e567ec after the hold lifted; coder started on step 1.
- 13:30: step 1 reviewed and fast-forwarded (`f742528`; `node --check`, `agents.test.mjs` 3 pass; not yet
  seen on the phone). The empty pane's mark is centred on `100vw`, which may sit off-centre by the cutout
  inset in landscape: check in step 5. Step 2 sent.
- Step 2 (`b67dffa`, fixed by `953d531`): the coder first reused `history.state.depth`, which `start.js`
  already uses for "screens since the new-session flow began" (openSession goes back that many). Sharing it
  would have sent a start begun from a transcript back home instead of to that transcript, so the global
  count is `history.state.level`; `start.js`'s `replace` and `startIn` keep it. The image viewer's entry
  copies the level of the screen under it (it covers the window, so no side tap can come then). Not yet
  seen on the phone. Step 3 sent.
- Step 3 (`d45e272`) wrapped the usage cards in `.u-left`/`.u-right`, `display: contents` outside wide.
  That took the cards out of `.screen > * { flex-shrink: 0 }`, so on an upright phone they could shrink
  instead of scrolling; fixed in `a15e19b`. Step 4 (`56ebae0`): the short-window transcript head and the
  820 px cap from 1300 px wide (the composer's hint and error lose their 4 px inset there). 13:33: APK build
  for step 5.

### The layout

- **Breakpoint 720 px wide.** The Note20 sideways (~830) and a tablet either way (800, 1280) get two panes;
  any phone upright (under 480) keeps today's layout. 720 leaves the right pane at least ~400 px with a
  320 px side, about a phone's width, which every screen is already laid out for.
- **Home as the side pane beside everything opened from it** (transcript, tree, git, review queue and item,
  new session, settings, pair). The board and the inbox are where the user picks what to look at, so keeping
  them in view saves the Back-and-tap trip between sessions; each detail screen needs no change of its own.
- **Usage alone, across the width.** It's a read-only dashboard: the side pane adds nothing to it, and the
  chart wants the width (the item asks for it wider).
- **Back** closes the right pane (to home), and a tap in the side pane replaces whatever is open rather than
  stacking on it, so Back never walks through sessions looked at earlier. Inside the pane the item-12 chain
  holds as on the phone.
- **Short windows** (a phone sideways, 360 px tall) get a tighter transcript head and composer, and a chart
  fitted to the height.
