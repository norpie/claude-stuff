# Plan: `attach`, files on review queue items (2026-12-22)

PLAN.md's `attach`: agents attach files to queue items; images show in the item, other files download, an APK
opens the installer.

## Where it starts

`QueueItem.links` holds a label and a target (a path or a URL), stored as text. The app opens a URL with
`open_url` and shows a path as code (`crates/claude-app/ui/queue.js` `linkNode`), so the phone can't reach a
local file. Tool images already travel as base64 in `ServerMsg::Image` (`ImageData`); the client's message
cap is 64 MiB (`claude-hub/src/client.rs` `MAX_MESSAGE`).

## Decisions

1. **The exit (lead's proposal, 12-22).** An agent posts an item with a screenshot and an APK; on the phone the
   screenshot shows in the item and opens full screen, and tapping the APK downloads it and opens the
   installer; the TUI saves both to `~/Downloads`.
2. **A new `files` field (user, 12-22).** The `review` tool's post takes `files` (path, optional label). Paths
   in `links` stay references and are not copied.
3. **APK: download, then install (user, 12-22).** The app asks for `REQUEST_INSTALL_PACKAGES` and opens the
   system installer after the download.
4. **Copies, not references (default).** The hub copies each file at post time into its state dir (0600, in a
   0700 folder) and deletes it with the item. Caps (default): 200 MB per file, 1 GB across the queue, 10 files
   per item.
5. **Chunked transfer (default).** A client fetches a file in 1 MiB chunks behind a new hub feature, so an
   APK isn't one message and older clients are unaffected.

## Stages

1. **Hub** (landed 12-22, ad47aed). Post with `files`, store and expire the copies, serve them in chunks, the mod tool's
   schema, a `claude-hubctl` command to fetch one. Exit: tests for post, caps, expiry, a fetch by chunks and a
   refused path.
2. **App** (landed 12-22, 13bfcbb). Thumbnails and the full-screen viewer for images; name, size and Download for other
   files (to Downloads); an APK opens the installer. Exit: checked on the Note20.
3. **TUI** (landed 12-22). The item's files listed; a key saves one to `~/Downloads` and opens it with `xdg-open`.
   Exit: tests and a run against a test hub.

## Left open

- The app's cache of fetched files (`queue-files` in its cache dir) is never cleared: `polish`.
- Saving a viewer image on Android has no native path, so the button is hidden there: `polish`.
- A queue thumbnail crops to the transcript's square thumbnail; the home list rows show no file count: `polish`.
- The first post through the real `review` tool, after the deploy.

## Log

- 2026-12-22 19:56 Planned with the user; one worker on `briefs/done/attach.md` for all three stages.
- 2026-12-22 21:14 Stage 1 landed (ad47aed); the first landing run failed once on `claude-tui::keys s_from_the_list_pane_reaches_the_stop_check` (TLS peer closed, load 47), the rerun passed. Workers resumed on the viewer and on stage 2 part A and stage 3.
- 2026-12-22 21:42 Stages 2 and 3 landed (de8c5a0). The 11 earlier failures were load (555 of 555 passed on the WIP unchanged). On the Note20 the thumbnail opens the viewer and a 49 MB APK downloads with a matching md5 and opens the installer (`briefs/done/attach-shots/`); the TUI saved both files byte for byte from a temp hub. Closed.
