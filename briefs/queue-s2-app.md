# Brief: `queue` stage 2: the review queue in the app

Role: worker. Branch: the worktree's own, from `main`. Files it may touch: `crates/claude-app/` (Rust, `ui/`,
`gen/android/`), and in `crates/claude-hub/` only the answer prompt's title quoting (below). Not
`docs/code.md`, `STATUS.md`, `plans/` or other briefs: list what `docs/code.md` should gain in Findings and the
lead adds it.

## The symptom

What has to exist (`plans/queue.md` stage 2; decisions 2–7, 10, 11, 17):

- **One section on the home screen**: the open questions first and attention grabbing, as now; the review
  queue after them as a gentle nudge (a count and the items, not alarming). Merged across every paired hub by
  `project.id`, sorted by `order_ms`, each item with its project name and kind.
- **Going through it like mail**: a swipe one way marks an item seen, the other sends it to the back
  (`QueueMark` `seen`/`back`). Opening the queue sends `QueueOpened`. An updated item shows its new lines
  (`new_lines`) marked.
- **An Open list** for actions swiped seen and not yet done, with a way to mark one done.
- **History**: cleared items (the hub keeps them 48 h), reachable from the section.
- **Answering a decision**: its options as buttons and a text field, the default shown. Only while a session
  of its project is live on the item's hub (the hub routes the answer there; `QueueProject::of` on the board's
  sessions tells); otherwise greyed out with its project and a link to start a session there (the existing
  start screens; `project.path` is the folder on the posting machine). Show `QueueResult` refusals.
- **Notifications**: `NotificationKind::Review` on a channel of its own (today it is shown as `notify`), opening
  the item. **Quiet hours** (decision 17) in an app setting, 23:00–08:00 by default: review notifications that
  arrive then aren't posted; when they end, one notification with the count of items still unseen, if any.
  Questions are not held.
- **Hub fix**: the answer prompt quotes the title with Rust's `{:?}`, so quotes or non-ASCII show as escapes
  (`crates/claude-hub/src/server/clients.rs` or wherever `queue-<item>` prompts are built); quote it plainly.

Exit: checked on the Note20 against a temp hub with a live test session posting items: the section, both
swipes, the Open list, history, an answer that reaches the session, a greyed decision with its start link
after the session ends, a review notification, and quiet hours (set to a window around now) holding one back
and posting the count at their end. Screenshots of each in the brief's folder of findings.

## The evidence

`plans/queue.md`, `briefs/done/queue-s1-hub.md` (the hub side: design, wire types, "What stage 2 needs to
know", the `watch` commands for driving a temp hub), `docs/code.md` (the app), `briefs/done/notify2-s3-app.md`
(how the app's notifications, channels and buttons were built and checked).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- **The Note20** only (`ANDROID_SERIAL=R5CN807MWEY`), each check under `flock /tmp/note20.lock`, given back
  between runs. Never the S24. The app's data on the Note20 may be reset for the test; pair it with the temp
  hub.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

The exit above, with unit tests for the merge across hubs, the Open list and history rules, the "can answer"
check, and quiet hours (holding and the count at their end, with the clock passed in). Lint and tests pass.

## Steps

## Findings
