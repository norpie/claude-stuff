# Brief: a non-blocking `ask` in the hub's mod, and the notification gaps left from notify2 and queue

Role: worker. Branch: `worktree-notify2-s4-ask` from `main`. Files it may touch: `plugins/hub/`,
`crates/claude-hub/src/protocol.rs`, `crates/claude-hub/src/watch.rs`, `crates/claude-hub/src/state.rs`,
`crates/claude-hub/src/server/` except `spend.rs` and `clients.rs`, new test files under
`crates/claude-hub/tests/` (not `serve.rs`, which `briefs/hub-flaky-tests.md` owns), `crates/claude-app/`,
`.claude-plugin/marketplace.json`, `docs/code.md`, this brief. Uses the Note20 through `flock /tmp/note20.lock`.

## The symptom

claude-notify was switched off on 12-08 (`644837e`, `plans/notify2.md` stage 4). Its `ask` MCP tool let Claude
put a question with up to three answer buttons on the phone without blocking its turn; the answer came back
later (a Stop hook rewoke the session). The hub's mod has only `notify` and `review`, so that is gone. The user
chose (12-08) to add `ask` to the mod.

What has to exist:

1. **`ask` in the mod** (`mcp__hub__ask`): a question, up to three options, returns at once with an id. The
   phone shows it as a notification with answer buttons and a reply field, as `AskUserQuestion` questions
   already are (notify2 stage 3). The answer reaches the asking session as a prompt (the route the queue's
   decision answers already take, `plans/queue.md` decisions 13 and 14), and is withdrawn everywhere once
   answered. A way for Claude to read the answer if it is still in the turn is welcome, not required.
2. The gaps the notify2 and queue stages left (`plans/notify2.md` Left open, `plans/queue.md` log 12-05):
   - an answer the hub refuses after the app sent it isn't reposted;
   - watches are lost when the app and the hub restart together (the hub keeps them in memory; persist them
     in its state dir, or have the app keep and re-send them);
   - Android groups the notifications once four stand and a tap on the group opens the home, not a session
     (`briefs/done/notify2-s3-app.md` lines 229 and 286): set an explicit group per kind with a summary that opens
     something useful, or keep the service's notification out of the group;
   - a notification held in quiet hours is only ever posted inside the end-of-hours count, never alone;
   - Android's back from a queue item opened by a notification leaves the app instead of going home;
   - a force-stopped app or a cleared shade doesn't get its standing notifications reposted.

## The evidence

- claude-notify's `ask` and rewake: `crates/claude-notify/src/` (`briefs/done/m3-s3-ask-answer.md`,
  `briefs/done/m3-s5-rewake.md`).
- The mod's `notify` and `review` tools: `plugins/hub/hooks/register.ts`; the hub side in
  `crates/claude-hub/src/server/` (`/mod/notify`, `/mod/review`) and `queue.rs` (answers routed to a session).
- The app's notifications: `crates/claude-app/src/notifications.rs`, `notifier.rs`, the Kotlin in `gen/android`.
- `docs/code.md` maps the rest.

## What was ruled out, and how

Nothing tried yet.

## What a good answer looks like

On the Note20 against a temp hub with a live haiku session: Claude calls `ask`, the question shows with its
buttons with the screen off, a button answer and a typed answer each reach the session as a prompt, and the
notification is withdrawn. Each gap above either fixed and shown on the phone, or written up here with why it
can't be. An older app and the previous mod still work against the new hub. Lint and tests pass. The mod's
version bumped and `docs/code.md` updated.

## Steps

<The worker's spec, before any code.>

## Findings
