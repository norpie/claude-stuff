# Brief: `polish` items 3, 5 and 7: resume and known projects, images in a prompt, slash command completion

Role: worker. Branch: `worktree-polish-sessions` from `main`. Files it may touch: `crates/claude-hub/`,
`crates/claude-app/` (`gen/` only if an item needs Android code), `plugins/hub/`. Not `docs/code.md`,
`STATUS.md`, `plans/` or other briefs: list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

Three of the user's items (`plans/polish.md`, items 3, 5, 7; decision 2 there: no hint prose, states show by
look). All three need the hub and the app; they share the protocol, `server/clients.rs`, `hubs.rs` and
`lib.rs`, which is why one agent has them.

3. **Resume and known projects.** From the new-session screen: the projects known from earlier sessions (the
   folders past sessions ran in, most recent first) beside the folder browser, which stays; and per project,
   its past sessions (title, last activity) to resume, plus "continue" (the latest). The hub reads them from
   the projects folder it already knows (`serve_with_projects`, `history.rs`, `title.rs`). Starting stays
   limited to the roots, as `start.rs` does now. Find out whether `claude --resume <id>` keeps the session id
   (the hub's start waits for a hello with the id it chose) and handle what it does. A session that is still
   live shouldn't be resumed a second time: open its transcript instead.
5. **Images in a prompt.** Attach from the phone (pick from the gallery; paste where the WebView allows it).
   The hub writes the file somewhere private (e.g. under `$XDG_RUNTIME_DIR` or `/tmp`, mode 0600, cleaned up
   eventually) and the prompt refers to it so Claude reads it. Check first, with a real session, how Claude
   Code takes it: whether `@<path>` or a bare path in a prompt submitted through the mod attaches like a
   pasted image or only tells Claude to read it; either works if Claude sees the image. Scale big photos down
   on the phone before sending; set a size limit and refuse above it with a reason.
7. **Slash command completion.** A menu of commands and skills while the composer starts with `/`, filtered
   as you type, picked by tap. The hub lists them per session: built-ins, the user's and the project's
   commands and skills, plugin ones. Check `investigations/APP_HUB.md` and the mod API for a list the mod can
   get from Claude Code itself before reading folders by hand. Also check that a slash command sent as a
   prompt through the mod actually runs as a command; if it doesn't, say so and leave the menu to the ones
   that do.

## The evidence

`docs/code.md` (the hub and app sections), `briefs/done/hub-s7-start.md` (starting sessions),
`briefs/done/app-s4-start.md` (the new-session screen), `briefs/done/hub-s5-actions.md` and
`briefs/done/app-s4-actions.md` (prompts and the composer), `briefs/done/polish-quick.md` (decision 2 in
practice), `investigations/APP_HUB.md` (the mod API).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices or the user's live sessions. Listing the user's past sessions read-only is fine;
  resume only sessions you made for the test.
- **The test phone** is the Note20 on USB, `ANDROID_SERIAL=R5CN807MWEY` on every adb command,
  `claude-app-install` included. Never the S24. It is yours alone today, but take `flock /tmp/note20.lock`
  anyway and give it back between checks (`AGENTS.md`). Pair it only with your temp hubs and unpair them at
  the end. Screenshots with `adb exec-out screencap -p`; package lists need `--user 0`. Build the APK with
  `nix develop .#android -c claude-app-apk` from your worktree.

## What a good answer looks like

On the Note20 against a temp hub: a past test session resumed from its project, and "continue" too; an image
picked on the phone that Claude describes correctly in its reply; the `/` menu showing commands and skills,
and a picked command that runs. Unit and integration tests for the hub's listing, image storage and command
list, and the app's side, in the style of `tests/serve.rs` and `tests/hubs.rs`. Lint and all tests pass. Older
hubs and apps still talk to each other (additions only, as before). Findings list the screenshots' paths, what
`docs/code.md` should gain, and what is left open.

## Steps

Written 11:20. Protocol rule throughout: additions only (new `ClientMsg`/`ServerMsg` variants, new fields
with `#[serde(default)]`, skipped when empty), so an older app or hub keeps working; the app treats a reply
that never comes as "the hub is too old" the way `start_options` does (20 s).

1. **Probe (me, no code).** In a live session against a temp hub from this branch, with the mod switched off
   and this worktree's `plugins/hub` loaded: (a) does `claude --resume <id>` keep the id (hello with the same
   `session_id`, same file appended)? and `--continue`? (b) a prompt submitted through the mod that holds an
   image's path (bare, and `@path`): does Claude read the image (Read tool) and describe it, and does that
   Read ask for permission in default mode? (c) `$.command.list()` in this build: what it returns (skills?
   sources?), and does `$.prompt.submit({text: "/foo"})` run `/foo` or send the text to the model; does
   `$.command.run` run a user command, a skill, a built-in (`/compact`, `/clear`, `/model`)? Ends with the
   answers in Findings and the design below corrected where they disagree.
2. **Hub: known projects, past sessions, resume.** Files: `src/protocol.rs`, new `src/server/projects.rs`,
   `src/server/start.rs`, `src/server/clients.rs`, `src/server/mod.rs`, `src/watch.rs`, `tests/serve.rs`.
   - `ClientMsg::Projects` → `ServerMsg::Projects(ProjectList { projects: [KnownProject { root, path, name,
     sessions, last_ms, live }], reason })`: every top-level `*.jsonl` under the projects folder whose
     session `cwd` (first line that has one) is a folder under a configured root, resolves (`folders::resolve`)
     and has no hidden component; grouped by cwd, most recent (file mtime) first; `root` as `StartOptions`
     gives it, `path` under it; `live` = sessions of it on the board now. Sessions with no user prompt left
     out. `reason`: `off` (no roots).
   - `ClientMsg::ProjectSessions { root, path }` → `ServerMsg::ProjectSessions(ProjectSessions { root, path,
     sessions: [PastSession { session_id, title, last_ms, live }], reason })`, most recent first, at most 50;
     `title` = custom/ai title (`title.rs`), else the first prompt's first line (≤ 120 chars); `live` = on the
     board and not ended. Reasons as the folder listing's.
   - The reading is cached per file by (len, mtime), incremental like `TitleReader`, on a blocking thread;
     the first full read of a big projects folder must not block other clients.
   - `ClientMsg::Start` gains `resume: Option<String>` (a session id). The hub checks it is a plain id with a
     transcript whose cwd is that folder (`bad_resume` otherwise) and not live (`live`: the client opens
     the transcript instead), then types `claude --resume <id>` (model allowed, agent refused with
     `bad_start`) and waits for the hello with that id (or what step 1 found). `StartInfo` gains `resume`.
     "Continue" is the app sending the latest session's id; no `--continue`.
   - `watch`: `projects`, `sessions <root> <path>|-`, `resume <root> <path>|- <id> [<model>]`.
   - Check: unit tests for the cwd/title/prompt reading and grouping (fixtures of small jsonl files: hidden
     cwd, outside the roots, no prompt, custom title wins, cache picks up an append); `tests/serve.rs`: list
     projects and sessions over the WebSocket, a resume start that types `--resume <id>` with the stand-in
     tmux and turns ready on the hello, refused `live`, `bad_resume`. Lint and `-p claude-hub` tests pass.
3. **Hub and mod: slash commands.** Files: `src/protocol.rs`, `src/state.rs`, `src/server/mod.rs`,
   `src/server/clients.rs`, `src/watch.rs`, `tests/serve.rs`, `plugins/hub/hooks/register.ts`.
   - Mod: after its hello and after each main `turn.complete`, `$.command.list()`; when it changed, a
     `ModEvent::SlashCommands { commands: [SlashCommand { name, description, source, plugin }] }` in its
     batch (an older hub keeps the batch: `ModEvent::Unknown`). A prompt whose text is `/<name>[ args]` with
     `<name>` in that list runs through `$.command.run({ command, args })` and reports `done` when it
     resolves (or per step 1's findings); other text as now. `MOD_VERSION` 0.5.0.
   - Hub: the last list per session in `state.rs`; `ClientMsg::SlashCommands { session_id }` →
     `ServerMsg::SlashCommands(SlashCommandList { session_id, commands, reason })` (`unknown_session`,
     `unsupported` when the mod never sent one). Leave out of the list what step 1 found doesn't run from
     the mod.
   - `watch`: `slash <session>`.
   - Check: state unit test (stored, replaced, dropped at end); `tests/serve.rs` a batch with the list, then
     a client's request answered; `unsupported` before. Lint and tests pass.
4. **Hub and mod: images in a prompt.** Files: `src/protocol.rs`, `src/state.rs`, new `src/server/images.rs`,
   `src/server/mod.rs`, `src/server/clients.rs`, `src/server/config.rs` (only if a key is needed),
   `src/watch.rs`, `tests/serve.rs`, `plugins/hub/hooks/register.ts`.
   - `Action::Prompt` gains `images: Vec<PromptImage>` (`#[serde(default, skip_serializing_if =
     "Vec::is_empty")]`); `PromptImage { media_type, data: Option<String> (base64, client → hub only), path:
     Option<String> (set by the hub) }`. At most 4 per prompt; `image/png`, `image/jpeg`, `image/webp`,
     `image/gif`; at most 5 MB each decoded: otherwise the command is refused `bad_image` / `image_too_big`
     before anything is stored.
   - The hub writes each to `$XDG_RUNTIME_DIR/claude-hub/images/` (fallback `<state dir>/images`), dir
     0700, file 0600, name `<command id>-<n>.<ext>` (sanitised), and drops `data` before the command is
     kept or broadcast: `CommandInfo` carries paths only. Files older than 24 h are removed at start and on
     the sweep.
   - The text handed to the mod: the prompt, then a line per image with its path, in the form step 1 found
     Claude reads (e.g. `[Image: <path>]`); `ModCommand` also carries `images` (paths) so the mod lets the
     Read of exactly those paths through in a `tool.check` hook (if step 1 showed the Read asks).
   - `watch`: `image <session> <file> [<text>]`.
   - Check: unit tests for decoding, limits, names, modes, cleanup by age; `tests/serve.rs` a prompt with an
     image: file on disk 0600, `CommandInfo` without the bytes, the mod's poll text with the path; refusals.
5. **App, Rust side.** Files: `crates/claude-app/src/{hubs.rs,starts.rs,commands.rs,lib.rs,board.rs}`,
   `tests/hubs.rs`.
   - `Hubs::projects(hub)`, `project_sessions(hub, root, path)`, `slash_commands(hub, session)` (async, 20 s,
     matched by echo through `Waiting` like `list_folder`); `start_session` takes `resume`; `command` takes
     images (`{media_type, data}`) for a prompt, checked against the same limits; the Tauri commands for each.
   - `commands.rs`: a prompt with images still gives way to its row (the row's text is the prompt plus the
     path lines); a `/command` prompt gives way to whatever row the run makes (per step 1).
   - Check: unit tests for the matching; `tests/hubs.rs`: projects and sessions from a real hub over a temp
     projects folder, a resume start, the slash list after a mod batch, a prompt with an image reaching the
     poll. Lint and the workspace tests pass.
6. **App, page.** Files: `crates/claude-app/ui/{start.js,transcript.js,index.html,style.css,app.js}`.
   - New session: under the machine's roots, its known projects (name, last activity, a live mark) as a
     list beside "Browse folders"; a project opens its screen: Continue (resumes the latest; opens the
     transcript when that one is live), the model chips, the past sessions (title, last activity, live
     mark), each tap a resume (or the transcript when live), then the usual start in that folder. States by
     look (decision 2): no explanatory sentences.
   - Composer: an attach button (`<input type=file accept=image/*>`, several), thumbnails with remove;
     paste of an image into the composer where the WebView gives one; each image scaled on a canvas to at
     most 1568 px on the long side, JPEG 0.85 (PNG kept when small), refused above 5 MB with a short tag.
   - Composer: while the text starts with `/` and has no space yet, a menu above it of the session's
     commands (asked once per open transcript, again on a miss), filtered by prefix then substring, name and
     description, a tap fills `/<name> `.
   - Check: the APK builds; the page loads on desktop (`cargo run -p claude-app`) with no console errors.
7. **On the Note20 (me).** Temp hub with a projects folder of test sessions; screenshots in Findings:
   a past session resumed and Continue; an image picked and described; the `/` menu and a command run.

Steps 2 to 6 write code (five steps): a `coder` builds them, one step at a time, in its own worktree; I do
1 and 7, review each step's diff and fast-forward.

## Findings
