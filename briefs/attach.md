# Brief: files on review queue items (images shown, other files downloaded)

Role: worker. Branch: `worktree-attach` from `main`. Files it may touch: `crates/claude-hub/`,
`crates/claude-transcript/` (queue types the clients share), `crates/claude-app/` (Rust, `ui/`, Android
sources and manifest), `crates/claude-tui/`, `plugins/hub/` (the `review` tool's schema), `docs/code.md`,
this brief.

## Where it stands

Not started. Plan and decisions: `plans/attach.md` (read it first; the decisions there are settled).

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

<Written by the worker before any code.>

## Findings
