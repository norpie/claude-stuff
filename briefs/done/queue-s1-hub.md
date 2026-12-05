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

Written 02:00 from the code at `f55e9a8`. Branch: `worktree-agent-a09924b61e72ac561` (the harness's name for
this worktree, standing in for `worktree-queue-s1`). The design, where the decisions are silent:

- **Outside the numbered events.** The queue is the hub's own state, on disk, not a session's, so it travels
  like usage and commands: `ServerMsg::Queue` (the whole list and the user's last look) after every login's
  catch-up, resumed or not, and again after a lag; `ServerMsg::QueueChanged` to every client on each change.
  Older apps skip both (they skip a `ServerMsg` they can't parse). Not a field of `Snapshot`.
- **Project** (`QueueProject::of(&SessionInfo)`): the session's `repo_remote` (the mod sends `origin`'s URL
  from `$.session.repo()`, whose `root` is already the main tree's for a worktree) normalised to `host/path`
  (scheme, `user@`, port, trailing `/` and `.git` dropped; scp form `host:path` read as `host/path`; host
  lowercased): `id` = that, `name` = its last part. No remote: `id` = `path:<machine>:<repo_root or cwd>`,
  `name` = the folder's last part. `path` = `repo_root` or `cwd` on the posting machine (the app's start
  link). The hub needs no git reading of its own.
- **Ids** `q<n>`, `n` kept in the file, so unique per hub across restarts; the app keys by hub and id. Each
  hub keeps the items its own sessions posted; the app merges by project id (stage 2).
- **Lines.** The poster's `text` is split into `lines` (blank ones dropped). When the user marks an item seen
  the store keeps the lines as they were (`seen_lines`, on disk only); after an update `new_lines` holds the
  indexes of the lines not among them (empty for an item never seen: all of it is new).
- **States.** `seen_ms`; `order_ms` (= `updated_ms`, or the time of the last send-to-back: clients sort by it,
  oldest first); `done_ms` and `done_by` (a device name, or `lead`); `answer`; `cleared_ms`, set when the
  item is cleared: an action when done (by the user, which also marks it seen, or closed by the lead, seen or
  not), any other kind when seen. Cleared items are dropped 48 h after `cleared_ms`; uncleared ones never.
  An update (a post with the key of a kept item in the same project) replaces kind, title, lines, links,
  default and options, bumps `updated_ms`, `order_ms` and `updates`, and clears `seen_ms`, `done_ms`,
  `done_by` and `cleared_ms`; the answer is kept. A post on the key of a dropped item makes a new one.
- **Answers.** Only a decision; text trimmed, 1–4000 chars. The target: the posting session if it is live
  (not ended, connected, runs commands), else the project's live session with the newest `first_seen_ms`;
  none: refused `no_session`. Delivered as a prompt command (`state.command`, id `queue-<item>-<now_ms>`, by
  the device's name) with text `The user answered your review item <key> ("<title>"): <answer>`; a command
  the state refuses outright (`unsupported`, ...) refuses the answer with that reason. Accepted: kept as
  `answer {text, by, at_ms, session_id}`, the item marked seen. A second answer replaces the first and is
  sent again.
- **Notifications.** A post or update of a decision or problem raises one in the posting session:
  `NotificationKind::Review`, `item_id` set, title `Decision: <title>` or `Problem: <title>`, text the lines
  joined by newlines, for every device. Any earlier one of the same item is withdrawn first (`replaced`),
  wherever it stands. Marked seen, done, answered, closed or dropped: withdrawn `seen`. `opened` leaves them
  (only questions and these survive it). A posting session already removed: no notification; the item is
  still kept.
- **Locks.** A queue change takes the state lock, then the queue lock, writes `queue.json`, publishes the
  notification events and sends `QueueChanged`, all under both, so `catch_up` (under the same two) misses
  and repeats nothing.
- **File** `<state_dir>/queue.json`, `{next_id, last_opened_ms, items: [{item, seen_lines}]}`, written with
  `config::write_atomic` (0600) after each change. Missing: empty. Unreadable: renamed to `queue.json.bad`,
  a line on stderr, start empty. Expired items are dropped at load and by the sweep.
- **Limits.** `key` 1–128 chars, `title` 1–200 (cut), `text` cut to 2000, at most 10 links of at most 1000
  chars each, `options` at most 6 of 200; `default` cut to 1000. No item count cap (48 h history keeps it
  small); noted as open.
- `HubInfo.features` gains `queue`. Mod version 0.10.0.

1. **Protocol.** In `protocol.rs`:
   `QueueKind {Done, Problem, Action, Decision, #[serde(other)] Other}` (snake_case);
   `QueueProject {id, name, path}` with `QueueProject::of(&SessionInfo) -> QueueProject` and a pub
   `normalize_remote(&str) -> Option<String>`;
   `QueueLink {label: Option<String> (default, skipped when none), target}`;
   `QueueAnswer {text, by, at_ms, session_id: Option<String>}`;
   `QueueItem {id, project, key, kind, title, lines: Vec<String>, new_lines: Vec<usize>, links, default:
   Option<String>, options: Vec<String>, session_id, machine, posted_ms, updated_ms, updates: u32, order_ms,
   seen_ms: Option<u64>, done_ms: Option<u64>, done_by: Option<String>, answer: Option<QueueAnswer>,
   cleared_ms: Option<u64>}` (vectors and options `serde(default)` and skipped when empty);
   `QueueList {items, last_opened_ms: Option<u64>}`;
   `QueueMark {Seen, Back, Done}` (snake_case);
   `ClientMsg::QueueMark {item_id, mark}`, `ClientMsg::QueueOpened`, `ClientMsg::QueueAnswer {item_id,
   text}`;
   `ServerMsg::Queue(QueueList)`, `ServerMsg::QueueChanged {items: Vec<QueueItem>, removed: Vec<String>,
   last_opened_ms: Option<u64>}`, `ServerMsg::QueueResult {item_id, accepted, reason: Option<String>,
   session_id: Option<String>}`;
   `NotificationKind::Review`, `Notification.item_id: Option<String>` (default, skipped when none);
   the mod's `ReviewRequest {session_id, #[serde(flatten)] action: ReviewAction}` with `ReviewAction`
   tagged `action`, snake_case: `Post {key, kind, title, text (default), links (default), default
   (default), options (default)}`, `List`, `Close {key}`; `ReviewReply {known, error: Option<String>, item:
   Option<QueueItem>, items: Vec<QueueItem>, last_opened_ms: Option<u64>}` (all but `known` default).
   Only what compiling forces elsewhere: exhaustive `ClientMsg`/`ServerMsg`/`NotificationKind` matches and
   `Notification` literals in `state.rs`, `watch.rs`, `client.rs`, `server/clients.rs` (the new client
   messages ignored for now), and in `crates/claude-app/src/*.rs` (the new messages ignored; `Review`
   shown as `notify`). Tests in `protocol.rs`: round trips of an item, the three client and three server
   messages and a review request of each action; `normalize_remote` on `git@github.com:u/r.git`,
   `https://GitHub.com/u/r/`, `ssh://git@host:22/u/r.git`, `file:///x/r`, and a bare path;
   `QueueProject::of` with and without a remote; an unknown kind reads as `Other`; a `Notification` without
   `item_id` parses.
   Files: `crates/claude-hub/src/protocol.rs`, and as forced `crates/claude-hub/src/{state.rs,watch.rs,
   client.rs,server/clients.rs}`, `crates/claude-app/src/*.rs`. Check: lint, all tests.
2. **Store.** New `crates/claude-hub/src/server/queue.rs` (`pub mod queue` in `server/mod.rs`, nothing else
   there yet): `Queue` with `load(path) -> Queue` (missing/unreadable as above, expiry at `now`), `save`,
   `post(project, session_id, machine, Post fields, now) -> Result<(QueueItem, bool /*new*/), QueueError>`,
   `list(project_id) -> Vec<QueueItem>`, `items() -> Vec<QueueItem>` (by `order_ms`), `get(id)`,
   `close(project_id, key, now)`, `mark(item_id, QueueMark, by, now)`, `opened(now)`, `last_opened_ms()`,
   `set_answer(item_id, QueueAnswer, now)`, `expire(now) -> Vec<String>`; `QueueError` with `as_str`
   (`bad_request`, `unknown_kind`, `unknown_item`, `not_action`, `not_decision`, `bad_answer`). `Done` on a
   non-action: `not_action`. All rules from the design above; no locking, no I/O but `load`/`save`.
   Tests: a new post; an update by key (same id, fields replaced, `updates` 1); the same key in another
   project is a new item; an update of a seen item unseen again with `new_lines` right; an action seen stays
   uncleared until done or closed; back moves `order_ms` only; history dropped after 48 h and kept before;
   an unseen item never dropped; save then load gives the same items, `next_id` and last look; a corrupt
   file is moved aside; limits. Files: `crates/claude-hub/src/server/{queue.rs,mod.rs}`. Check: lint, all
   tests.
3. **State.** In `state.rs`: `pub fn review_raise(&mut self, item: &QueueItem, now) -> Vec<Numbered>`
   (withdraws the item's standing one anywhere as `replaced`; raises in `item.session_id` if that session is
   known and the kind is decision or problem); `pub fn review_withdraw(&mut self, item_id, reason) ->
   Vec<Numbered>`; `opened` keeps `Review` ones; `pub fn answer_target(&self, project_id, poster) ->
   Option<String>` and `pub fn session_info(&self, id) -> Option<&SessionInfo>`. Tests in its style: raise
   for a decision and a problem, none for done or action, a re-raise replacing, withdraw, `opened` keeping
   it, the cap still applying; `answer_target` choosing the poster, then the newest live one of the project
   when the poster has ended, skipping another project's and a disconnected one, and `None`. Files:
   `crates/claude-hub/src/state.rs`. Check: lint, all tests.
4. **Server.** `server/mod.rs`: `Shared.queue: Mutex<Queue>` loaded from `state_dir/queue.json` in
   `serve_with`, `queue_tx: broadcast::Sender<ServerMsg>`; a helper that, under both locks, saves, publishes
   and sends a `QueueChanged`; `POST /mod/review` (`ReviewRequest`: unknown session `known: false`; `post`
   computes the project from the session's info and raises or withdraws the notification; `list` the
   session's project's items and the last look; `close`), errors in `ReviewReply.error`; the sweep calls
   `expire` (withdraw, save, `QueueChanged {removed}` when any). Features + `queue`. `server/clients.rs`:
   `QueueMark`, `QueueOpened` (no reply; broadcast `QueueChanged` with no items and the new
   `last_opened_ms`), `QueueAnswer` (routing as above; `prompted` not set), each answered by
   `QueueResult` to the sender (`QueueOpened` excepted); `ServerMsg::Queue` after `Watching` in the
   catch-up, the `queue_tx` receiver taken there; its changes forwarded in the loop, a lag answered with a
   fresh `Queue`. `tests/serve.rs`: a decision posted by `/mod/review` reaches a client as `QueueChanged`
   and a `review` notification; `QueueMark seen` withdraws it, `list` then shows it seen; `QueueOpened`
   shows in `list`; `back`; an answer with the poster live reaches its `/mod/poll` as a prompt; with the
   poster ended it goes to the project's other live session; with none it is refused `no_session`; a hub
   stopped and started again on the same state dir sends the item in `Queue` after the login. Files:
   `crates/claude-hub/src/server/{mod.rs,clients.rs,queue.rs}`, `crates/claude-hub/tests/serve.rs`.
   Check: lint, all tests.
5. **`watch` client.** `lines()` prints `Queue` as `queue <n> items, last opened <HH:MM|never>` and one
   line per item: `item <id> <kind> <unseen|seen|open|done|cleared> [<project name>] <key> "<title>":
   <lines joined by " / ">` plus ` new <i,j>` and ` answer "<text>" by <who> to <session>` when present;
   `QueueChanged` as the same item lines, `item removed <id>` and `queue opened <HH:MM>`; `QueueResult` as
   `queue <id> accepted[ to <session>]` or `queue <id> refused <reason>`. Stdin: `seen <id>`, `back <id>`,
   `done <id>`, `queue-opened`, `decide <id> <text>`. Tests in `watch.rs`'s style for the lines and the
   parsing. Files: `crates/claude-hub/src/watch.rs`. Check: lint, all tests.
6. **Mod `review` tool.** `register.ts`: registered beside `notify` on `session.start` (`isDeferred: false`),
   input `action` (`post`, `list`, `close`), `key`, `kind` (`done`, `problem`, `action`, `decision`),
   `title`, `text`, `links` (strings: paths or URLs, sent as `{target}`), `default`, `options`; only
   `action` required, the rest checked per action. Description: the user's review queue for this project,
   seen on their phone: post or update an item under a key you choose (a later post with the same key
   updates it and shows it unseen again), list this project's items with what the user has seen, answered
   or left open and when they last looked, close an action that's done; a decision's answer arrives as a
   prompt; only the lead posts, workers report to the lead. `tool.run` for `mcp__hub__review` posts
   `/mod/review` with `$.session.id()`; results: post `Posted <id> (new|updated).`; close `Closed.`; list as
   text, `The user last opened the queue at <local time>` (or `has not opened the queue`) then per item
   `- <key> (<kind>, <unseen|seen|open|done|cleared>): <title>` and an indented `answered: "<text>" (<by>,
   <time>)` when answered. Errors as `{deny}`: no socket, 404 (`this hub has no review queue`), `known:
   false`, `error`. `MOD_VERSION` 0.10.0. Files: `plugins/hub/hooks/register.ts`. Check: the live run
   (step 7).
7. **Live (me).** Temp hub `/tmp/queue-s1` (own socket, port, state dir), `watch` paired, a haiku session in
   a `/tmp` git repo with a remote, the worktree's mod (user's mod off): the session posts a decision, a
   problem, a done and an action through `review`; `watch` sees them and the two notifications; `seen`,
   `back`, `done`, `queue-opened`; `decide` reaches the session as a prompt; the session's `review list`
   shows seen, open, answered and the last look; an update to a seen item comes back unseen with `new`; the
   hub stopped and started on the same state dir keeps the items. Older peers: `main`'s `watch` against the
   new hub, and the new hub with a `main` mod session.

Builders: steps 1 to 6 write code, so a `coder` builds them, resumed per step in one worktree; step 7 stays
with me (runs).

## Findings

### Step 1 (coder)

`ea84366`: the wire types as specified, with tests; forced edits in `clients.rs` (new client messages in
the login matches, ignored after it), `client.rs` (`note()`), `watch.rs` (prints nothing yet), `state.rs`
(`item_id: None`) and the app's `notifications.rs` (`Review` shown as `notify`). 634 tests pass, lint clean
(coder's run). Reviewed. Its choices: `normalize_remote` gives `None` for a remote with no host or path
(`file:///x/r`, a bare path), so those fall back to the path id; `user:pw@` stripped too; a port dropped
only when all digits.

### Step 2 (coder)

`70c88f3`: `server/queue.rs` (`Queue`, `Post`, `QueueError`), 16 store tests, 651 pass, lint clean (coder's
run). Reviewed. Its choices: an update also takes the new poster's `session_id`, `machine` and `project`
(so routing and notifications follow the last poster, which decision 14 wants); `items()`/`list()` sort by
`order_ms`, `posted_ms`, id; `load(path, now)`; over-limit keys, links, options and empty title/target are
`bad_request`, the rest cut; `Done`/`close` keep the first `done_by`; seeing clears `new_lines`; an
answer marks seen; a file that can't be read (not corrupt) gives an empty queue and is left alone.

### Step 3 (coder)

`1e4da2d`: `review_raise`, `review_withdraw`, `session_info`, `answer_target`, `opened` keeping review
notifications; 8 tests, 659 pass, lint clean (coder's run). Reviewed. Title and text cut with the notify
limits; the poster is the target whenever live (its project not re-checked); ties on `first_seen_ms` go to
the larger session id; an update to done or action withdraws the old notification and raises none.

### Step 4 (coder)

`524f49b`: `Shared.queue`/`queue_path`/`queue_tx`, `publish_queue` (save, then `QueueChanged`), `/mod/review`,
`expire_queue` in the sweep, feature `queue`; `QueueMark`, `QueueOpened`, `QueueAnswer` in `clients.rs`,
`Queue` after `Watching` in the catch-up, a lag answered with a fresh `Queue`. 5 wire tests (post to two
clients with the notification, seen withdrawing it, other project's session sees nothing; opened and back;
answer to the poster, to the other live session when the poster ended, `no_session`; restart on the same
state dir keeps items, ids and the last look; action open until done, lead close, bad posts). 664 pass,
`serve` run 3 more times green, lint clean (coder's run). Reviewed. Notes: `serve.rs`'s `next_msg` now
skips `Queue` too (a client reading the login in a fixed order meets it after `Watching`, before `Usage`);
the reply has no new/updated flag (`item.updates` 0 is new); close and expiry withdraw as `seen`; a command
kept as refused (e.g. `unsupported`) refuses the answer and stays in the command list.

### Steps 5 and 6 (coder)

`4bd61db` (`watch`: the queue, item, removed, opened and result lines; `seen|back|done <id>`,
`queue-opened`, `decide <id> <text>`; 3 tests, 667 pass, lint clean) and `cee5a0a` (the mod's `review`
tool, 0.10.0; post checked in the mod before sending; 404 read as an older hub). Reviewed. State words in
both: done, then cleared, then open (seen, not cleared: an action), then unseen. A cleared item that isn't
done is a seen non-action, so I made the mod's list say `seen` for it (the session reads that list).

Final check on `68b18f4`: lint clean, 667 tests pass (my run, 02:16).

### Live run, 02:17 to 02:22 (Claude Code in tmux, haiku, manual mode)

Temp hub `/tmp/queue-s1` (debug build of this branch, 127.0.0.1:47971, own socket, state dir and tmux
server), `watch` paired as `w1`, a session in `/tmp/queue-s1/root/proj` (a git repo with origin
`git@github.com:example/queue-test.git`) with the worktree's mod (0.10.0), user's mod off. Logs:
`/tmp/queue-s1/{hub,watch,watch-old}.log`, the file `/tmp/queue-s1/state/queue.json`.

- **Post.** Four `review` posts (decision with default and options, problem, done with a link, action):
  `Posted q1 (new).` to `q4`, no permission prompt for the mod's tool. Project `github.com/example/queue-test`,
  name `queue-test`. `watch` printed the four items and two notifications (`Decision: Ship the build?`,
  `Problem: Flaky test`), none for done or action.
- **Marks.** `seen q2`: cleared, notification withdrawn `seen`. `back q3`: order only. `seen q4` (action):
  `open`. `queue-opened`: `queue opened 02:18`.
- **Answer.** `decide q1 no, wait for the flaky test fix`: a prompt command to the poster, delivered and done
  within a second; the session read `The user answered your review item ship ("Ship the build?"): ...` and
  replied to it; the item cleared with the answer kept, its notification withdrawn.
- **Update.** A post on key `flaky` with a second line: `Posted q2 (updated).`, the item unseen again with
  `new 1`, a new notification. The session's `review list`: last opened 02:18, `ship (decision, seen)` with
  its answer, `phone (action, open)`, `s1 (done, unseen)`, `flaky (problem, unseen)`.
- **No session.** A fifth item (decision `logo`), the session `/exit`ed: `decide q5` refused `no_session`.
- **Restart.** Hub killed and started on the same state dir: `watch` reconnected and got `queue 5 items, last
  opened 02:18` with every state, answer and `new 1` as before.
- **Routing to another session.** A new session in the same folder: `decide q5 the square one` reached it
  as a prompt (the poster had ended).
- **Older peers.** An older `watch` (the notify2-s2 build) paired against the new hub: board, events and
  commands as before, the queue messages skipped, still connected and receiving after them. A session with
  `main`'s mod (0.9.0, no `review` tool): hello, rows, title as before.

Everything started was stopped by PID (hub, both watches, the fifo writer) and the test tmux server killed;
`~/.claude/projects/-tmp-queue-s1-root-{proj,old}` deleted.

### For `docs/code.md`

- `protocol.rs`: the review queue: `QueueItem` (`QueueKind`, `QueueProject` with `of(&SessionInfo)` and
  `normalize_remote`, `QueueLink`, `QueueAnswer`), `QueueList`, `QueueMark`; `ClientMsg::QueueMark`,
  `QueueOpened`, `QueueAnswer`; `ServerMsg::Queue`, `QueueChanged`, `QueueResult`; `NotificationKind::Review`
  and `Notification.item_id`; the mod's `ReviewRequest`/`ReviewAction`/`ReviewReply`. Feature `queue`.
- `src/state.rs`: `review_raise`/`review_withdraw` (a decision's or problem's notification in the posting
  session, withdrawn on seen, done, answer, close or expiry; `opened` keeps them), `answer_target` (the
  poster if live, else the project's newest live session), `session_info`.
- `src/server/queue.rs`: the review queue store: items by project and the poster's key, `q<n>` ids, the
  user's marks (seen, back, done), the last look, answers, lines new since the last seen, 48 h history of
  cleared items; `queue.json` in the state dir (a corrupt one moved to `queue.json.bad`).
- `src/server/mod.rs`: `/mod/review` (post, list, close for the calling session's project);
  `Shared.queue`/`queue_tx`, `publish_queue` (saves, sends `QueueChanged`; lock order state, then queue);
  the sweep's `expire_queue`.
- `src/server/clients.rs`: `QueueMark`, `QueueOpened`, `QueueAnswer` (routed as a prompt command
  `queue-<item>-<ms>`), each but `QueueOpened` answered by `QueueResult`; `Queue` after `Watching` in the
  catch-up and after a lag, `QueueChanged` forwarded.
- `src/watch.rs`: the `queue`, `item`, `item removed`, `queue opened` and result lines; `seen|back|done
  <item>`, `queue-opened`, `decide <item> <text>`.
- Mod 0.10.0: the `review` tool (`mcp__hub__review`), posting to `/mod/review`.

### What stage 2 needs to know

- A client that reads the login's messages in a fixed order meets `Queue` after `Watching`, before `Usage`.
- Item ids are per hub; merge across hubs by `project.id`. `order_ms` is the sort key (oldest first);
  `new_lines` indexes `lines`, emptied once seen. State words: an action is open while `done_ms` is unset;
  any other kind is cleared when seen.
- A `Review` notification carries `item_id`; the hub withdraws it when the item is seen, so the app needn't.
- An answer is refused `no_session` (also `not_decision`, `bad_answer`, `unknown_item`, or a command's
  refusal such as `unsupported` for a session whose mod doesn't run commands).

### Left open

- No cap on the number of items (48 h history should keep it small).
- Each hub keeps only its own sessions' items; the same project on two machines shows in the app as one
  project merged from both hubs, but each session's `review list` sees only its own hub's items.
- Review notifications live in memory: after a hub restart an unseen decision has no notification until
  it is posted again (the item itself is kept).
- The answer prompt quotes the title with Rust's `{:?}`, so a title with quotes or non-ASCII shows escapes.
