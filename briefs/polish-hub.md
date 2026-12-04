# Brief: `polish` items 15–19: busy state, the `/` menu, thumbnails, abort, stopping a session

Role: worker. Branch: `worktree-polish-hub` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`, and in `crates/claude-app/` everything but `ui/transcript.js`, `ui/agents.js`, `ui/app.js` and
`ui/style.css` until the lead says `polish-app` has landed (another worker holds those; do your hub and mod
work first, then rebase onto `main` and do the app side). Not `gen/`, `docs/code.md`, `STATUS.md`, `plans/` or
other briefs: list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

From `plans/polish.md` items 15–19 and decision 3; decision 2 holds (no hint prose, states by look).

15. **Busy state after a reconnect.** When the app reconnects (the phone wakes, the hub restarts), a busy lead
    or agent shows idle or `running` until its next turn starts (open in `briefs/done/polish-agents2.md`). A
    client that connects should get each session's and agent's current state at once.
16. **The `/` menu.** It offers commands that only work in the terminal (open in
    `briefs/done/polish-sessions.md`), and `/clear` is missing. Offer what works when sent from the hub, and
    `/clear` if `$.command.run` or another route can do it; if it can't, say why in Findings.
17. **Thumbnails for sent images.** A prompt's images show as a chip with the file name, since the app can't
    fetch a file from the hub. Add a way to fetch a stored prompt image (only those the hub stored, by id or
    name, never an arbitrary path), and show the thumbnail in the sent prompt, tapping for the full image.
18. **Abort stops the running Bash.** Abort ends the turn, but a running Bash moves to the background, keeps
    going and its result starts a new turn (`plans/hub.md` Left open: the mod API had no call to stop a
    background task). Check what the mod API offers now (`$.` in the mod, Claude Code's version), then a
    tmux key to the session's pane where it has one. Abort should leave nothing running from that turn.
19. **Stop a session** (decision 3, the user, 12-04). From the session screen in the app, with a confirm step,
    the session ends as `/exit` would end it in the terminal; it leaves the board as ended. Sessions the user
    started by hand count too, not only the hub's own. Find the cleanest route (the mod, the hub's tmux pane,
    a signal to the claude process) and say in Findings which and why.

## The evidence

`docs/code.md` (hub, mod and app sections), `plans/hub.md` (decisions and Left open), `briefs/done/hub-s5-*`
(actions: prompt, abort, notes), `briefs/done/polish-sessions.md` (images, the `/` menu, resume),
`briefs/done/polish-agents2.md` (states, the reopen on a turn start), `plugins/hub/hooks/register.ts`.

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions. Stop
  only sessions you started.
- **The test phone** is the Note20 on USB, `ANDROID_SERIAL=R5CN807MWEY` on every adb command,
  `claude-app-install` included. Never the S24. Take `flock /tmp/note20.lock` for one check and give it back
  between checks. Pair it only with your temp hubs and unpair at the end. Screenshots with
  `adb exec-out screencap -p`, kept in `/tmp/polish-hub/`, not the repo.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

On the Note20 against a temp hub: a busy agent shows busy right after the app reconnects; the `/` menu holds
only commands that work, `/clear` included or explained; a sent image shows as a thumbnail and opens full; an
abort mid-`sleep 60` leaves no `sleep` running and no new turn; a session stopped from the app exits and
shows ended. Tests for the hub's parts. Lint and all tests pass; older hubs and apps still talk to each other.
Findings: what each route was and why, screenshot paths, lines for `docs/code.md`, what is left open.

## Steps

## Findings
