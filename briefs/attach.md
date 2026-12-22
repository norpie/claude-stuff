# Brief: files on review queue items (images shown, other files downloaded)

Role: worker. Branch: `worktree-attach` from `main`. Files it may touch: `crates/claude-hub/`,
`crates/claude-transcript/` (queue types the clients share), `crates/claude-app/` (Rust, `ui/`, Android
sources and manifest), `crates/claude-tui/`, `plugins/hub/` (the `review` tool's schema), `docs/code.md`,
this brief.

## Where it stands

Paused by the user (12-22, about 21:15). Handover:

- **Stage 1, hub (steps 1–3): done**, on branch `worktree-agent-a88f9d31a45aa85d6`: `c691e57` (store,
  protocol, chunked fetch, feature `queue_files`), `dcb33a4` (mod 0.16.0, `files` on the `review` post),
  `2bed9eb` (`watch` `queue-file`), `c4c2061` (integration test), `b6bc7b6` (code map). Lint clean; all
  `claude-hub` tests pass in the coder's runs. `workflow-land --check` not yet passed: the first run stopped
  at the lock's 20-minute limit while building this worktree's `target/` from cold (log
  `~/.local/state/workflow-land/claude-0e01cf3f/logs/20261222-203324-worktree-agent-a88f9d31a45aa85d6-a1cc31f2c.log`);
  the second was stopped for the pause. Run it again first. Two `claude-tui` `look` timing tests failed in
  the coder's workspace run under load (see Findings, 20:35); compare on `main` if they come back.
- **Stage 2, app (step 4): part A in progress** with the coder (worktree
  `.claude/worktrees/agent-aa83ed3430797f35b`, branch `worktree-agent-aa83ed3430797f35b`): the 0-based file
  index in `watch`'s item lines, `Want::QueueFile`, `Hubs::queue_file`, the `queue_image`/`queue_download`
  commands, the Android `save` command and `REQUEST_INSTALL_PACKAGES`, a test in `tests/hubs.rs`. Its state
  at the pause is in the next Findings entry. Part B is `ui/queue.js` (thumbnails, file rows with Download)
  and the Note20 run. **Rebase onto `main` once the viewer (`briefs/viewer.md`) has landed**, and open
  queue images with `Viewer.open(url, { label })`; don't edit the viewer code.
- **Stage 3, TUI (step 5): not started.** The lead asked for it before part B of stage 2.

Plan and decisions: `plans/attach.md` (read it first; the decisions there are settled).

## The deliverable

Agents attach files to queue items through a new `files` field on the `review` tool's post (path, optional
label). The hub copies each file at post time and serves it; the app shows images inline (thumbnail, the
existing full-screen viewer) and downloads other files to Downloads, opening the installer for an APK; the
TUI saves a file to `~/Downloads` and opens it with `xdg-open`. Work the stages in `plans/attach.md` in order
and commit each on its own.

## The evidence

- `QueueLink` and `QueueItem`: `crates/claude-hub/src/protocol.rs` (near line 766); `ReviewAction::Post`.
- The queue store and its limits: `crates/claude-hub/src/server/queue.rs` (`MAX_LINKS` and the rest at the
  top, `post` near line 130, items dropped 48 h after `cleared_ms`).
- Stored prompt images, a model for the file store and path checks: `crates/claude-hub/src/server/images.rs`.
- Image transport today: `ClientMsg::Image`/`ToolImage` → `ServerMsg::Image(ImageData)`; the client's
  message cap `MAX_MESSAGE` (64 MiB) in `crates/claude-hub/src/client.rs`.
- The app's item view: `crates/claude-app/ui/queue.js` (`linkNode`, the `#item/<hub>/<id>` screen); the
  viewer and thumbnails in the transcript UI (`thumbNode`, see `docs/code.md` around lines 350–360).
- The `review` tool's definition: `plugins/hub/hooks/register.ts`.
- Where each piece of code lives: `docs/code.md`.

## What a good answer looks like

- Hub: a post with files copies them (0600 in a 0700 folder under the state dir), refuses a missing file, a
  directory, more than 10 files, a file over 200 MB or a queue total over 1 GB with a clear error; the copies
  go when the item is dropped and on start for items no longer in `queue.json`. A client fetches by item and
  index in 1 MiB chunks behind a new feature in `HubInfo.features`. Tests cover each of these.
- App: checked on the Note20 (`workflow-lock --need note20`, `ANDROID_SERIAL`): an item with a PNG and an APK
  posted to a test hub shows the thumbnail and viewer, downloads the APK to Downloads and opens the installer.
  Screenshots in `briefs/attach-shots/`.
- TUI: the files listed in the item, the save-and-open key, tests.
- `docs/code.md` updated for what moved or was added.

## Steps

Design (stage 1, settled here; the plan leaves these open):

- Wire types in `protocol.rs`: `QueueFile { id, name, label: Option, size: u64, media_type: String }` and
  `QueueItem.files: Vec<QueueFile>` (serde default, skipped when empty). `ReviewAction::Post.files:
  Vec<FileRequest { path, label: Option }>` (default empty). `ClientMsg::QueueFile { item_id, index: u32,
  offset: u64 }` answered by `ServerMsg::QueueFile(QueueFileChunk { item_id, index, offset, size, file_id:
  Option, data: Option<base64>, reason: Option })`; a chunk is at most `FILE_CHUNK` = 1 MiB of bytes, the last
  one ends at `size`. Reasons: `unknown_item`, `unknown_file`, `bad_offset`, `read_failed`. Feature
  `queue_files`. The client drives the chunks (one request each), so the hub never queues a whole file.
- `id` is 16 random hex chars, the copy's file name in `<state_dir>/queue-files/` (0700, files 0600, no
  extension). `name` is the source's file name; `media_type` from the extension (png, jpg/jpeg, webp, gif
  as images; apk `application/vnd.android.package-archive`; pdf, txt/md/log `text/plain`, else
  `application/octet-stream`).
- Post: a relative path is taken against the session's cwd. Refusals (`ReviewReply.error`):
  `too_many_files` (>10), `file_not_found`, `not_a_file` (a directory, FIFO or device; symlinks followed),
  `file_too_big` (>200 MB, `MAX_FILE`), `queue_full` (all items' copies, minus the files of the item being
  replaced, plus the new ones, > 1 GB, `MAX_FILES_TOTAL`), `copy_failed`. Copies are made on a blocking thread
  before the state and queue locks are taken (the total is read under the queue lock first and checked again in
  `Queue::post`); a refused post deletes the copies it made. A post replaces the item's files like its links (a
  post without `files` drops them); the replaced copies are deleted after the post.
- Copies go when `expire` drops an item, and on start every file in `queue-files/` that no item in
  `queue.json` names is deleted.
- `claude-hub watch` gets `queue-file <item> <index> <out file>`: it asks chunk 0 and each next one from
  `Known::note` (which now returns messages to send), writes the file, and prints `file <item>[<index>] saved
  <out> (<size> bytes)` or the refusal; a `file_id` that changes mid-transfer stops it with `changed`. (The
  plan's "claude-hubctl command" is this: the hub has no `claude-hubctl` binary.)

1. **Hub store and protocol** (`crates/claude-hub/src/protocol.rs`, `src/server/queue.rs`, a new
   `src/server/queue_files.rs`, `src/server/mod.rs`, `src/server/clients.rs`; the `ClientMsg` match lists in
   `clients.rs`, and any `QueueItem { .. }` literals in `crates/claude-transcript`, `claude-app`, `claude-tui`
   tests that need `files: vec![]`). The types, copying with the checks, deletion on expiry, replacement and at
   start, the chunked fetch, feature `queue_files`. Unit tests in `queue_files.rs` and `queue.rs`: each refusal,
   0600/0700 modes, a copy matching the source, the total cap counting a replaced item's files out, expiry and
   start-up cleanup deleting copies, a chunk read at 0, at a middle offset, the last, past the end
   (`bad_offset`), and a bad index. Check: lint, `cargo nextest run -p claude-hub`.
2. **Hub over the wire and watch** (`crates/claude-hub/tests/serve.rs`, `src/watch.rs`). An integration test: a
   post over `/mod/review` with a 2.5 MiB file and a PNG, the item in `QueueChanged` with both files, fetched
   by chunks over the WebSocket (three chunks) and equal to the source; a post refused for a directory and a
   missing path; the copy gone after the item expires (use the queue's expiry with a far `now` through the
   existing test hooks, or a reloaded `queue.json`, whichever the tests already allow). `watch`'s
   `queue-file` command parse test, and the item lines in `watch` show the files (`file <n>: <name> <size>`).
   Check: lint, the workspace tests.
3. **The mod** (`plugins/hub/hooks/register.ts`, `docs/code.md`). `files` in the `review` schema (array of
   `{ path, label? }` objects, a bare string accepted as a path), passed in `reviewBody`; the post's result
   names the files; the description says images show in the item, other files download, an APK opens the
   installer, and that a post replaces the files. `MOD_VERSION` 0.16.0. `docs/code.md` for steps 1–3. Check:
   `workflow-land --check`; a real post from this session to a temp hub is in step 5's run.
4. **App** (`crates/claude-app/src/hubs.rs`, `src/lib.rs`, `src/notifier.rs` or a new `src/files.rs`,
   `ui/queue.js`, `ui/style.css`, `gen/android/.../NotifierPlugin.kt` or a new `FilesPlugin.kt`, the manifest,
   `crates/claude-transcript/src/starts.rs` for a `Want` per chunk). A `queue_file(hub, item, index)` command
   that fetches every chunk (one `Want` at a time) into the app's cache dir, size checked; images come back as a
   `data:` URL thumbnail opened with `Viewer.open` (from `ui/viewer.js`, landed by another worker; not
   edited here); other files a row with name, size and Download, which saves into Downloads through
   MediaStore (Kotlin), and for an APK starts `ACTION_VIEW` on the saved URI with the package-archive type and
   read grant; `REQUEST_INSTALL_PACKAGES` in the manifest. Files show only when the hub has `queue_files`.
   Check: lint, tests, the APK built, and on the Note20 an item with a PNG and an APK: thumbnail, viewer,
   download to Downloads, the installer opening; screenshots in `briefs/attach-shots/`.
5. **TUI** (`crates/claude-tui/src/queue_ui.rs`, `src/sessions.rs` or wherever the hub's messages land, a
   test in `tests/queue.rs`). The item card lists its files (`name · size`, label when set); `f` (and `1`–`9`
   when several) saves the chosen one to `$XDG_DOWNLOAD_DIR` or `~/Downloads` (`CLAUDE_TUI_DOWNLOADS` overrides,
   for tests), a name that exists gets ` (1)`, then opens it with the opener `open_url` uses
   (`CLAUDE_TUI_OPENER`); progress and errors in the card. Check: lint, `tests/queue.rs` with a temp hub
   and a stub opener, and a run of the real binary against a temp hub.

Who builds them: steps 1, 2, 4 and 5 go to one `coder`, resumed step by step in its worktree, since they are
code changes of some size; step 3 (a schema and a few lines of TypeScript, plus notes) and the device runs of
steps 4 and 5 stay with me.

## Findings

- 20:15 Step 1 landed on the branch (`c691e57`, coder): `server/queue_files.rs` (`copy_in`, `delete`,
  `cleanup`, `read_chunk`, `chunk_for`), 13 unit tests, 369 hub tests pass. The handler reads the replaced
  item's file ids (`Queue::file_ids_of`) just before the post and deletes them after it; `Post.files` holds
  finished copies. A source is checked with `metadata` before `open`, so a FIFO is refused without blocking
  (a swap between the check and the open isn't guarded). `watch.rs` has a placeholder line for the chunk.
  Step 3 (the mod, `dcb33a4`) done by me; checked with `node --experimental-strip-types --check`.
- 20:35 Step 2 (`2bed9eb`, `c4c2061`, coder): `serve.rs`
  `files_are_copied_fetched_in_chunks_replaced_and_swept` (relative and absolute paths, 2.5 MiB in three
  chunks, `unknown_file`, `not_a_file`, `file_not_found`, an update without files emptying the folder, the
  start-up sweep), `watch` `queue-file` with three unit tests. The coder's workspace run: 1509 of 1511 passed;
  `claude-tui` `look::a_long_transcript_fills_and_scrolls_quickly` (100 ms wheel-tick limit) failed and
  `look::the_place_stays_whole_with_the_box_focused` timed out at 120 s (passed alone in 94 s), with the load
  at 9–11 from other work; the branch only adds `files: vec![]` to two TUI test literals. To compare on `main`
  if `workflow-land --check` shows them again.
- 21:00 Paused. Step 4a is committed as WIP `5df2cd8` on the coder's branch `worktree-agent-aa83ed3430797f35b`,
  not on mine. That branch is my branch plus this one commit, so fast-forward to take it. It has the 0-based index
  in `watch`, `Want::QueueFile` and `HubQueue::file`, `Hubs::queue_file_info`/`queue_file`/`SavedFile`, a new
  `src/files.rs`, the `queue_image` and `queue_download` commands, `notifier::save` with a `save` command in
  `NotifierPlugin.kt`, `REQUEST_INSTALL_PACKAGES`, a `base64` dependency, and the test
  `files_of_a_queue_item_are_fetched_in_chunks_and_cached`, which passed. Lint was clean. The APK has not been
  built, so the Kotlin and the manifest are untested. The last run of `-p claude-app -p claude-transcript -p
  claude-hub` was stopped at 465 of 555 tests: 454 passed and 11 failed on a busy machine. Three of the failures
  are known: `locks_reach_clients_on_login_and_on_each_change_of_the_records`,
  `commands_through_the_hub_and_after_a_reconnect` and
  `a_hub_restart_neither_reposts_nor_cancels_a_standing_review`. An earlier run also failed
  `a_question_is_posted_with_buttons_and_answered_from_it`. They may be timeouts under load, but that is not
  confirmed. Next: review `5df2cd8`, rerun those tests on a quiet machine (and on `main` if they fail), build
  the APK, then do stage 3 (TUI) and part B of stage 2 after the viewer lands.
