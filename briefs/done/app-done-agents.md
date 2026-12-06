# Brief: the app's finished agents in one row, and queue projects named by folder

Role: worker. Branch: `worktree-app-done` from `main`. Files it may touch: `crates/claude-app/`,
`crates/claude-hub/src/protocol.rs` (`QueueProject`) and what it needs in `crates/claude-hub/`, and
`docs/code.md`. Not `crates/claude-tui/` (another worker is on it), `plans/` or `STATUS.md`.

## The symptom

1. **Finished agents stack up in the app's agents tree.** The user asked for them to be collapsed; 5795207
   (`feat(app): finished agents collapse in the tree`, `ui/agents.js`) collapsed each finished agent's own
   subtree instead. What they want: all of a session's finished agents in one row, `N done`, closed by default,
   opening on a tap. Running and idle agents stay listed as they are. Replace the 5795207 behaviour rather than
   adding to it.
2. **Queue project names (the user's decision, 2026-12-06: "match the folder name everywhere").** The hub's
   `QueueProject::of` names a project by the last part of its git remote (`claude-stuff`), or of the folder
   when there's no remote (`agent-…` for a worktree). The board and notifications name it by its folder,
   with a worktree under `.claude/worktrees/` resolved to its repo's folder (`claude`): see
   `crates/claude-tui/src/board.rs` `project_name`, which the TUI's queue now uses. Make the hub's `name`
   the same; keep `id` as it is (remote-based, so one repo on two machines stays one project). Check what the
   app and `claude-transcript`'s `queue.rs` do with the name (they keep the newest item's name per project)
   and that nothing else depends on the old name.

## What a good answer looks like

Item 1: the app's JS tests if `crates/claude-app/tests` covers `agents.js`, else a new one; then checked on
the Note20 (`flock /tmp/note20.lock`, `ANDROID_SERIAL`), with a screenshot of a session with several finished
agents, closed and open. Never the S24. Item 2: unit tests in the hub for a repo with a remote, without, and a
worktree. Lint clean, workspace tests pass, the five nix packages build (claude-hub, claude-notify,
claude-tui, claude-usage, claude-workflow). The hub change reaches the user only on their deploy; say so in
the report.

## Steps

Worktree note: the harness pins this worker to `.claude/worktrees/agent-a5875a0e212d653f3`, branch
`worktree-agent-a5875a0e212d653f3` (same base, 660a8e1), so the work is there, not in `app-done`.

1. **Hub names a queue project by its folder.** `crates/claude-hub/src/protocol.rs`: a `pub fn
   project_name(repo_root, cwd)` (the folder of the repo root, else of the cwd; a path under
   `/.claude/worktrees/` counts as its repo), used for `QueueProject::of`'s `name`; `id` and `path` unchanged.
   `crates/claude-app/src/board.rs`: its copy of `project_name` replaced by the hub's (re-exported, its test
   kept). Tests in `protocol.rs`: a repo with a remote (`name` is the folder, not the remote's last part), one
   without, a worktree with and without a remote. Check: `cargo nextest run -p claude-hub -p claude-app
   -p claude-transcript`.
2. **One `N done` row for a session's finished agents.** `crates/claude-app/ui/agents.js`, `ui/style.css`: the
   top-level agents whose whole subtree has finished (`!running(a)`) leave the list and go under one row at
   its end, `N done` (N = the agents under it, nested ones included), closed by default, opening and closing
   on a tap; open, each shows as a full row with its own agents nested. The open state is per session, for
   the app's life. Running and idle agents (and finished ones nested under a running one) stay as they are.
   The 5795207 per-agent fold (`expanded`, `.ag-fold`, `+N`, the folded share) goes. A new test,
   `crates/claude-app/tests/agents.test.mjs` (`node --test`): loads `agents.js` in a `vm` with stub `h`/`$`,
   renders a session with running, idle and finished agents, checks the row's count, that it starts closed,
   and that a tap opens it. Check: `node --test crates/claude-app/tests/`.
3. **On the Note20.** The APK from this branch (`nix develop .#android -c claude-app-apk`), a temp hub of my
   own (own socket, port, state dir) with a session that has several finished agents and a running one, fed
   over the mod socket rather than a live claude session if the protocol allows; paired, the tree screen
   closed and open, screenshots kept under `/tmp/app-done/shots/`; the temp hub unpaired in the app and
   stopped before the lock goes back. Files: none in the repo. Check: the screenshots.
4. **Docs and the full checks.** `docs/code.md` (the hub's `project_name`, `agents.js`'s done row, the JS
   test). Check: lint, workspace nextest, the five nix builds.

Who builds: I do. Two steps write code, each small (one function with tests; one render change with its
test), and the rest is a phone run and checks.

## Findings

### Step 1 (92ae3f8)

- `claude_hub::protocol::project_name` is the app's and the TUI's function moved into the hub; the app's
  `board.rs` re-exports it (its duplicate test dropped; the hub has it). The TUI keeps its own copy (not
  touched here; it could re-export the hub's later).
- Who reads `QueueProject.name`: `claude-transcript`'s `queue.rs` (the newest item's name per project id wins,
  so once the deployed hub posts one item in a project, that project's older items show the new name too; until
  then old items in `queue.json` keep their remote-based name), the app's `queue.js` (`project_name`, shown
  only), the hub's log line (`server/mod.rs` 802) and `watch.rs`'s print. Nothing matches on the name; matching
  is by `id`, which is unchanged.
- One app test asserted the old name: `tests/hubs.rs` `a_decision_is_answered_and_greys_out_when_its_session_ends`
  (folder `/work/project`, remote `.../proj.git`), now `project`.
- Live on the temp hub (step 3): a session in `<...>/repos/claude/.claude/worktrees/agent-demo` with remote
  `git@github.com:u/claude-stuff.git` posted `{"id":"github.com/u/claude-stuff","name":"claude"}`.

### Step 2 (c497490)

- Finished = `!running(a)` over the agent's whole subtree, so an agent that ended but still has a running
  child stays in the list, and finished agents nested under a running one stay where they are.
- `N` counts every agent under the row, nested ones included, so it matches the rows shown when open.
- Open state is a `Set` of `<hub>/<session>` for the app's life, like the old `expanded`.
- The test needs only Node (22 on this machine, not in the nix shell): `node --test
  crates/claude-app/tests/agents.test.mjs` (a directory argument fails on Node 22). 3 tests pass.

### Step 3: the Note20 (19:51 to 19:53)

The APK from c497490 (`target/claude-app.apk`), on the Note20 by USB (`ANDROID_SERIAL=R5CN807MWEY`) under
`flock /tmp/note20.lock`. A temp hub from this branch (`/tmp/app-done/mod.sock`, `0.0.0.0:47893`, state in
`/tmp/app-done/state`, empty config, machine `apptest`), fed by `/tmp/app-done/feed.sh` over the mod socket: one
session in a worktree of `claude` (remote `claude-stuff`), seven agents (two running, four finished top-level,
one finished Explore nested under a finished one, one failed) and a review item. No claude session needed.

- Tree closed: lead, the two running agents, then `› 5 done` (`shots/05-tree-closed.png`).
- Tap: opens below the row with a guide line, the five in order, the nested Explore under its parent, the
  failed triage in red (`shots/06-tree-open.png`); a second tap closes it (`shots/07-tree-closed-again.png`).
- The queue item on home reads `done  claude` (`shots/03-board.png`); the board card was already `claude`.
- Phone state before and after: dark mode (`ui_night_mode` 2), screen timeout 600000, the app's
  `POST_NOTIFICATIONS` not granted (its prompt was dismissed with back, not answered). The temp hub was
  removed in the app, the lock released and the hub stopped.
- Pairing by `adb shell "input text '<uri>'"` puts a space after `?`; one forward-delete there fixes it.
- Screenshots: `/tmp/app-done/shots/` (not in the repo).

### Step 4: the checks (rebased onto main e14cdf3, 20:30)

- Lint clean; `node --test crates/claude-app/tests/agents.test.mjs` 3 pass; workspace nextest 1049 pass.
- Before the rebase, `claude-tui::usage the_sidebar_shows_the_sessions_context_and_plan_share` failed on
  660a8e1 too: the fixture's transcripts had fixed dates that fell out of the test's week. Fixed on main
  (e14cdf3).
- The five nix packages build. The claude-hub package's test phase failed three times before passing, each
  time on a different `tests/serve.rs` test, each with `Connection reset by peer`
  (`a_client_logging_in_gets_the_recent_commands_after_its_catch_up`, `a_lost_welcome_does_not_lock_the_client_out`,
  `a_watching_device_gets_the_turn_notification_and_another_does_not`), under load around 40. Main's hub built
  clean once, and this branch's passed on the fourth try. None of these tests touch queue project names, so it
  looks like an intermittent fault in the nix sandbox that predates this branch, but that rests on one clean
  run of main. Left open.
