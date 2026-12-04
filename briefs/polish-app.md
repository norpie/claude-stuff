# Brief: `polish` items 14, 20–22: repeats, unreachable hubs, sent commands, collapsing done agents

Role: worker. Branch: `worktree-polish-app` from `main`. Files it may touch: `crates/claude-app/` (not
`gen/`). Another worker (`polish-hub`) changes the hub and mod and later the app's other files; if you need a
hub change, message the lead instead of making it. Not `docs/code.md`, `STATUS.md`, `plans/` or other
briefs: list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

From `plans/polish.md` items 14 and 20–22; decision 2 holds (no hint prose, states by look).

14. **A repeated message shows once.** Sending the same text twice in a row shows one prompt in the
    transcript (open in `briefs/done/polish-agents2.md`). Find whether the app's dedupe (the queued-row
    handling from item 8, or the transcript merge) drops it, and show both.
20. **A hub that can't be reached shows it.** When a hub drops or can't be reached, the board shows its last
    sessions as if live. Show by look which hub is unreachable and since when, and mark its sessions as
    stale; it clears when the hub is back. Check both machines' hubs being paired: one down, one up.
21. **Sent commands read as what they do.** A sent `/compact` shows as the raw `/compact` (and Claude Code's
    command rows as their tag text). Show it as an event: "Requested compaction", with its argument if any;
    the same for the other common commands (`/clear`, `/model`, `/resume` and the rest the `/` menu offers),
    and a plain fallback for unknown ones. Look at how command rows appear in a real transcript
    (`~/.claude/projects/-home-norpie-repos-claude/*.jsonl`, read-only) and in `crates/claude-hub`'s fixtures.
22. **Collapse finished agents.** In the agent tree, a first-level subagent that is done, with all its own
    subagents done, can be collapsed to one line; a running one never is. Choose whether finished ones start
    collapsed and say why in Findings.

## The evidence

`docs/code.md` (the app section), `briefs/done/polish-agents.md` and `polish-agents2.md` (the tree, states,
speakers, navigation), `briefs/done/polish-quick.md` (item 8, the queued row), `briefs/done/app-s2-*` (the
board and connections).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions. Two temp
  hubs cover item 20.
- **The test phone** is the Note20 on USB, `ANDROID_SERIAL=R5CN807MWEY` on every adb command,
  `claude-app-install` included. Never the S24. Take `flock /tmp/note20.lock` for one check and give it back
  between checks; another worker shares it. Pair it only with your temp hubs and unpair at the end.
  Screenshots with `adb exec-out screencap -p`, kept in `/tmp/polish-app/`, not the repo.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

On the Note20 against temp hubs: "hi" sent twice shows twice; a stopped hub shows as unreachable with its
sessions stale, and recovers when it's back; `/compact` sent from the app reads as a compaction request; a
finished first-level agent with finished children collapses. Tests where the app has them. Lint and all tests
pass. Findings: the cause of 14, screenshot paths, lines for `docs/code.md`, what is left open.

## Steps

## Findings
