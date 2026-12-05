# Brief: `polish` items 24 and 25: a new session from End, and a new logo

Role: worker. Branch: the worktree's own, from `main`. Files it may touch: `crates/claude-app/` (`ui/`, `src/`,
`icons/`, and `gen/android/` only for the launcher icons), and in `crates/claude-hub/` only what item 24
needs. Another worker may start on the `git` milestone's hub stage (new hub module and protocol messages); if
you need a hub change, keep it small and message the lead first. Not `docs/code.md`, `STATUS.md`, `plans/` or
other briefs: list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

What has to exist (`plans/polish.md` items 24 and 25):

- **24. A new session from End** (user, 12-05). The End button on a session also offers to start a new session
  in the same project: End alone, or End and start a new one there (same machine, same folder; the model as
  the start screen's default). The new session opens once it's ready, through the existing start flow
  (`ui/start.js`, `start_session`). No hint prose (decision 2): states by look, not sentences.
- **25. A better logo** (user, 12-05). Closer to Claude's mark without copying it: an irregular, hand-cut
  splotch of rounded rays, white on terracotta, with a different ray count and shapes of its own. A few rays
  run on through a thin neck into a smaller splotch of their own, as a lead connects to its workers. The
  launcher icon at every density, and wherever the app shows its mark (the home title's dot, if it's the
  logo). Draw it as SVG (kept in `icons/`), render the PNGs from it.

Exit: on the Note20 against a temp hub, End with a new session ends the old one and opens the new one in the
same folder; End alone behaves as before. The new launcher icon on the Note20's home screen and in the app,
with screenshots in a `briefs/polish-end-logo/` folder for the user to judge by eye (the logo's look is theirs
to accept).

## The evidence

`plans/polish.md` (decisions, items 19 and 24–25, the log), `briefs/done/polish-hub.md` and
`briefs/done/polish-app.md` (how End was built: `Action::Stop`, the confirm in `ui/transcript.js`),
`briefs/done/polish-sessions.md` (projects, resume, the start screens), `docs/code.md` (the app),
`crates/claude-app/icons/icon.png` (the current source of the icons) and `gen/android/` (where the launcher
icons are).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- **The Note20** only (`ANDROID_SERIAL=R5CN807MWEY`), each check under `flock /tmp/note20.lock`, given back
  between runs. Never the S24. Read a device setting before changing it and set it back at the end.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

The exit above; lint and tests pass.

## Steps

Started 03:05.

1. **The logo** (item 25). `crates/claude-app/icons/logo.svg` (white splotch on a terracotta rounded square,
   the source of `icon.png` and the legacy launcher PNGs), `icons/logo-mark.svg` (the white splotch alone, for
   the adaptive icon's foreground inside its 66/108 safe zone), `icons/render.sh` (rsvg-convert to
   `icons/icon.png` and every `gen/android/.../mipmap-*/ic_launcher{,_round,_foreground}.png`), the adaptive
   background colour in `gen/android/.../values/ic_launcher_background.xml`. Check: the PNGs viewed at 512
   and at 48 px; the mark reads at 48.
2. **The home mark.** `ui/index.html` and `ui/style.css`: the home title's dot becomes the logo (inline SVG).
   Check: the desktop build shows it (or the Note20 in step 4).
3. **End and start again** (item 24). `src/board.rs` (`SessionView.cwd`, with a test assertion),
   `ui/index.html`, `ui/transcript.js`, `ui/start.js` (`NewSession.startIn(hub, folder)`: the longest root
   holding the folder, the hub's default model, `start_session`, then `#start/...` replacing the ended
   transcript so Back doesn't return to it), `ui/style.css`. The End confirm gets a third button; it is
   enabled once the hub's roots hold the session's folder (asked when the confirm opens), so End alone stays
   as it was. The stop goes first; the start only if the stop was accepted. No hub change. Check: lint and
   tests.
4. **The Note20.** Build the APK, install on the Note20 against a temp hub with a test session in
   `/tmp/...`: End alone (as before), End and new (old ends, new opens in the same folder), the launcher icon
   on the home screen, the home title. Screenshots in `briefs/polish-end-logo/`.

Who builds: me. Step 1 is drawing, which needs judgment by eye rather than a spec, and only steps 2 and 3
write code (fewer than three), and step 4 is runs.

## Findings
