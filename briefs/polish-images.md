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

## Findings
