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

<Yours, before any code.>

## Findings
