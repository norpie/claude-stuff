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

Written 11:05. Protocol rule throughout: additions only (new `ClientMsg`/`ServerMsg` variants, new fields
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
   - Mod: after its hello and after each main `turn.complete` (the list changes, e.g. on
     `/reload-skills`), `$.command.list()` filtered to what runs from the phone (step 1): every command
     whose `source` isn't `builtin`; a `builtin` one only if its name is among the skills in
     `$.session.usage().skills.skillFrontmatter` (bundled skills such as `dataviz` are `builtin`) or in
     the allow list `compact`, `context`, `init`, `code-review`, `security-review`, `recap`, `rename`
     (the rest open terminal panels or dialogs, or end the session). When the filtered list changed, a
     `ModEvent::SlashCommands { commands: [SlashCommand { name, description, source, plugin, skill }] }`
     in its batch (an older hub keeps the batch: `ModEvent::Unknown`).
   - Mod: a prompt whose text is `/<name>[ args]` runs through `$.command.run({ command: name, args })`
     (`$.prompt.submit` refuses a text starting with `/`); reported `queued` first when a main turn runs,
     as prompts are, and `done` when `command.run` resolves; a rejection is `refused` with its message.
     `MOD_VERSION` 0.5.0.
   - Mod: a `session.append` user row of the form `<command-message>x</command-message>
     <command-name>/x</command-name>[ <command-args>a</command-args>]` (a plugin-run command's record; the
     tags can come in either order) goes to the hub as the typed line `/x a`, as a typed command already
     does; `history.rs`'s `typed_command` takes either order too.
   - Hub: the last list per session in `state.rs`; `ClientMsg::SlashCommands { session_id }` →
     `ServerMsg::SlashCommands(SlashCommandList { session_id, commands, reason })` (`unknown_session`,
     `unsupported` when the mod never sent one).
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
   - The text handed to the mod: the prompt, then a line per image, `[Image: <path>]` (step 1: Claude
     reads it with Read and describes it). `ModCommand` also carries `images` (paths); the mod keeps them
     (for a day) and its `tool.check` hook answers `allow` to a `Read` whose `file_path` is exactly one of
     them, else passes on (step 1: in manual mode that Read otherwise stops at a permission dialog the
     phone can't answer).
   - `watch`: `image <session> <file> [<text>]`.
   - Check: unit tests for decoding, limits, names, modes, cleanup by age; `tests/serve.rs` a prompt with an
     image: file on disk 0600, `CommandInfo` without the bytes, the mod's poll text with the path; refusals.
5. **App, Rust side.** Files: `crates/claude-app/src/{hubs.rs,starts.rs,commands.rs,lib.rs,board.rs}`,
   `tests/hubs.rs`.
   - `Hubs::projects(hub)`, `project_sessions(hub, root, path)`, `slash_commands(hub, session)` (async, 20 s,
     matched by echo through `Waiting` like `list_folder`); `start_session` takes `resume`; `command` takes
     images (`{media_type, data}`) for a prompt, checked against the same limits; the Tauri commands for each.
   - `commands.rs`: a prompt with images still gives way to its row (the row's text is the prompt plus the
     `[Image: ...]` lines); a `/command` prompt gives way to its row, the typed line `/x a` (step 3).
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

### Step 1, the probe (11:07 to 11:13)

Temp hub from this branch's debug build (`/tmp/ps/bin/claude-hub-ps serve --mod-socket /tmp/ps/mod.sock
--state-dir /tmp/ps/state --config /tmp/ps/config.toml`, listen `0.0.0.0:47931`, root `/tmp/ps/root`, tmux
server `/tmp/ps/tmux.sock`), `watch` paired, a haiku session in `/tmp/ps/root/proj-a` started by hand with
`--session-id`, `/tmp/ps/bin/claude-ps` (no-op `claude-notify` first on PATH, `--plugin-dir /tmp/ps/hubmod`,
`enabledPlugins hub@claude-stuff: false`). `/tmp/ps/hubmod` is a copy of `plugins/hub` with probe commands
(`!list` posts `$.command.list()` as a notice, `!run <cmd> <args>` calls `$.command.run`) and a `tool.check`
allowing `Read` under `/tmp/ps/img2/`. Claude Code 2.1.332.

- **Resume keeps the id.** `claude --resume <id>` after `/exit`: the mod's hello has the same session id
  (the hub's third hello for it, the board entry went from ended to connected), and the same transcript
  file grows; no new file. `--help` agrees (`--fork-session` makes a new id). So a resume start waits for
  the hello of the id it resumes. Not tried: `--continue` (the app sends the latest id instead).
- **Images: a path in the prompt works; it isn't an attachment.** The `prompt.submit` docs say `@file`
  mentions and pasted images aren't expanded for a plugin's prompt. A prompt ending `[Image:
  /tmp/ps/img/test.png]` (a 240x160 PNG: yellow top, purple bottom, green square) made Claude call Read on
  it and answer "a yellow top half, a purple bottom half, and a small bright green square centered on the
  boundary". In manual mode that Read, outside the session's folder, stopped at a permission dialog in the
  terminal. With the probe mod's `tool.check` answering `allow` for that folder, the next one ran with no
  dialog ("Green").
- **Slash commands.** `$.command.list()` gave 117: 115 `builtin` (built-ins and bundled skills alike:
  `compact`, `config`, `model`, `dataviz`, `claude-api`, `loop`, ...), 2 `plugin` (`stickers`, `diff`, with
  `plugin` set). A project's `.claude/commands/ping.md` and `.claude/skills/fruit/` made after the start
  showed only after `/reload-skills`, both as source `user`. `$.prompt.submit({text: "/ping viaSubmit"})`
  is refused: "a text beginning with / would run a command as the user; run one with
  $.command.run({ command })". `$.command.run`: `ping viaRun` (a prompt command) ran, PONG-CMD viaRun,
  and resolved `{}` as its turn started; `fruit` (a skill) ran; `context` resolved with the context table;
  `reload-skills` with its text. `model sonnet` opened the terminal's "Switch model?" dialog and `config`
  and `help` opened panels, each holding the session until Esc in the terminal: those can't be run from
  the phone. Rows: a plugin-run prompt command arrives in `session.append` as `<command-message>ping
  </command-message> <command-name>/ping</command-name> <command-args>viaRun</command-args>` (message tag
  first), then the expanded prompt; a local one (`/context`, `/model`) name first, then
  `<local-command-stdout>`.
- **File input in the WebView**: wry 0.58.2's `RustWebChromeClient.kt` implements `onShowFileChooser`, so
  `<input type=file>` should open the picker on Android (checked on the phone in step 7).

### Steps 2 to 4 (coder), checked live 11:20 to 11:25

Commits: 8c824db (projects, past sessions, resume), a7d78fb (`State::live_sessions`), b2292d8 and a69c759
(slash commands, hub and mod 0.5.0), ab99f2b and d6f2022 (images, hub and mod). Workspace tests 538 passed,
lint clean (the coder's runs). Live, on the temp hub `/tmp/ps` built from d6f2022, the real projects folder
(read-only) and the mod from this worktree:

- `projects` listed only `/tmp/ps/root/proj-a` (1 session); a second ask took 10 ms (cached).
  `sessions` gave its session, but titled `<command-name>/reload-skills</command-name>`: the fallback is
  the first user row, here a command record. Fix sent (typed line).
- `resume 1 proj-a <id>` typed `--resume`, launched, ready a second later; the board entry connected again.
- `slash` gave 15: the project's `ping` and `fruit` (`user`), bundled skills (`dataviz`, `claude-api`,
  `ship`, `claude-in-chrome`) found through the usage breakdown, the allow-listed built-ins, two plugin
  ones. `/diff` (plugin) toggles a terminal panel, so a plugin command can still be terminal-only: left in.
- `prompt <s> /ping viaHub`: ran (PONG-CMD viaHub), `done`. `/model sonnet`: `refused unknown_command`, no
  dialog in the terminal.
- But the command's row reached the hub with its tags: the record is one user row whose content is an
  array of two text blocks (the record, then the command's expanded body), and the mod only rewrote string
  content. Fix sent: the typed line alone, live and in `history.rs`.
- `image <s> test.png ...`: stored 0600 in a 0700 dir, `+1 images done`, Claude's Read ran with no
  dialog (manual mode), and it described the colours and square correctly. But a temp hub wrote into
  `$XDG_RUNTIME_DIR/claude-hub/images`, the user's hub's folder (removed by hand). Fix sent: the default
  is `<mod socket's dir>/images`.

### Steps 5 and 6 (coder), and the fixes

d1e5e0d (a plugin-run command's row is its typed line, live, in history and in titles), 2c8e276 (each
hub's images beside its own mod socket), e019d65 (app Rust side: `Hubs::projects`, `project_sessions`,
`slash_commands`, resume starts, prompts with images, `commands::prompt_row_text`), 031fb12 (the page:
projects card, `#new/<hub>/p/<root>/<path>` with Continue and past sessions, attach button, paste,
thumbnails, slash menu), 041c5be (mine, from the phone run below). Lint clean; `cargo nextest run
--workspace` 543 passed after 041c5be.

### Step 7, on the Note20 (11:31 to 11:38)

Temp hub `/tmp/ps` (hub from d1e5e0d..e019d65's tree, unchanged since), APK from 031fb12 then 041c5be,
paired by pasting the payload (adb `input text` loses the first query parameter after `?`, so a dummy
`z=0` went first). Screenshots in `/tmp/ps/`:

- **Known projects and resume**: `s05.png` the root's screen with the Projects card (proj-a, 5 min ago);
  `s06.png` the project: Continue, model chips, its past session titled `/reload-skills`; tapping it
  resumed it (`--resume`, ready in a second) and opened the transcript, with history pages, `s07.png`.
  `s25.png` the project while its session runs: a green dot; Continue then opened the transcript and
  started nothing (`s26.png`, no new start in the hub's log). After `/exit` in the pane, Continue resumed
  it again (start `app-start-...-2`, `--resume`, ready 11:37:53; `s28.png`).
- **Images**: the first build's picker opened (Android's photo picker, `s09.png`), but the thumbnail was
  broken (the page's CSP had no `blob:` for `img-src`) and the second file, or a lone one, failed
  `NotReadableError` ("could not be read ... permission problems", `s11.png`, `s14.png`). The input was
  cleared right after `addFiles` started, while the files were read one at a time. 041c5be reads every
  file's bytes at once and clears the input after, and allows `blob:` images; which of the two reading
  changes cured it isn't isolated. With it: two thumbnails (`s17.png`), "Describe each image in one
  sentence each." sent, both Reads ran without a dialog and Claude described the yellow/purple/green
  image and the "TEST" picture correctly (`s20.png`); the files went to `/tmp/ps/images/` (beside the
  temp hub's socket). Paste of an image wasn't tried (no image clipboard on the test phone via adb).
- **Slash menu**: `/` showed the session's commands (`s21.png`), `/p` filtered them with the prefix
  matches first (`s22.png`); a tap on `/ping` filled `/ping `, "fromPhone" typed, sent: PONG-CMD
  fromPhone, the row shown once as `/ping fromPhone` (`s24.png`).
- Afterwards: the hub removed from the app (`s31.png`), the test image deleted from the phone, the temp
  hub, its tmux server and the tmux-autoreload helper it started stopped by PID.

### For `docs/code.md` (the lead adds them)

- `crates/claude-hub/src/server/projects.rs`: known projects and past sessions from the projects folder:
  `Cache` (per file by length and mtime, read incrementally: cwd from the head, first prompt, titles),
  `list` (sessions grouped by a cwd under a root with no hidden part, newest first, with live counts),
  `sessions` (a project's last 50), `check_resume` (a resume names a transcript of that folder, not live).
- `crates/claude-hub/src/server/images.rs`: a prompt's images: checks (4, png/jpeg/webp/gif, 5 MB),
  base64, files 0600 in a 0700 `images` folder beside the mod socket, removed after 24 h.
- `protocol.rs` also: `Projects`/`ProjectSessions` (`ProjectList`, `KnownProject`, `PastSession`),
  `Start.resume`/`StartInfo.resume`, `SlashCommands` (`SlashCommandList`, `SlashCommand`,
  `ModEvent::SlashCommands`), `Action::Prompt.images` (`PromptImage`), `ModCommand.images`.
- `state.rs` also: each session's last slash command list; `live_sessions`.
- `history.rs`: `typed_command` takes a command record's tags in either order; a record row is its typed
  line alone.
- `watch.rs`: `projects`, `sessions <root> <path>|-`, `resume <root> <path>|- <id> [<model>]`,
  `slash <session>`, `image <session> <file> [<text>]`.
- `plugins/hub/` (mod 0.5.0): the slash command list (non-built-ins, skills by the usage breakdown, an
  allow list of built-ins), sent when it changes; `/name args` prompts through `$.command.run`; a
  `tool.check` allowing `Read` of exactly the image paths the hub handed it (a day).
- `crates/claude-app/src/hubs.rs` also: `projects`, `project_sessions`, `slash_commands`, resume in
  `start_session`; `commands.rs` `check_prompt` (image limits) and `prompt_row_text`.
- `ui/start.js`: the Projects card and the project screen (`#new/<hub>/p/<root>/<path>`: Continue, past
  sessions, a live one opens its transcript); `ui/transcript.js`: images in the composer (picker, paste,
  scaled to 1568 px, JPEG 0.85) and the slash menu.

### Open

- A prompt's bubble shows the `[Image: <path>]` lines as text; a thumbnail or a tag would read better.
- A plugin command can still be terminal-only (`/diff` toggles a panel); the menu offers it.
- `/clear` isn't offered (it changes the session's id; not tried how the hub takes it).
- The first projects listing reads every top-level transcript once (here 2 GB of folder, time not
  measured; later ones 10 ms).
- Image paste in the composer not tried on the phone.
- The probe's test sessions stay in `~/.claude/projects/-tmp-ps-root-proj-a/` and `/tmp/ps/root/proj-a`
  in Claude's trusted folders.
