# Brief: the app's polish leftovers (`polish`, Left open)

Role: worker. Branch: `worktree-polish-app` from `main`. Files it may touch: `crates/claude-app/`,
`crates/claude-usage-app/`, `crates/claude-transcript/` only for item 3, `docs/code.md` (their lines), this brief, log
lines and Left open in `plans/polish.md`. Not `crates/claude-hub/` or `plugins/`: the `midturn-rows` worker is there.

## Where it stands

All five items are fixed and committed (06:38), the app ones checked on the Note20. The phone is as it was found, with the
branch's plain APK installed; the temp hub is stopped. Left: landing, and what "Open" at the end lists.

## What has to exist

Read `plans/polish.md` (Left open, and the entries 28-37 it names), then the code each item points to. The items, each
fixed with its cause, or explained and left open:

1. **Keyboard focus** (from 37): when a physical keyboard connects while the composer has the focus, the focus can jump
   to the Back button, so letters are lost and Enter goes back (Note20, Samsung keyboard).
2. **Back after a display-size or density change** (from 28): Back leaves the app because Wry's back callback isn't
   registered again when the activity is recreated.
3. **SendMessage's raw JSON** (from 29): opening a SendMessage call to an agent shows the tool's raw `success` JSON.
4. **The desktop usage window** (from 31): its chart runs over the cards under 520 px wide or at 560 px tall.
5. **Queue files** (from `attach`): clear the app's `queue-files` cache (when, and how much it may hold); a queue
   thumbnail crops to a square; home rows show no file count.

Every app change is checked on the Note20 (`workflow-lock --need note20`, `ANDROID_SERIAL` set) before it lands, with
screenshots in this brief's folder; never on the user's own devices. Hold the phone only while running, and pair it
with a test hub of your own, putting its settings back afterwards.

Write your Steps before code; coders build them. `workflow-land --check` before reporting.

## Steps

1. **SendMessage's result and the queue files** (items 3 and 5; coder). Two or more commits, one per part:
   a. `crates/claude-transcript/src/transcript.rs`: in `call_item`'s `Item::Tool` arm, a `SendMessage` result that
      parses as a JSON object with a string `message` shows that string as `output`; `success: false` makes the state
      `Failed`. Any other text stays as it is. Unit tests on the four shapes in Findings, 06:28, and on a result that
      isn't JSON.
   b. `crates/claude-app/src/files.rs`, `src/hubs.rs` (`queue_file`), `src/lib.rs`: the `queue-files` cache is
      bounded. `files::prune(dir, max_bytes, keep)` deletes whole `<file id>` folders, least recently used first (the
      file's mtime), until the total is within `max_bytes`, never the folder `keep`. `files::clear_parts(dir)` deletes
      left-over `*.part` files. `queue_file` sets a cached file's mtime to now when it reuses it, and prunes to
      `QUEUE_CACHE_MAX` (100 MB) keeping the new file's folder after a fetch. On start (`setup`), `clear_parts` and
      `prune` run once, before any hub is started; a missing folder is no error, and a failure to delete isn't fatal.
      `queue_download` removes the file's cached folder once it is saved or copied, unless it is an image the item shows
      inline (`image/` and at most `MAX_QUEUE_IMAGE`), since the copy in Downloads is the one that is used. Unit tests in
      `files.rs`: order of deletion, `keep` over the limit, parts, a missing folder; `tests/hubs.rs`'s
      `files_of_a_queue_item_are_fetched_in_chunks_and_cached` still passes.
   c. `crates/claude-app/ui/queue.js`, `ui/style.css`, `tests/queue-files.test.mjs`: a loaded thumbnail keeps the
      image's shape. `.q-thumb` is 160x120 while loading; once the image is in, the box takes the class `loaded` and
      its size from the image, at most 100% wide, 280 px wide and 200 px high, nothing cropped, at least 48 px each way
      for the tap. `.img-thumb` itself (the transcript's 96 px squares) stays. `rowBody` shows `1 file` or `N files`
      (a small `fileCount(it)` at the file's top beside `humanSize`, null for none) in `.q-top` between the project and
      the age, class `q-count`, never wrapping; the project's name gives way first. A node test for `fileCount`.
   Check: lint; `cargo nextest run -p claude-transcript -p claude-app -p claude-tui`; `node --test
   crates/claude-app/tests/*.test.mjs`.
2. **The desktop usage window** (item 4; `crates/claude-usage-app/ui/style.css`). The window scrolls, with no scrollbar,
   when its content doesn't fit, and the chart card never gets shorter than its content. Check: headless Chrome on the
   real page with a copy of the daemon's data at 560x750 (same as before), 560x560, 480x750 and 400x560: no overlap of the
   chart card's content and the cards below, before and after.
3. **Back after the activity is recreated** (item 2; `gen/android/.../MainActivity.kt`). Reproduce on the Note20 with
   `wm density`, then `handleBackNavigation = true`, so Wry registers a callback on every activity's own dispatcher.
   Check: Back from a session returns home after a density change, before and after the fix; Back at home still leaves.
4. **Focus when a keyboard connects** (item 1). Find the cause with the probe APK over the webview's devtools (focus
   events, `document.activeElement`, Android's focused view) and an `adb shell uinput` keyboard; then the fix, written here
   before it is built. Check: with the composer focused, connect the keyboard and type: every letter arrives and Enter
   sends, with Samsung's keyboard and Gboard.
5. **The Note20 run** of the final APK for all of it (temp hub, screenshots in `briefs/done/polish-leftovers-shots/`), then
   `docs/code.md`, `plans/polish.md` (Left open, log), `workflow-land --check`.

Who builds: step 1 goes to a `coder`, being code with tests in several files. Steps 2 and 3 are a few lines each and mostly
runs, and step 4 is finding a cause, so they stay with the worker.

## Findings

- 06:28 **Item 2, from the source** (tauri 2.13.0, wry 0.58.2): the callback isn't Wry's but Tauri's. `TauriActivity`
  sets `handleBackNavigation = false`, so Wry registers none, and `AppPlugin` adds one to the dispatcher of the activity it
  was created with, in its `init`, and keeps that activity's webview. Plugins are created once per process, so a recreated
  activity has no callback and Back falls to the system. `density` and `fontScale` aren't in `configChanges`, so both
  recreate it.
- 06:28 **Item 3**: `call_item` passes a result's text on as it is. Over this repo's transcripts a `SendMessage` result is
  always JSON: `success, message, resumedAgentId, pin` (373), `success, message, pin` (357), `success, message` (87),
  `success, message, msg_id` (25, to a session), and one `success: false, message`. `message` holds all a reader needs.
- 06:28 **Item 4**: the chart has `min-height: 120px` inside `.plot` and `.chart-card`, which both have `min-height: 0`,
  in a window that is exactly the viewport's height. When the rest leaves less, the card shrinks and the chart runs out of it.
- 06:28 **Item 5**: nothing deletes from `queue-files` but Android's own cache clearing. A download is copied to Downloads
  (and the installer opens that copy), so its cached copy is never needed again. `.q-thumb` is a fixed 160x120 box with
  `object-fit: cover`.
- 06:32 **Item 4 fixed** (step 2): measured in headless Chrome on the real page. Before, the strip's bottom ran 18 px past the
  card at 560x700, 157 px at 560x560 and 145 px at 480x750; after, the card holds it at every size from 400x560 to 680x760, and
  560x750 and 680x760 are drawn as before. A window too small scrolls (no scrollbar).
- **The rig**: `/tmp/polish-app-w/` (not committed): `up.sh` starts a temp hub `polishbox` on 127.0.0.1:47951 and `rig.py`, a
  fake session with SendMessage calls and queue items with files (`hub.pid`, `rig.pid`); `cdp.mjs` evaluates in the app's page
  through `adb forward tcp:9333` (needs the devtools build).
- **The Note20's settings before** (06:27): size override 1080x2316, density 420, font scale 1.0, screen timeout 600000,
  `zen_mode` 1, `show_ime_with_hard_keyboard` 1, keyboard Gboard. `wm density reset` sets 560, the panel's own, not 420: put
  density back with `wm density 420` (done, read back).
- 06:36 **Item 2 reproduced**: on a fresh start Back goes from `#queue` to home, then leaves. After `wm density 380`, after
  setting it back, and after a font scale of 1.15, the first Back leaves the app with `#queue` still open. (Navigation driven from
  devtools must carry a user gesture, or the webview skips the entry and Back leaves even on a fresh start.)
- 06:33 **Item 2 fixed** (step 3): with `handleBackNavigation = true` the first Back goes home and the second leaves on a
  fresh start, after density 380, after density 420 again and after font scale 1.15. The page still reloads at home when
  the activity is recreated.
- 06:36 **Item 1, the cause**: the WebView itself moves the focus. With `needInitialFocus` on (the default), it focuses the page's
  first element, here Back, whenever it is asked for focus outside touch mode. The first key of a physical keyboard ends
  touch mode, and with Samsung's keyboard the focus then jumped each time the keyboard went or came. A probe APK logging
  Android's focus changes showed none at that moment, only the configuration change, so the jump is inside the page. That the
  request comes from the setting is from knowledge of the WebView, borne out by the fix; its source wasn't read.
- 06:36 **Item 1 fixed**: `setNeedInitialFocus(false)`. The run (a uinput keyboard: connect, `asd`, disconnect, connect, `f`,
  Enter), once per build and keyboard app:

  | Build | Samsung | Gboard |
  | --- | --- | --- |
  | before | focus on Back at the disconnect, `f` lost, Enter went back home | `asdf` sent |
  | after | `asdf` sent, focus stays in the composer | `asdf` sent |
- 06:37 **Items 3 and 5 on the Note20** (`briefs/done/polish-leftovers-shots/`): `sendmessage.png` (the message only, and a refused send
  marked failed), `home.png` (`3 files`, `1 file`, nothing for none), `item.png` (540x1200 and 1600x500 images whole). `run.log`
  downloaded twice in a row, so a download whose cached copy was deleted fetches again. The cache's limit and its start-up
  clearing are covered by unit tests only: a release build's cache folder can't be read over adb.
- Step 1's tests in the coder's run: 829 of 829 Rust tests in the three crates, 81 of 81 node tests, lint clean.

### Open

- Over 100 MB of cache, a fetch may delete another file that a download running at the same time has fetched but not yet copied;
  that download then fails and can be tapped again.
- Android saves `run.log` as `run.log.txt`, since the hub calls it `text/plain`, while the app says "Saved to
  Downloads/run.log". Seen in passing, not changed.
- The user's own keyboard on the tablet wasn't tried (the simulated one only), nor the desktop window under WebKitGTK (headless
  Chrome only).
