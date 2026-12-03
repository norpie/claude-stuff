# Brief: `polish` items 2 and 6: the agent tree and every agent's context, tokens and time

Role: worker, a large stage: write the Steps first, then run a `chore` through them (`LEAD.md`,
"Large stages"). Branch: `worktree-polish-agents` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`, and `crates/claude-app/` **only after the lead tells you `polish-quick` has landed** (it
edits `crates/claude-app/ui/` and `src/` now; rebase onto `main` before touching the app). Never
`crates/claude-app/src/lib.rs` or `gen/` (the `notify2` worker's). Not `docs/code.md`, `STATUS.md` or
`plans/`. Do the hub side first.

## The symptom

The user's items 2 and 6 (`plans/polish.md`):

2. Agents were meant to be one of the app's strong points, but they sit in a collapsible strip at the top
   of the transcript, and the user has never seen the tree with more than one level. They want a proper
   view of the agent tree (nesting shown, each agent's state, how long it has run or ran, tokens used,
   its model and type), reachable from a session, opening each agent's transcript.
6. The lead (the main session) doesn't show its context level or how far it is from autocompact. Each
   agent should show the same where it applies.

Run time is already in the protocol (`AgentInfo.started_ms`, `Agent.ended_ms`). Tokens, context size
and the autocompact point aren't: find where they can come from (the rows' `message.usage` in the
transcript, anything the mod API gives: `investigations/APP_HUB.md`, the mod API docs it cites, the
statusline's input, the model's context window and Claude Code's autocompact threshold for it), say how
sure each figure is, and have the hub send them (protocol fields that old clients ignore). Check nesting:
whether the hub reports `parent_id` correctly for an agent started by an agent, live, with a real
two-level tree.

## The evidence

`crates/claude-hub/src/protocol.rs` (`AgentInfo`, `Agent`, `SessionInfo`), `state.rs`,
`plugins/hub/`, `briefs/done/hub-s1-read-side.md` (agents, the 2 s sweep), the app's agent strip in
`crates/claude-app/ui/transcript.js`, `docs/code.md`.

## Testing on a phone

The test phone is a Galaxy Note20 Ultra (Android 13, SDK 33), adb over Wi-Fi at `192.168.0.107:5555` (it was `R5CN807MWEY` on USB), on a charger for the night.
Run every adb command, `claude-app-install` included, with `ANDROID_SERIAL=192.168.0.107:5555` (or `-s`): the
user's own S24 must never be touched. It has no hubs paired; pair it only with temp hubs of your own (own
socket, port and state dir, the mod switched off in test sessions with `enabledPlugins: {"hub@claude-stuff":
false}` beside `--plugin-dir`), and don't touch the user's `claude-hub` service, its paired devices or their
sessions. Screenshots with `adb exec-out screencap -p`. Package lists need `--user 0` (a Secure Folder is
user 150). Build the APK with `nix develop .#android -c claude-app-apk` from your worktree.

**The phone is shared by three workers tonight**, and every install replaces the same app. Hold the lock for
the whole of each phone session (install, pair, check, screenshots), and keep sessions short:
`flock /tmp/note20.lock -c '<your commands>'`, or for a longer interactive spell take it with
`exec 9>/tmp/note20.lock; flock 9` in one shell and release it by closing that shell. Install your own build
at the start of each session, since another worker's may be on it; remove the temp hubs you paired before
releasing. Do builds and everything else outside the lock.

## What a good answer looks like

Hub: the figures in the protocol with tests, checked live on a temp hub with a session whose agent starts an
agent. App: the tree view and the context figures for the lead and agents, on the Note20, dark and light.
Lint and tests pass. Findings: where each figure comes from and how exact it is, what the user should try,
lines for `docs/code.md`.

## Steps

## Findings
