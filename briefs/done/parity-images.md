# Brief: images in the TUI (`parity` stage 6)

Role: worker. Branch: `worktree-parity-images` from `main`. Files it may touch: `crates/claude-tui/src/render.rs`,
`transcript_pane.rs`, `prompt_ui.rs`, `session_ui.rs`, a new module for images, `lib.rs` (its `mod` line),
`crates/claude-tui/Cargo.toml` (a new dependency goes in the root `Cargo.toml`'s `[workspace.dependencies]`), and
`crates/claude-tui/tests/`. `ui.rs` is shared: small wiring lines only, and say so in your brief. Running at the
same time: stage 5 (`usage_ui.rs`, `usage_text.rs`) and stage 7 (`crates/claude-app/`); don't touch those.

## Where it stands

tuidom already draws images (no tuidom change needed, see Findings). All five steps done (`e5d68e4`, `90c275f`, `3210491`, `7683692`, `afe793d`, `a954ffd`); `workflow-land --check`
next, then the report. Open: nothing seen by eye in a real terminal (see Findings, "Not seen").

## The symptom

`briefs/parity.md` items 16 and 17:

- 16: images in tool results and `[Image: path]` prompt lines are ignored or printed raw (`render.rs`, near the
  lines the gap list names); `Want::ToolImage` and `Want::Image` exist to fetch them.
- 17: the TUI never sends images (`prompt_ui.rs`, `images: Vec::new()`); attaching one needs a path or a
  clipboard read.

## The user's decision (12-13)

Inline graphics where the terminal supports them, a chip otherwise. The chip shows the kind and size and opens
the image in the desktop viewer (`xdg-open`, or `CLAUDE_TUI_OPENER` as stage 4's queue links do). Detect support
(kitty graphics, sixel, iTerm2; the user's terminal is kitty-compatible, check what it is) and fall back to the
chip without asking.

The TUI is drawn by tuidom (`github.com/norpie/tuidom`, the user's own library, pinned in the root `Cargo.toml`).
Find out first whether it can place terminal graphics or leave a region for them. If inline images need a change
to tuidom, stop and message the lead with what change and why before writing it: that is another repo.

## What a good answer looks like

Images in a transcript show inline in a supporting terminal, sized to fit and redrawn correctly when the view
scrolls or resizes, and as a chip elsewhere; a chip opens the viewer. The prompt can attach an image (a path, the
clipboard, or both; write down which and why). Tests cover the chip path, the detection, and sending; the inline
path as far as a test can. Lint and tests pass; `workflow-land --check` before reporting. Say what was and wasn't
seen by eye.

## Steps

Design (decided here; the coder follows it):

- **Mode**: `Inline` when the terminal info (`doc.terminal()`, updated through `doc.on_terminal_info`) resolves
  the way tuidom's `ImageProtocol::Auto` does to anything but half-blocks: `graphics.placeholders`, or
  `graphics.iterm2` with no multiplexer, or `graphics.sixel`. Otherwise `Chip` (also before the probe has
  answered, and in headless tests that declare nothing). tuidom's own rule (`Document::image_drawing`) is
  `pub(crate)`, so `images.rs` mirrors it in a pure function. `CLAUDE_TUI_IMAGES=chip` forces chips,
  `=inline` forces inline (tuidom then still picks the protocol by `Auto`).
- **Where images sit in an item**: a prompt's `[Image: <path>]` lines are taken out of its text and become
  image slots under the text, on the card. A tool call's `images` become slots under its first line (before
  the expanded input/output), whether expanded or not, as the app shows them; a closed run shows none.
- **Rows**: the pure `Pane` reserves rows for each slot: 1 in `Chip` mode, `IMAGE_ROWS` (12) in `Inline`
  mode, as blank placeholder lines (card-styled for a prompt), and lists the slots on the `Row`
  (`images: Vec<RowImage { at, rows, source, label }>`, `at` the line index). Changing the mode relays out
  like a width change (versions bump). The view swaps each block of placeholder lines for one image block.
- **The image block** (view, `session_ui.rs`, built from helpers in `images.rs`): it asks the hub for the
  image when it mounts (`Want::Image { path }` for a prompt, `Want::ToolImage(ToolImageRef { session_id,
  agent_id, tool_use_id: item id, index })` for a tool, through `sessions.ask` / `links.send` as
  `prompt_ui::ensure_commands` does), only when the hub lists the feature (`image`, `tool_image`); without
  it, the chip shows the label alone. Inline and decoded: an `image` node, height `rows`, width following the
  aspect ratio, `max_width` the content width, `ImageFit::Contain`. Otherwise one chip row:
  `▣ <label> · PNG 1280×720 · 240 KB` once fetched, `· loading` while waiting, `· <reason>` when it failed
  (the hub's `reason`, `no_answer`, `disconnected`, or `can't decode`). A click on the block opens it.
- **Decoding** happens once per (hub, want), into a cache in `images.rs` holding the bytes, media type and
  `Arc<ImageData>` (`ImageData::from_bytes`, tuidom's `decode` feature), so the same `Arc` is returned on
  every render.
- **Opening**: `v` in the transcript pane opens the selected item's images; a click opens one. The bytes are
  written to `$XDG_RUNTIME_DIR/claude-tui-images/` (else the temp dir), named by a hash of the bytes with the
  media type's extension, and opened with `queue_ui::open_url` (which honours `CLAUDE_TUI_OPENER`). An image
  not fetched yet is asked for and the error line says `Image not loaded yet`.
- **Attaching (item 17), both ways**: (a) a line of the prompt box that is a path to an existing image file
  (absolute, `~/…`, `file://…`, or wrapped in single quotes, as terminals write a dropped file; extension
  png/jpg/jpeg/gif/webp) is attached and taken out of the text at send, since a terminal drop or paste
  arrives as typed text (tuidom has no paste event); (b) Ctrl-V while the box has the keyboard reads an image
  from the clipboard: `CLAUDE_TUI_CLIPBOARD_IMAGE` (a command, for tests) if set, else `wl-paste --no-newline
  --type image/png` under Wayland (`WAYLAND_DISPLAY`), else `xclip -selection clipboard -t image/png -o`.
  Both show as chips in a strip under the box, live (`▣ shot.png · PNG 240 KB`, or `▣ x.png · too big`);
  Backspace in an empty box drops the last clipboard image. Limits as the hub's (`PromptImage`): at most 4,
  5 MB each, type sniffed from the bytes (png/jpeg/gif/webp), else refused with the reason. A note to an agent
  takes no images: with any attached, it isn't sent (`Not sent · images go to the main conversation`). A prompt
  of images alone may be sent. Clipboard images are kept with the draft and cleared on a send.

1. **Core module** `crates/claude-tui/src/images.rs` (+ `lib.rs` mod line; `base64 = "0.22"` in the root
   `Cargo.toml`'s `[workspace.dependencies]` and `base64.workspace = true` in `crates/claude-tui/Cargo.toml`;
   0.22.1 is already in `Cargo.lock`). Pure parts with unit tests: `Mode` and `mode_for(info, env_setting)`;
   `ImageSource { Prompt { path }, Tool { index } }` and `want(source, session_id, agent_id, item_id)`;
   `sniff(bytes) -> Option<&'static str>` media type; `prompt_image_paths(text) -> (rest, Vec<PathBuf>)`
   (the lines rule above; a path line that doesn't exist stays text); `attachment(bytes, label) ->
   Result<PromptImage, String>` (limits, base64); `chip_line(label, state) -> Line`; `human_size`; the decode
   cache over a `Reply`; `open(bytes, media_type)`; `clipboard_image()`. Check: lint, and
   `cargo nextest run -p claude-tui images` passes.
2. **Rows for images** in `render.rs` and `transcript_pane.rs`: `render::item_images(item) -> Vec<(ImageSource,
   label)>` (prompt labels are the file's name), prompt text without its `[Image:]` lines, placeholder rows as
   above, `Row.images`, `Pane::set_image_mode`. Unit tests: a prompt with two image lines shows its text
   only and reserves 2 rows in chip mode and 24 in inline; a tool's images sit after its first line;
   `total_lines` and selection moves count them; a mode change bumps versions. Check: lint, `cargo nextest
   run -p claude-tui transcript_pane render`.
3. **The view** in `session_ui.rs`: the mode signal from the document, the image block, fetching, click and
   `v` to open, `v` in the transcript keys' help (the help list is in `ui.rs`: one line, noted here as the
   only `ui.rs` edit). Tests in `crates/claude-tui/tests/images.rs` against a temp hub (see
   `tests/common/mod.rs`, `tests/prompts.rs`, `tests/session.rs`): a prompt sent with an image comes back as
   a chip with `PNG`, its pixel size and byte size in a headless run; with terminal info declaring sixel
   (`h.runtime().set_terminal_info`), an `image` node is in the document where the chip was and the chip
   text is gone; `v` and a click run the opener (`CLAUDE_TUI_OPENER` script writing its argument to a file,
   as `tests/queue.rs` does) with a file holding the image's bytes. Check: lint, `cargo nextest run -p
   claude-tui` all pass.
4. **Attaching** in `prompt_ui.rs` (and the strip's view in `session_ui.rs`): path lines and Ctrl-V, the strip,
   limits, the note refusal, images-only prompts. Tests (in `tests/images.rs`): typing a path line to a temp
   PNG shows its chip under the box, and the send reaches the hub with one image of `image/png` (the
   transcript's prompt then has an `[Image:]` line, shown as a chip, its path line gone from the text);
   Ctrl-V with `CLAUDE_TUI_CLIPBOARD_IMAGE` set to a script printing a PNG attaches it; a 6 MB file and a fifth
   image are refused with their reasons; a note to an agent with an image isn't sent. Check: lint and the
   full `cargo nextest run --workspace`.

Notes on step 1 (`e5d68e4`): 12 unit tests pass, lint clean. Departures accepted: `attachment(bytes)` has no
label, `attachment_chip` builds the strip's chip, `marker_path` parses `[Image:]` lines, `State::Unavailable` for a
hub without the feature, `sha2` used for the open file's name. Review: `percent_decode` slices the `str` at byte
offsets, which panics on `%` followed by a multibyte char; fixed in step 2.

Notes on step 2 (`3210491`, with the `percent_decode` fix `90c275f`): crate tests 465/465, lint clean.
`render::item_laid`/`call_laid` return `Laid { lines, images }`; `item_lines`/`call_lines` stay as Chip-mode
wrappers so old callers are unchanged. `RowImage.at` indexes the finished lines (after card fill rows). A
prompt of images alone may keep one blank text row; to look at in step 4.

Notes on step 3 (`7683692`): 5 tests in `tests/images.rs` pass (chips headless with `PNG 4×2 · 75 B`, an
`image` node with sixel declared, `v` and a click run the opener with the bytes, `not_found` chip and toast).
Items without images keep the old per-line view (`plain_item`). Toasts carry the messages. The `ui.rs` edit is the
one help line for `v`. Crate run 469/470: one test timed out at 120 s in each of two runs, a different one each
time (`look::the_place_stays_whole_with_the_box_focused`, `git::the_selection_stays_in_view_while_pages_come_in`),
load average 67; both pass alone (77 s, 38 s). Not yet compared with the parent commit: asked of the coder
before step 4. The test hub keeps prompt images in `<dir>/state/images`.

Timing check (before step 4): `look::the_place_stays_whole_with_the_box_focused` 87.6 s at `d448529` (load 32.5)
vs 54.2 s at the tip (load 47); `git::the_selection_stays_in_view_while_pages_come_in` 7.0 s vs 4.6 s. The
step 3 timeouts were machine load.

Notes on step 4 (`afe793d`): workspace tests 1332/1332, lint clean. Path lines and Ctrl-V attach; chips in a strip
under the box; refusals `too big`, `not an image`, `too many`, `can't read`; clips kept per draft; an images-only
prompt card has no blank text row. Found in review: a dropped path into an empty box starts with `/` and opens the
slash menu (Enter would pick a command); a queued/delivered command's row (`Item::Command` in `render.rs`) prints
the raw `[Image: …]` lines; `clipboard_image` blocks the UI thread with no time limit.

5. **Fixes from review** (`prompt_ui.rs`, `render.rs`, `images.rs`, tests): no `/` menu (and no commands fetch)
   while the box's first line is an image path (`images` exposes the line test); `Item::Command` text without its
   `[Image:]` lines, with ` · N image(s)` after it; `clipboard_image` gives up after 2 s (kill the child, `the
   clipboard didn't answer`). Tests: a path typed into an empty box shows its chip and no menu, and Enter sends
   it; a command row shows no `[Image:` text; a clipboard script that sleeps 5 s fails within ~2 s. Check: lint,
   full workspace tests.

Notes on step 5 (`a954ffd`): workspace tests 1337/1337, lint clean. `images::first_line_is_image_path` gates the
menu; `images::command_text` gives command rows ` · N images`; the clipboard read polls `try_wait` and kills the
child after 2 s (with `CLAUDE_TUI_CLIPBOARD_IMAGE` that child is `sh`, so a grandchild may outlive it; `wl-paste`
and `xclip` are run directly).

Who builds: a `coder`, resumed for each step, since each step writes code; I review each diff and run the
checks.

## Findings

- **tuidom draws images already** (rev `1331f6e`, `tuidom/src/image/`, `docs/rendering.md` "Images"): an `image`
  element in `view!` (`source: Arc<ImageData>`, `fit: ImageFit`), drawn with kitty Unicode placeholders, sixel,
  iTerm2, or half-blocks, picked by `ImageProtocol::Auto` from the probed `TerminalInfo`. Clipping, scrolling and
  redraw on move are handled by the engine. `ImageData::from_bytes` decodes PNG/JPEG/GIF/WebP. `doc.terminal()`
  and `doc.on_terminal_info` give the probe's answer; headless tests set it with
  `HeadlessRuntime::set_terminal_info`. No tuidom change is needed. The resolved protocol isn't public
  (`image_drawing` is `pub(crate)`), so the TUI mirrors the rule. tuidom has no paste event, so a pasted path
  arrives as typed text.
- **The user's terminal** (14:25): `alacritty-graphics 0.17.0` (the nix store name; the graphics fork of
  alacritty), inside tmux 3.8 with `allow-passthrough on`; tmux's `client_termfeatures` for it include `sixel`.
  tuidom decides kitty graphics inside tmux by the attached terminal's name, and placeholders only for kitty or
  Ghostty, so for this setup `Auto` should resolve to sixel (drawn by tmux, which reports it in its DA1). Not seen
  by eye yet.
- **Not seen** (15:50): no run in a real terminal. Sixel inside tmux in the user's alacritty-graphics, the inline
  image's size (12 rows, width by aspect, capped at the pane) and its card background, and the real `wl-paste`
  Ctrl-V were not seen by eye; the tests check an `image` node in the document and use a clipboard script. A look
  in the user's terminal is the remaining check: `CLAUDE_TUI_IMAGES=chip` forces chips if inline misbehaves.
- **Path attach and the clipboard, both**: a path line covers a file dropped or pasted into the terminal (it
  arrives as typed text, since tuidom has no paste event); Ctrl-V covers a screenshot on the clipboard, which no
  terminal can paste as text.
- **A flaky app test** (15:56): the first `workflow-land --check` (log
  `~/.local/state/workflow-land/claude-0e01cf3f/logs/20261213-155059-worktree-parity-images-7edcf25ef.log`) failed
  on `claude-app::hubs a_hub_restart_neither_reposts_nor_cancels_a_standing_review`: after the test hub's restart
  it logged `can't write …/state/clients.json: No such file or directory` and refused the client with
  `server_error` until the 60 s wait ran out (load average 53–66). This branch changes nothing in `crates/claude-app`
  or `crates/claude-hub`; the test passed alone in 0.6 s. Not followed up here.
