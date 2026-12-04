# Brief: `notify2` stage 2: notifications in the hub

Role: worker. Branch: `worktree-notify2-s2` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`, and in `crates/claude-app/` only what the protocol change forces to compile (exhaustive
matches, test literals); the app's notifications are stage 3. Not `docs/code.md`, `STATUS.md`, `plans/` or
other briefs: list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

What has to exist (`plans/notify2.md` stage 2, decisions 3 and 4):

- A notification event in the protocol: id, session, kind, title, text, and for a question its options.
- Sent to clients by decision 3: an opened question, always; a turn ending, only in a session the user
  prompted from a client or marked to watch; anything Claude sends with the mod's `notify` tool.
- Withdrawn by decision 4: a question's once it is answered anywhere (terminal or any client); a turn's when
  its session is opened in a client (the client says so).
- A watch flag a client sets on a session, kept by the hub per device.
- The mod registers a `notify` tool (title, text) that reaches the hub as a notification; its description
  says it goes to the user's paired phone through the hub.
- A client that reconnects gets the notifications still standing (not withdrawn), so a phone that was away
  doesn't miss them; and none it has already seen twice as new.

Exit: a test client (`claude-hub watch`) receives and sees withdrawn each kind, against a live session on a
temp hub. Older apps and mods still talk to the new hub.

## The evidence

`plans/notify2.md` (decisions, stages, log), `briefs/done/notify2-s1-background.md` (the app's service),
`docs/code.md` (hub, mod, app), `plans/hub.md` (questions: stage 3; actions), `briefs/done/polish-hub.md`
(the latest mod and protocol changes, `HubInfo.features`), `crates/claude-notify/` (what its MCP tools do
today: `notify`, `ask`, `answer`, `reachable`; stage 4 replaces them, so keep the shapes close).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- No phone needed for this stage. If you use the Note20, take `flock /tmp/note20.lock` per check and set
  `ANDROID_SERIAL=R5CN807MWEY`; never the S24.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

Tests in `state.rs` style for each rule (question opened and answered in the terminal, a turn end in a
watched and an unwatched session, a `notify` call, a reconnect with standing ones), and one live run through
`watch` showing each kind arrive and go. Lint and all tests pass. Findings: the protocol as built, the
choices made where the decisions are silent, lines for `docs/code.md`, what stage 3 needs to know.

## Steps

## Findings
