# Brief: `queue` stage 1: the review queue in the hub

Role: worker. Branch: `worktree-queue-s1` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`, and in `crates/claude-app/` only what the protocol change forces to compile (exhaustive
matches, test literals); the app's queue is stage 2. Not `docs/code.md`, `STATUS.md`, `plans/` or other
briefs: list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

What has to exist (`plans/queue.md` stage 1; decisions 2–5, 7, 8, 10, 12–16):

- **Items**: kind (done, problem, action, decision with its default), title, a line or two, links (brief,
  commit, screenshot, APK; paths or URLs), source session and machine, and a key chosen by the poster. A post
  with an existing key in the same project updates that item; an update to a seen item makes it unseen again
  and marks which line is new.
- **Projects** are identified by the folder's git remote (the same repo on two machines is one project), and
  by the folder path on that machine when it has no remote. Each item carries the project id and a readable
  name.
- **On disk** in the hub's state dir, so items outlive sessions and hub restarts. Unseen items never expire;
  cleared (seen, or done for actions) ones are kept as history for 48 hours, then dropped.
- **User state on the hub**, shared by every device: seen, sent to the back (order only), done; an action
  swiped seen stays open until marked done or closed by the lead; the time the user last opened the queue.
- **The mod's `review` tool** beside `notify` (`mcp__hub__review`): post or update an item; list this project's
  items with their seen, open and answered state and the user's last look; close an action. A session sees
  only its own project's items. Its description says workers report to the lead and only the lead posts.
- **Clients**: the queue across all projects in the snapshot and as changes, and messages for seen, to the
  back, done, opened-the-queue, and an answer to a decision.
- **Answers**: a decision can be answered only while a session of its project is live; the answer goes as a
  prompt to the session that posted it if live, else the project's newest live session, and is kept on the
  item. With no live session the hub refuses it with a reason the app can show.
- **Notifications** for decisions and problems through notify2's path (at any hour; the phone handles quiet
  hours in stage 2); none for done or action items. Withdrawn once the item is seen.
- Older apps and mods still talk to the new hub (`HubInfo.features` gains `queue`).

Exit: a temp hub keeps its items over a restart, and `claude-hub watch` goes through a queue a live test
session posted: sees items, marks seen, sends one to the back, answers a decision that then reaches the
session as a prompt, and the session's `review` list shows it all.

## The evidence

`plans/queue.md` (decisions and stages), `plans/PLAN.md`'s `queue` entry, `docs/code.md` (hub, mod, app),
`briefs/done/notify2-s2-hub.md` (the last change of this shape: the mod's `notify` tool, notifications in the
protocol, per-device state, `features`), `crates/claude-hub/src/server/folders.rs` (`git_state`, for the
remote).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- No phone needed for this stage.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

The exit above, with unit tests for the store (update by key, unseen on update, 48 h history, restart) and
an integration test in `tests/serve.rs` for the client messages and the answer routing. Lint and tests pass.

## Steps

## Findings
