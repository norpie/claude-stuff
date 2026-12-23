# Plan

The milestones, each with what it needs first and the check that ends it. `README.md` describes the design they
build; a milestone with stages has its own file here (`<id>.md`), and `../STATUS.md` shows where each stands.
Until 2026-12-02 milestones had numbers; older briefs and logs use them, given below as "was n".

## `usage`: usage monitor and waybar module (was 1)

A daemon that records Claude plan usage and predicts when each limit runs out, a waybar module showing it,
installed through nix. Stages in `usage.md`.

- State: active
- Needs: `setup`
- Optional: none
- Exit: the module shows live numbers from the nix-installed daemon, and the predictor's backtest, scored on
  recorded API samples, beats the linear pace.

## `desktop`: usage window (was 2)

A small floating window with the usage figures and their history (a stacked chart per model), opened from the
waybar module, shipped in the `claude-usage` package. Stages in `desktop.md`.

- State: closed (2026-12-09)
- Needs: `usage` (stage 3: the data exists)
- Optional: none
- Exit: the window shows the history and live figures from the nix build, and the user likes its look and
  feel.
- Done: the usage window from the nix build, with per-model history and the elsewhere band. Called done by the user
  12-09; changes from use go to `polish`.

## `hub`: session hub on each machine

A Rust service on each machine that runs Claude Code, and a thin mod in every session reporting to it: the
sessions and their agent trees, live transcripts, held permission checks and questions answered from outside
the terminal, prompts and aborts sent in. Its protocol is the repo's own, for the app now and the TUI later. It
can also start a new session in a tmux pane from a folder. Design and probe results in
`investigations/APP_HUB.md`; decisions in `hub.md`.

- State: closed 2026-12-03
- Needs: none
- Optional: none
- Exit: on mars and jupiter, installed through nix, a client of the protocol (a test client until the app
  exists) sees every session's agents and transcripts live, answers a permission check and a question, sends a
  prompt, and starts a session from a folder.
- Done: `claude-hub` on mars and jupiter from the nix build, with the `hub` mod in every session: sessions and
  agent trees live, questions raced against the terminal, prompts, aborts and notes, history paging, starting
  `claude` from a folder under the roots, usage forwarded. The user called it done on 2026-12-03 through the
  app's use.

## `app`: multi-agent phone app

An Android app that connects to every machine's hub and handles multi-agent work better than Remote Control:
the sessions and agent trees, transcripts, permissions and questions, prompts, new sessions from a folder, and
usage figures when the `claude-usage` daemon runs on that machine. Decisions in `app.md`.

- State: closed 2026-12-03
- Needs: `hub` (the protocol carries sessions, transcripts, permissions and questions), from stage 2 on;
  stage 1 (the Android build) needs nothing
- Optional: none
- Exit: the user runs a multi-agent session on mars from the phone, start to finish, and prefers it to Remote
  Control.
- Done: a Tauri Android app pairing by QR with every hub: the board, transcripts and the inbox, answers,
  prompts, stop and notes, history, new sessions and usage. The user prefers it to Remote Control
  (2026-12-03).

## `notify2`: notifications through the hub and the app

The app keeps its hub connections in the background with a foreground service and shows the sessions'
notifications itself: questions answered from the notification, turns ending in watched sessions, Claude's own
`notify`. Replaces `claude-notify` and ntfy for Claude Code. Stages in `notify2.md`.

- State: closed (2026-12-09)
- Needs: `hub`, `app`
- Optional: none
- Exit: for a day the user's Claude Code notifications come only from the app, with `claude-notify` off on
  both machines, and a question is answered from a notification.
- Done: the app's notifications in place of `claude-notify` and ntfy, questions answered from them, `claude-notify`
  off on both machines. Called done by the user 12-09; changes from use go to `polish`.

## `attach`: files on review queue items

Agents attach files to queue items: images show in the item, other files download from the app or TUI, an APK
opens the installer. Stages in `attach.md`.

- State: closed 12-22
- Needs: none
- Optional: none
- Exit: an agent posts an item with a screenshot and an APK; on the phone the screenshot shows and the APK
  downloads and opens the installer; the TUI saves both to `~/Downloads`.
- Done: the `review` tool's post takes `files`; the hub copies them (caps 200 MB, 1 GB, 10 per item) and serves
  them in 1 MiB chunks; the app shows images as thumbnails into the new viewer and downloads other files, a
  49 MB APK opening the installer on the Note20; the TUI saves to `~/Downloads` and opens the file. Checked
  with posts made the way the tool makes them; the first real post waits on the deploy.

## `polish`: the app from use

The user's list of changes and additions after using the app, the TUI, the app's notifications and the usage
window (from 12-09), worked in batches. Stages in `polish.md`.

- State: active
- Needs: `app`
- Optional: none
- Exit: the list is empty or what's left is parked or moved, and the user calls it done.

## `spend`: expected usage and what each session costs

Two additions from the user (12-04). The usage bars, in the desktop window and the app, get a mark for where
usage would be now at an even pace to 100% at the reset (user, 12-04), on both the all-models and the Fable bar. The app's session header shows how much
of the plan the session has used, with its subagents at any depth, and each agent's own share in the tree;
the Fable share beside it or in a clearer redesign of the header's bars; option B of the mockups (user, 12-04). Stages in `spend.md`.

- State: closed (2026-12-06)
- Needs: `usage`, `hub`, `notify2` (stage 2: both change the hub's protocol)
- Optional: none
- Exit: the user reads both on the phone and in the window, and the session figures agree with the daemon's
  per-project figures for the same window.
- Done: each session's and agent's share of the weekly limits, computed by the hub with the daemon's weights,
  in the app's session header and agent tree, and the even-pace mark on the usage bars in the app and the
  desktop window. The figures matched the daemon's on a temp hub; the user read them after the deploy (12-06).

## `queue`: a review queue in the hub and the app

What STATUS.md was for (user, 12-04): a glanceable list of what happened while the user was elsewhere, that
knows what they've seen and what they want gone, so the lead needn't repeat it every turn. Items, not a
document: kinds done, problem, action (only the user can do it), decision (with a default that holds);
title, a line or two, links (brief, commit, screenshot, APK), source session and machine, a key so a later
post updates an item instead of adding one. Posted by the lead through a tool beside `notify`; workers
report to the lead. Decisions and problems notify the phone (not at night); done items don't.

User's decisions (12-04):
1. **Going through it** like mail: a swipe one way marks an item done (seen), the other sends it to the back
   of the queue.
2. **One queue for the user** across every project and machine; Claude in a project sees only that
   project's items.
3. **Items live per project** and outlive sessions. A decision can be answered only while a session of its
   project is open; otherwise it shows greyed out with its project.
4. **History** of cleared items for 48 hours.
5. **Sending to the back** only changes the order.
6. **One section** with the open questions on the app's home: real questions always first and attention
   grabbing; queue items a gentle nudge to review.
7. **An update to a seen item** makes it unseen again, with the new line marked.
8. **A session sees when the user last opened the queue**, to tell "hasn't looked" from "looked and left it".
9. **STATUS.md is cut** to the milestones and what is in progress once the queue exists; Finished, Problems
   and Waiting on you move to the queue.

10. **An action item swiped seen** stays in an Open list until it's marked done or the lead closes it.
11. **A decision whose session has ended** offers a link to start one in its project.
12. **Order**: the hub (items, the `review` tool beside `notify`, what the user has seen), then the app's
    home section, then the notes (LEAD.md's rules, STATUS.md cut) once the queue works.

Stages and later decisions in `queue.md`.

- State: closed 2026-12-08
- Needs: `notify2` (stage 3: the app's notifications)
- Optional: `tui` (a desktop view of the queue)
- Exit: after a night of work the user clears the queue on the phone, and the next morning's lead knows from
  it what they've seen and answered without asking again.
- Done: items stored per project in the hub, the mod's `review` tool, the app's home section with swipes, the
  Open list, 48-hour history, answers routed to the project's lead and quiet hours. Since 12-05 the lead
  reports through it and STATUS.md holds only milestones and work in progress; the user has cleared it from
  the phone and the leads read back what was seen and answered.

## `git`: the session's repo, read-only, in the app

From the user (12-05), for after `queue`: a page swiped to from a session's chat that shows the git log of the
session's project as a tree (branches and merges drawn), with each commit's diff viewable. Read-only: no
checkout, commit or any other change.

User's decisions (12-05):
1. **Uncommitted changes show** as well as the log, with their diffs.
2. **The view follows where it's opened**: from the lead's chat it shows the session's folder; from an
   agent's transcript it shows that agent's own folder (its worktree and branch, when it has one).

Stages and later decisions in `git.md`.

- State: closed (2026-12-06)
- Needs: `queue` (the user's order)
- Optional: none
- Exit: from a session on the phone, the user swipes to the log, follows the branches, and reads a commit's
  diff and the uncommitted changes; from an agent's transcript, the same for its worktree.
- Done: a read-only git page in the app, swiped to from a session's chat or an agent's transcript: the log with
  branches and merges drawn, paged, each commit's files and diffs, and the uncommitted changes; the hub reads
  git on a blocking thread. The user checked it on the S24 after the deploy (12-06).

## `dictation`: speech to text in the app's composer

Dictation in the phone app's composer: English only, on the device, with a model downloaded on request from
the settings screen. Tap to record, tap to stop, and the text goes in at the cursor. Stages in `dictation.md`.

- State: closed
- Needs: `app`
- Optional: none
- Exit: on the S24, the user dictates a prompt into a session's composer with the model downloaded from
  settings, and finds it good enough to use.
- Done: 2026-12-10. Parakeet v2 through sherpa-onnx, downloaded from settings; the user finds it good enough on the S24.

## `global`: one workflow for every repo

The lead-and-workers workflow kept here once and imported by every repo that uses it: roles, hook and skills at
user level, generic rules imported into each repo's `AGENTS.md`, `/install-workflow` to set a repo up or convert
a copy, and upkeep through `/reflect` and `/audit-rules`. Stages in `global.md`.

- State: closed (2026-12-09)
- Needs: none
- Optional: none
- Exit: this repo, tandem and keyboard carry no copied shared rules or agents; a change to `RULES.md` shows in a
  session in each; `/install-workflow` sets up a new repo with no hand edits beyond its questions.
- Done: the workflow kept here and imported by this repo and tandem (converted with `/install-workflow`). Keyboard
  isn't converted: the user expects it not to continue. Called done by the user 12-09.

## `tui`: one TUI for every session

Every Claude Code session lives in a hidden tmux pane, and one TUI built on tuidom-ui (`~/repos/tuidom`)
orchestrates them all through the hubs. Decisions and stages in `tui.md`.

- State: closed (2026-12-09)
- Needs: `hub`
- Optional: `app` (the protocol settled by a first client)
- Exit: the user works through the TUI alone for a day, with no session attached directly.
- Done: the TUI orchestrating every session through the hubs on tuidom 1331f6e; the user works through it. Called
  done by the user 12-09; changes from use go to `polish`, tuidom's gaps to
  `~/repos/tuidom/briefs/claude-tui-gaps.md`.

## `notify`: notifications to the phone (was 3)

`claude-notify`: Claude Code sessions notify the user's Android phone through a self-hosted ntfy on jupiter,
and ask questions there whose answers come back into the session without blocking it. Stages in `notify.md`.

- State: closed 2026-11-30
- Needs: `setup`
- Optional: none
- Exit: from mars, a session asks a question, keeps working, and acts on the answer tapped on the phone, with
  everything installed through nix.
- Done: ntfy on jupiter over the tailnet, the hooks and the MCP tools, deployed on jupiter and mars; a tapped
  answer reaches a working session after its next tool call and wakes an idle one.

## `setup`: workflow and workspace (was 0)

- State: closed 2026-11-29
- Needs: none
- Optional: none
- Exit: `nix develop -c cargo metadata` succeeds.
- Done: the lead-and-workers files from `workflow/` copied to the root (`AGENTS.md`, `STATUS.md`, `plans/`,
  `briefs/`, `.claude/agents/`, `/reflect`); a Rust dev shell in `flake.nix` with the toolchain pinned by
  `rust-toolchain.toml`; an empty workspace in `Cargo.toml` taking members from `crates/*`.

## `patch`: a patched Claude Code

Claude Code built by nix from the official binary with small patches of our own, checked at build time so an
update can't silently drop one. First patch: a worker's "waiting on its own background work" notice no longer
starts a lead turn. Stages in `patch.md`.

- State: closed 2026-12-08
- Needs: none
- Optional: none
- Exit: the user's sessions run the patched Claude Code from nix, and a worker that ends its turn on its own
  background work doesn't start a lead turn; its final notice still does.
- Done: `.#claude-code-patched` (2.1.332) with count-checked same-length patches that drop the patched modules'
  bytecode, installed through `~/repos/nix`. In the lead, a subagent waiting on its own `sleep` gave one turn
  instead of two. Upkeep after an update: `nix/claude-code-patches/README.md`.

## `locks`: one lock for the whole machine

Timing runs and stress tests get the machine to themselves, and shared things such as the test phone and Postgres
are used by one session at a time across repos, through `workflow-lock`. Stages in `locks.md`.

- State: active
- Needs: `global`
- Optional: none
- Exit: a tandem timing series runs while other repos have builds to do, with no build beside any of its runs, and
  a stopped stress test leaves no process behind.

## `land`: the same landing steps in every repo

One `workflow-land` command that rebases, checks, fast-forwards and cleans up in every repo, with each repo's
`scripts/check` and `scripts/up` behind it. Stages in `land.md`.

- State: active
- Needs: `locks` (stage 1; `postgres` from its stage 3 before ky-legal)
- Optional: none
- Exit: every active repo lands through `workflow-land`, and leads no longer write their own rebase and merge
  commands.

## `parity`: the app and the TUI at parity

What one client shows or does, the other does too, unless it is phone- or terminal-specific: from a survey of
50 gaps (`briefs/parity.md`), most of them the TUI not drawing data it already gets. Stages in `parity.md`.

- State: closed (12-13)
- Needs: `tui`, `app`
- Optional: none
- Exit: every gap in `briefs/parity.md` is closed or listed as by design, parked or moved, and the user calls it
  done after using the TUI.
- Done: all 7 stages landed (cb4371d): in the TUI the status words, board, agents, transcript, queue, start, git,
  usage chart and images (inline or a chip, attach by path or Ctrl-V); in the app project headings, folded runs,
  reconnect, forecast. Two items by design, answers lost on restart and app entries in `docs/code.md` left open.
  The user called it good for now on 12-13 without a full day's use.

## `lockview`: the machine's work queue in the app and the TUI

See from the phone or the TUI what `workflow-lock` is doing on each machine: who holds the machine (a build, a
quiet timing run, a load run) and each resource (the test phone, ...), since when and for which repo, session and
command, and who waits behind them; and the `workflow-land` runs in progress. The lock already writes a
record per holder (`$XDG_RUNTIME_DIR/workflow-locks/<lock>.<pid>.holder`: pid, repo, session, start, options,
command; the gate's holder is the next in line), read by `workflow-checkin` since 0c3c2c7; the rest of the waiters
and the `workflow-land` runs have none yet. The hub reads these and sends them to both clients. Stages in `lockview.md`.

- State: active (12-14)
- Needs: `locks`
- Optional: `parity` (built once in both clients rather than twice)
- Exit: with builds and a `--need` run queued on a machine, both clients show the holder and the waiters within a
  few seconds of each change, and the user finds it useful in a day's work.

## `redesign`: one integrated TUI

After parity, the TUI's style and structure reworked so it feels like one tool, not separate screens: starting a
session, the notices, the review queue and similar flows open as modals or panes over the board and session
instead of full screens, with a consistent look throughout. Starts with a design study the user looks at before
anything is built.

- State: closed (2026-12-22)
- Needs: `parity`
- Optional: `lockview` (its view is designed into the new layout rather than retrofitted)
- Exit: the user has worked through the reworked TUI for a day and calls it done.
- Done: the TUI's colours, padding and borders in `style.rs`, flows as modals and panes over the board, one
  frame for the full views, 21 views rendered and checked in `tests/look.rs`. The user used it and called it done (12-22).

## `orchestrator`: one session that gives the repos' leads their worker slots

During a big spend (the Holiday reset burn, Dec 24-25) many repos have a lead running workers at once. A tool
counts worker slots across the machine, and one session sends freed slots to the repo with the highest priority
in a table the user agreed beforehand, starts a lead in a repo with ready work and none running, and closes one
with nothing left. Stages in `orchestrator.md`.

- State: active (12-22)
- Needs: none
- Optional: `usage` (its `more_agents_fit` sets the cap)
- Exit: a burn runs with slots counted across at least three repos and the table's order kept, and the user
  reads what it did in the review queue and calls it useful.
  Since 12-23 also: each machine's orchestrator is a session of its own, pinned at the top of the session list in
  the app and the TUI, started from there.

## `flakes`: the tests that fail under load

The timing faults left from `timing-tests` and `parity`: the hub-restart review test, the 300-500 ms login
timeouts in the test hubs, the dropped-login race that can make a client pair again, and the two `claude-tui`
`git` paging tests that take about a minute and time out at 120 s under load (`briefs/done/timing-tests.md`).

- State: active (12-23)
- Needs: none
- Optional: none
- Exit: each fault is fixed or explained, and a week of landings has no rerun for any of them.

## `rules`: the workflow rules after the hooks

The bash hook and the other automation from the 12-15 to 12-21 reflection run in warn mode. Read what
`workflow-hook-stats` shows, then shorten the `RULES.md` rules the hooks replace. With it: the `No such file`
noise in `workflow-checkin`, and the `locks` count (then `locks` closes).

- State: draft (12-23)
- Needs: none
- Optional: none
- Exit: the rules the hooks enforce are shortened or dropped, and `locks` is closed.

## `commands`: everything the terminal does, from the app and the TUI

The user works from the clients and goes to tmux only for what they don't support (`/model`, `/goal`). The
plugin passes on only eight built-ins (`plugins/hub/hooks/register.ts:53`). Every built-in of the installed
Claude Code is sorted into: runs as is, needs an argument, or needs a client screen (a model or effort picker);
the "Switch model?" confirm is answered, a switch doesn't write the shared `settings.json` default, and the
clients show the current model. Named for any backend, so `aihub` reuses it (`briefs/aihub-survey.md` 4).

- State: active (12-23)
- Needs: none
- Optional: none
- Exit: the user goes a week without opening a session's tmux window for a missing command.

## `aihub`: Codex and little-coder sessions in the hub

The hub, app and TUI drive OpenAI Codex (`codex app-server`) and little-coder (pi's `--mode rpc` or an
extension) as well as Claude Code. Decided (user, 12-23): headless, the terminal only as a fallback, as long as
everything needed is supported. The plugin protocol is close to agent-neutral; launching, dialog answers,
history and spend are Claude-only (`briefs/aihub-survey.md`). The rename to `ai-hub` (514 lines in 131 files;
the app id, state paths, keystore and nix options break a deployed install) is a stage of its own, last.

- State: active (12-23)
- Needs: none
- Optional: `commands` (landed 12-23)
- Exit: the user runs a Codex and a little-coder session from the app for a day's work.

## `notes`: the working notes out of the code repos

Every repo's working notes (`STATUS.md`, `plans/`, `briefs/` and the like) move to one private notes repo,
with work repos in a folder of their own and images outside git; the workflow loads in every repo without
`/install-workflow` (a global import and session and subagent hooks); then this repo's public history is
rewritten. Decided (user, 12-23): one notes repo; work repos under their own folder; images outside git; the
author e-mail, username and hostnames are public on purpose and stay. Still to scrub: LAN and Tailscale
addresses, the test phone's serial, work project names, the screenshots. Survey: `briefs/notes-survey.md`.

- State: active (12-23)
- Needs: none
- Optional: `orchestrator` (its data directory can live in the notes repo)
- Exit: every repo runs from the notes repo with nothing installed in it, and this repo's public history has
  no notes or private details.

## Later: to look into

Ideas raised but not yet milestones. Each becomes one when it is taken up.

- **The "waiting on its own background work" notice** (raised 12-06). When a worker ends its turn with a run in
  the background, the lead is woken with "Agent … is waiting on its own background work". `LEAD.md` says to end
  the turn without a word, but on 12-06 the lead wrote a paragraph repeating what it had said a minute before,
  and each such wake reads the lead's whole context (about 154k tokens then). To look at: a rule of its own in
  `LEAD.md` quoting the notice's exact text, not the tail of another bullet; whether a hook or setting can drop
  or delay the notice; and the agent behind it, which had run 1h 12m, past the 45 minutes at which a worker
  says `Waiting:` to the lead. No setting or hook drops the notice (12-07); taken up by `patch`.
