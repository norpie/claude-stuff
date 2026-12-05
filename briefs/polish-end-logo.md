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

## Findings
