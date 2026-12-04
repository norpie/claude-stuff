# Brief: `polish` item 23: images Claude reads show in the app

Role: worker. Branch: `worktree-polish-images` from `main`. Files it may touch: `crates/claude-app/` (not
`gen/`), and in `crates/claude-hub/` and `plugins/hub/` only what this needs. Another worker (`notify2` stage
2, `briefs/notify2-s2-hub.md`) is changing `crates/claude-hub/src/protocol.rs`, `state.rs`, the server and
`plugins/hub/hooks/register.ts`; if you need a change there, keep it small and message the lead first so the
two are sequenced. Not `docs/code.md`, `STATUS.md`, `plans/` or other briefs: list what `docs/code.md` should
gain in Findings and the lead adds it.

## The symptom

The user, 12-04 19:40, looking at the lead's transcript in the app: the lead read a mockup with
`Read /tmp/spend-mock/header.png`, and the app's tool row shows the input and `OUTPUT (empty)`, so the user
couldn't see the mockup (screenshot: `/run/user/1000/claude-hub/images/app-1796409107752-0-1.png`, read-only).

In the session's file the tool result holds the image: `message.content[].content[]` with
`{"type":"image","source":{"type":"base64","media_type":"image/png","data":...}}` (160 KB of base64 for a
1800 px PNG). Check where it's lost: the mod's live row, the hub's row handling or size limits, the history
pages, or the app's tool-output rendering.

What has to exist: a tool result that carries an image shows it in the app, as a preview in the tool row
(visible without expanding it, since seeing the image is the point) that opens full screen as sent prompt
images do (`ui/transcript.js`, the viewer from `polish` item 17). The same for a `SendUserFile` call's image
files: the tool shows what was sent. Images are large: don't put megabytes into the transcript deltas the
app gets for every row; fetch on demand if that's what it takes (as item 17 fetches prompt images), and say
in Findings how big the rows and fetches are.

## The evidence

`docs/code.md` (hub, mod, app), `briefs/done/polish-hub.md` (item 17: the image fetch, `ClientMsg::Image`,
the viewer), `briefs/done/polish-sessions.md` (prompt images), `briefs/done/app-s3-transcripts.md` (tool
rows). The lead's session file `~/.claude/projects/-home-norpie-repos-claude/66392b62-9916-4d4a-99da-a4d7858c3e48.jsonl`
(read-only) has several image reads near its end.

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- **The test phone** is the Note20 on USB, `ANDROID_SERIAL=R5CN807MWEY` on every adb command,
  `claude-app-install` included. Never the S24. Take `flock /tmp/note20.lock` per check and give it back
  between checks. Pair it only with your temp hubs and unpair at the end. Screenshots in `/tmp/polish-images/`.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

On the Note20 against a temp hub: a session that reads a PNG shows it in the tool row, live and after
reopening the transcript (history pages), and a tap opens it full; a session that sends one with
`SendUserFile` shows it too (if `SendUserFile` isn't available in a test session, say so). Tests for the
row handling. Lint and all tests pass; older hubs and apps still talk to each other. Findings: where the
image was lost, sizes, lines for `docs/code.md`, what is left open.

## Steps

Design. A tool result's images stay out of the rows: the row's `tool_result` block gains `images`, one
`{media_type, bytes}` per image (bytes decoded), and the app fetches an image on demand by the tool call's
id. The hub finds it in the conversation's transcript: the `tool_result` line's image (a `Read`), or for a
`SendUserFile` call the file its input's `files[index]` names, read from disk (an image by its first bytes,
at most 10 MB). The reply is the existing `ServerMsg::Image(ImageData)` with a new `tool` field echoing the
request, so an older app never sees anything new. A hub that offers this says `tool_image` in
`HubInfo.features`; an older hub gets no request. Old JSON without `images` parses (serde default).

1. **Protocol and history rows.** `crates/claude-hub/src/protocol.rs`: `Block::ToolResult.images:
   Vec<ResultImage>` (`#[serde(default, skip_serializing_if = "Vec::is_empty")]`), `ResultImage { media_type:
   String, bytes: u64 }`; `ToolImageRef { session_id, agent_id: Option, tool_use_id, index: u32 }`;
   `ClientMsg::ToolImage(ToolImageRef)` (or struct variant with the same fields); `ImageData.tool:
   Option<ToolImageRef>` (default, skipped when none; `path` empty for a tool image).
   `crates/claude-hub/src/history.rs`: `convert_block` fills `images` from a `tool_result`'s `content` array's
   `{"type":"image","source":{"type":"base64","media_type","data"}}` blocks (bytes = decoded length from the
   base64 length and padding). Every other place that builds or matches `Block::ToolResult` compiles (add
   `images: vec![]` or `..`). Tests: an old `tool_result` without `images` parses; one with images round-trips;
   `row_from_line` on a line with an image result gives the text and one image with its size. Check:
   `nix develop -c cargo nextest run -p claude-hub` and the workspace builds.
2. **The mod.** `plugins/hub/hooks/register.ts`: `convertBlock`'s `tool_result` adds `images` the same way
   (only when there are any); `convertBackfill` unchanged. `MOD_VERSION` 0.8.0. Check: the history test that
   compares pages with the mod's live rows still passes; the file parses (`bun build --no-bundle` or
   `node --check` after stripping types if no TS tool is at hand; say which).
3. **The hub's fetch.** A new `crates/claude-hub/src/server/tool_images.rs` (or in `history.rs`):
   `find(transcript: &Path, tool_use_id, index) -> Result<(media_type, Vec<u8>), &'static str>`: scan lines
   from the end for the id (substring first, then parse); a `tool_result` of that id with images gives image
   `index` (decoded base64); the `tool_use` of that id named `SendUserFile` gives `input.files[index]` read from
   disk if its first bytes are png/jpeg/gif/webp and it is at most 10 MB; reasons `not_found`, `not_image`,
   `too_big`, `read_failed`. `crates/claude-hub/src/server/clients.rs`: handle `ClientMsg::ToolImage` on a
   blocking thread (`later.blocking`), resolving the session's (or agent's) transcript as `read_history` does,
   answering `ServerMsg::Image(ImageData { path: "", tool: Some(ref), .. })`; log one line with the size and
   time. `crates/claude-hub/src/server/mod.rs`: add `"tool_image"` to the features. `crates/claude-hub/src/watch.rs`:
   `tool-image <session> <tool_use_id> [<index>] [<agent>]` printing media type and size. Tests: unit tests on a
   temp transcript (a Read result's image, a SendUserFile png, a non-image file refused, an unknown id); one in
   `tests/serve.rs` over the WebSocket. Check: hub tests pass.
4. **The app's side.** `crates/claude-app/src/transcript.rs`: `Item::Tool.images: Vec<ToolImage { index:
   u32, label: String }>` (skipped when empty): from the result's `images` (label the target's file name), or for
   a `SendUserFile` call each `input.files` entry with an image extension (label the file name), also for an
   "Earlier call" result. `crates/claude-app/src/starts.rs`: `Want::ToolImage(ToolImageRef)` matched on
   `ImageData.tool`. `crates/claude-app/src/hubs.rs`: `tool_image(hub_id, ref) -> data URL` like
   `prompt_image`. `crates/claude-app/src/lib.rs`: the `tool_image` command. Tests: the items for a Read with an
   image result and for a SendUserFile call; `tests/hubs.rs` fetches a tool image from a real hub. Check: app
   tests pass.
5. **The page.** `crates/claude-app/ui/transcript.js`: a tool item with `images` on a hub with `tool_image`
   shows thumbnails under the tool line whether expanded or not (the same `img-thumb` button and cache as
   prompt images, keyed by hub, session, agent, tool id and index), a tap opens `openViewer`; a failed fetch
   becomes a chip with the label; `estimate` counts the thumbnail strip; the expanded output says nothing new.
   `crates/claude-app/ui/style.css` only if the strip needs spacing. Check: lint and all tests; the desktop
   build loads the page without errors.
6. **Live check (worker).** Temp hub, test session with the repo's mod (`--plugin-dir`), the Note20: a Read of a
   PNG shows live, after reopening (history), opens full; a SendUserFile png shows. Screenshots in
   `/tmp/polish-images/`. Findings: sizes of rows and fetches.

Steps 1 to 5 write code: a `coder` builds them, one step at a time; step 6 is runs, so it stays with me.

## Findings

- 19:40 Where the image is lost: the mod's `convertBlock` keeps only a tool result's text blocks
  (`resultText`, `plugins/hub/hooks/register.ts`), and the hub's `history.rs` `result_text` mirrors it, so
  both live rows and history pages carry an empty `text`; the app shows `(empty)`. The image is in the
  transcript twice per line (`message.content` and `toolUseResult.file.base64`), 24 KB to 190 KB of base64
  in the lead's session. A `SendUserFile` result is text only (`1 file delivered to user.\n  <path> →
  file_uuid: ...`); its input is `{"files": [...], "caption", "status", "display"}`, so its image is only on disk.

- Step 1 (coder), `68a913f`: `Block::ToolResult.images` (`ResultImage`), `ToolImageRef`,
  `ClientMsg::ToolImage`, `ImageData.tool`; `history.rs` counts a result's base64 images (bytes from the
  base64 length less padding; `url` sources skipped). 568 tests, lint clean (coder's run). Reviewed.
- Step 2 (coder), `327d917`: the mod's `resultImages`, `images` only when non-empty, mod 0.8.0 (the lead:
  whichever of this and notify2 lands second takes the next free version). Parsed with
  `node --experimental-strip-types --check`; no test compares the mod's TS output with `history.rs`, so the
  live check (step 6) is what shows they agree.
- Step 3 (coder), `d7b83d0` (cherry-picked onto my notes): `history::tool_image` (backward scan for the
  quoted id, `message.content` only; a result without images is passed over so a `SendUserFile` call is
  found at its `tool_use`; the file is fstat-checked, at most 10 MB, sniffed for png/jpeg/gif/webp),
  `conversation_file` shared with `read_history`, `ClientMsg::ToolImage` on a blocking thread with a log line,
  feature `tool_image`, `watch tool-image`. 570 tests, lint clean (coder's run). Reviewed.
- 19:41 Hub live check (temp hub `/tmp/polish-images`, build of `2c0aac2`, port 47951, `watch --json`; a haiku
  session in `/tmp/polish-images/root/proj` with the worktree's mod 0.8.0): `Read grad.png` (a 400x240 PNG
  I made): the live row's result is `"text":"","images":[{"media_type":"image/png","bytes":115366}]` (the
  field adds about 50 bytes to the row); a history page has the same block; `tool-image <s> <id> 0` gave
  the PNG, hub log `tool image e4d46ec2 toolu_01[0]: image/png, 115366 bytes in 8 ms` (base64 on the wire,
  about 154 KB). `features` lists `tool_image`. SendUserFile: not in this session's tools (Haiku said so);
  see below.
- Step 4 (coder), `bda552b`: `Item::Tool.images` (`ToolImage { index, label }`): a result's images labelled
  with the Read's file name, a `SendUserFile` call's image-extension files by their index in `files`, an
  "Earlier call" result's as `image N`; `Want::ToolImage`, `Hubs::tool_image`, the `tool_image` command.
  571 tests, lint clean (coder's run). Reviewed.
- 19:55 SendUserFile. Not offered in test sessions: the user's settings have `remoteControlAtStartup: true`
  and the test sessions turn it off, and SendUserFile delivers through Remote Control, so a real call would
  reach the user's own account; not tried. Instead a crafted transcript (`/tmp/polish-images/craft.py`: the
  Read session's file under a new id plus a `SendUserFile` call of `grad.png`, `notes.txt`, `second.png` and
  its text result), resumed in tmux so the hub knows it: `tool-image` gave index 0 and 2 as PNG and 1
  `not_image`, 0 ms each on a small file.
- Step 5 (coder), `c700cd6`: `thumbNode` shared by prompt and tool images; `toolImages` puts a strip under
  the tool line (outside its button, so a tap doesn't toggle the row), cache key `tool\n<hub>\n<session>\n
  <agent>\n<id>\n<index>`, nothing new where the hub lacks `tool_image`; `estimate` +112 px.
- 19:46 Rebased onto `main` after notify2 stage 2 (conflicts were enum arms, the features list and an import;
  both sides kept). The mod is 0.9.0 (notify2 took 0.8.0). One fmt fix folded into the hub commit. Lint
  clean, 595 tests pass.
- 19:48 to 19:51 The Note20 (APK built 19:48 from the rebased branch; temp hub restarted on the same build;
  paired with the temp hub only, unpaired at the end; screenshots in `/tmp/polish-images/`):
  - History: the Read session opened after the hub restart, so its rows came from history pages; the
    `Read grad.png` row shows its thumbnail under the line, unexpanded (p08). A tap opens it full screen
    (p09); Back closes it.
  - Live: with the transcript open, a new `Read second.png`: the row arrived with its thumbnail (p11).
  - SendUserFile (the crafted, resumed session): the call `Two gradients` shows `grad.png` and `second.png`
    and leaves out `notes.txt` (p13).
  - Each fetch logged about 115 KB in 0 to 8 ms on these small transcripts.
- Clean-up: tmux server, sessions, `watch`, the fifo writer and the hub stopped by PID; the test project's
  folder in `~/.claude/projects/` deleted; the coder's worktree and branch removed.

### Sizes

- A row grows by about 50 bytes per image (`{"media_type":"image/png","bytes":115366}`); no image bytes are in
  rows, deltas or history pages.
- A fetch is the decoded image as base64 in one `ServerMsg::Image`: 115 KB of PNG is about 154 KB on the
  wire. A Read image is what Claude Code stored (it scales large images), so 25 KB to 200 KB in the lead's
  session; a SendUserFile file is capped at 10 MB. Fetched once per image while the app runs (kept in the
  page's `thumbs` map).
- The fetch scans the transcript backwards for the quoted tool id, so a recent call is found near the end;
  an old one in a large file (the lead's is 15 MB) reads most of it. Not timed on a large file.

### Compatibility

- Older app with this hub: `images` and `ImageData.tool` are extra fields it ignores; it never sends
  `tool_image`. This app with an older hub: no `tool_image` feature, so no strip and no request. An older mod
  with this hub: live rows have no `images` (no strip until the transcript is reopened from history pages,
  which this hub fills in).

### For `docs/code.md` (the lead adds these)

- protocol: `Block::ToolResult.images` (`ResultImage`: media type, decoded bytes), `ToolImageRef`,
  `ClientMsg::ToolImage` answered by `ServerMsg::Image` with `ImageData.tool` echoing it; feature `tool_image`.
- `history.rs`: `result_images` (a result's base64 images counted, not carried); `tool_image` (an image of a
  call from the transcript: the result's, or a `SendUserFile` file from disk, sniffed, 10 MB cap).
- `server/clients.rs`: `conversation_file` (a session's or agent's transcript, shared by history and tool
  images); `ToolImage` on a blocking thread.
- `watch.rs`: `tool-image <session> <tool_use_id> [<index>] [<agent>]`.
- Mod 0.9.0: a tool result's `images` (media type and size) in its rows.
- app `transcript.rs`: `Item::Tool.images` (`ToolImage`: index, label); `starts.rs` `Want::ToolImage`;
  `hubs.rs` `tool_image`; the `tool_image` command; `ui/transcript.js` `thumbNode`, `toolImages` (thumbnails
  under a tool's line, opening the viewer).

### Left open

- A real `SendUserFile` call was not seen live: it needs Remote Control, which would reach the user's own
  account. The crafted transcript covers the hub and app; the input shape is from the lead's session.
- The expanded Read row still says `(empty)` under Output when the result is only an image; the thumbnail
  above it shows the image, so it is left.
- `SendUserFile` reads the named file from disk when asked, so a file changed or deleted since shows the new
  content or a chip. Any paired device can already have Claude read files, so this opens nothing new; the
  read is limited to paths in a `SendUserFile` call in the session's transcript, sniffed as an image.
