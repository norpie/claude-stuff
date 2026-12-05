# Brief: follow-ups from the `queue` and `git` stages

Role: worker. Branch: the worktree's own, from `main`. Files it may touch: `crates/claude-hub/`,
`crates/claude-app/`, `plugins/hub/`. Not `docs/code.md`, `STATUS.md`, `plans/` or other briefs: list what
`docs/code.md` should gain in Findings and the lead adds it.

## The symptom

Items left open by tonight's stages (`briefs/done/queue-s1-hub.md`, `queue-s2-app.md`, `git-s1-hub.md`,
`git-s2-app.md`, their "Open" lists), the ones that would show in daily use:

1. **Review notifications after a hub restart.** The hub keeps them in memory, so after a restart (every
   deploy) an unseen decision or problem has no notification until it is posted again. On start, the hub
   should raise them again for every unseen decision and problem it loaded; a phone that already shows one
   mustn't get it twice (the app's `Shown` keys by tag; check what a restarted hub's ids do to that).
2. **The quiet-hours count after an app restart.** The held count is in memory, so an app restart during
   quiet hours (Android killing it in the night, an update) loses the morning's count. Keep it on disk beside
   the settings.
3. **The git log on coming back.** Going back to the log from a commit or diff doesn't reload it; the
   uncommitted card at least should be fresh when the log shows again (the user may have been reading a diff
   while an agent committed). Reload the status; reload the log's first page only if HEAD or a tip moved, so
   the scroll position holds when nothing changed.
4. **Lane compaction.** A lane freed on the left stays an empty column until a new branch reuses it, so a
   long single line can sit in column 1. Shift lanes left when a column to their left frees (drawing the
   shift as a diagonal segment, as `git log --graph` does), with the page-boundary rule kept.

Exit: each item has a test (1: a hub restarted on the same state dir re-raises, and a client that saw the old
notification gets no duplicate; 2: held count over a reload; 3: the request logic; 4: the layout cases,
including a page boundary through a shift), lint and tests pass, and items 1–4 are checked on the Note20
against a temp hub (1: restart the hub with an unseen decision and see one notification; 2: kill the app
inside a short quiet window and see the count at its end; 3–4: by eye on a test repo), screenshots in
`briefs/queue-git-followups/`.

## The evidence

The four briefs above (Findings and Open), `docs/code.md`, `plans/queue.md` and `plans/git.md`.

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- **The Note20** only (`ANDROID_SERIAL=R5CN807MWEY`), each check under `flock /tmp/note20.lock`, given back
  between runs. Never the S24. Read a device setting before changing it and set it back at the end.
- Test repos and projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal
  paths).

## What a good answer looks like

The exit above.

## Steps

## Findings
