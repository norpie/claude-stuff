# Brief: `polish` items 9–11: agents' states and who said what

Role: worker. Branch: `worktree-polish-agents2` from `main`. Files it may touch: `crates/claude-hub/`,
`crates/claude-app/` (not `gen/`), `plugins/hub/`. Not `docs/code.md`, `STATUS.md`, `plans/` or other briefs:
list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

From the user's use of the app on 12-04 (`plans/polish.md`, items 9–11; decision 2 there: no hint prose,
states show by look). The user's screenshots are in `/tmp/polish-agents2/user-1.jpg` to `user-4.jpg`.

9. **"null" on an empty agent tree.** A session with no subagents shows the lead's card and then the word
   `null` (`user-1.jpg`). It should show nothing, or a word at most.
10. **Agents shown done while they work.** A sub-subagent that is building and running commands almost always
    shows `done`, while the agent above it shows `waiting` on it (`user-2.jpg`: the worker `waiting`, its coder
    `done`). The coder there was resumed with `SendMessage` for each step, as `worker.md` now has workers do,
    so an agent that finished once and was resumed is a likely case, but check it rather than assume it. Find
    where the state comes from (the mod, the hub's `state.rs`, the app's `board.rs`) and make an agent that is
    working show as running, at any depth. Related, from `briefs/done/polish-agents.md`'s open list: a note to a
    waiting agent is refused `agent_gone`, an agent still waiting when its session ends stays `waiting`, and a
    running agent the app hasn't seen busy shows no state word. Fix those on the way if they share the cause.
11. **Who is speaking.** In a subagent's transcript, the messages it gets from its supervisor (the spawn
    prompt, `SendMessage` notes) aren't told apart from its own text (`user-4.jpg`: "Understood; I'll release
    the phone..." is the worker's reply to a lead message that doesn't show as the lead's). In the lead's
    transcript, the notices and results coming from subagents look like the lead's own lines (`user-3.jpg`).
    Each message should show by look who it is from: the supervisor (by its name or role) into a subagent, and
    which agent into the lead, with the agent's name, tied to its transcript as now.

Also, in the same rendering code: a sent prompt with images shows its `[Image: <path>]` lines as text (open
from `briefs/done/polish-sessions.md`); show them as thumbnails or an image tag instead.

## The evidence

`docs/code.md` (the hub and app sections), `briefs/done/polish-agents.md` (the agent tree, states, the open
list), `briefs/done/polish-sessions.md` (images in prompts), `briefs/done/app-s3-transcripts.md` (rows, agent
reports, the transcript items), `briefs/done/hub-s1-read-side.md` (what the mod reports per agent).
`~/.claude/projects/-home-norpie-repos-claude/66392b62-9916-4d4a-99da-a4d7858c3e48/` holds the lead session's
transcript with its subagents from last night and today (read-only), including a worker that resumed a coder.

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices or the user's live sessions. A test session that spawns a subagent, which spawns
  and resumes one of its own, reproduces 10 and 11; keep those agents tiny (haiku if the test allows).
- **The test phone** is the Note20 on USB, `ANDROID_SERIAL=R5CN807MWEY` on every adb command,
  `claude-app-install` included. Never the S24. Take `flock /tmp/note20.lock` and give it back between checks.
  Pair it only with your temp hubs and unpair at the end. Screenshots with `adb exec-out screencap -p`.

## What a good answer looks like

On the Note20 against a temp hub: no `null`; a resumed sub-subagent shows running while it works and done when
it has finished, with its supervisor's state matching; in a subagent's transcript the supervisor's messages
marked as the supervisor's, and in the lead's the agents' notices marked with the agent; a prompt's images as
images. Tests for the state cause (a recorded sequence in the style of the existing fixtures) and the app's
items. Lint and all tests pass; older hubs and apps still talk to each other. Findings: the cause of 10 with
the evidence, screenshot paths, lines for `docs/code.md`, what is left open.

## Steps

<Yours, before any code.>

## Findings
