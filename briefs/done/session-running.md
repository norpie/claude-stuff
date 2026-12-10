# Brief: what a session still has running, its cron jobs, and agents' real compaction point

Role: worker. Branch: `worktree-session-running` from `main`. `polish` items 32, 34 and 35. Files it may touch:
`plugins/hub/`, `crates/claude-hub/`, `crates/claude-transcript/`, `crates/claude-tui/`, then
`crates/claude-app/` (see the order below), their tests, this brief.

**Order.** Another worker (`briefs/polish-app-tablet.md`) is in `crates/claude-app/ui/`, `usage_text.rs` and
`watch.rs`'s percent texts. Do the mod, hub and TUI first. Before the app part, message the lead (`main`), who says
when that branch has landed; rebase onto `main` then.

## The symptom

- **32. Agents' context bars have the wrong maximum.** `briefs/done/session-running/context-tablet.jpg`: an Opus worker
  at `303k / 217k`, a Sonnet coder at `78.8k / 317k`.
- **34. The session screen doesn't say whether the lead still has something running.** A lead that has ended its
  turn reads `idle`, though it may be waiting on a background command, a monitor or agents. The user wants to see
  that, and what it is, in the session window itself.
- **35. Cron jobs can't be seen.** The user wants a view of the ones set in a session.

## The evidence

- 32: 217k is 250k less the 33k buffer, and 250k is `modelSettings.claude-opus-5-5.autoCompactWindow` in
  `claude-config/settings.json`, which is meant for leads. Our agent definitions set `autoCompactWindow: 350000`, and the
  worker went well past 217k without compacting. `agentCompactAt` in `plugins/hub/hooks/register.ts` takes the smaller
  of the two, and the comment on `frontmatterWindow` says a definition only lowers the window. Check in Claude
  Code's own code (2.1.332, patched; `nix/claude-code-patched.nix` has where it is) which one it uses, and for an
  agent with no definition of its own.
- 34 and 35: the mod API's types
  (`/tmp/claude-1000/bundled-skills/2.1.332/*/plugin-authoring/types/claude-code.d.ts`) give the Stop hook's input
  `background_tasks` (`BackgroundTaskSummary`: id, type, status, description, command, agent type) and `session_crons`
  (`SessionCronSummary`: schedule, recurring, prompt), around lines 1172, 15469 and 17184. Those are as of a turn's
  end: a task that ends, or a cron made or deleted mid-turn, has to be followed some other way (the
  `CronCreate`/`CronDelete`/`CronList` and `TaskStop` tool calls, task notices, a `CronList` call from the mod).
- The session row's states and "agents working" are in `crates/claude-app/src/board.rs` and the TUI's board; `docs/code.md`
  has the map.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- 32: the bar's maximum is where the agent really compacts, for our agent types, a built-in one and one with no
  window set, checked against Claude Code's code and one real agent in a test session. Another worker fixes the same
  rule in `plugins/self-compact/` (`briefs/done/self-rename.md`): send the rule you find to the lead, so both match.
- 34: the session screen shows what is running for the lead while it is idle: each task's kind, its description
  or command, and since when, and nothing when there is nothing. The state word tells an idle lead with work
  running from one that is really idle. An entry goes when its task ends, without waiting for the next turn.
  Agents already have rows of their own; don't list them twice. States show by look, without explanatory sentences
  (`plans/polish.md` decision 2).
- 35: from the session screen, its cron jobs: the schedule in words and as a time (next run, local), once or
  repeating, and the prompt. Read only. Correct after one is created, deleted, or fires once.
- Both in the app and the TUI. Protocol additions are optional, so older hubs, mods and clients keep working. Sessions
  that ended or lost their mod don't keep stale entries.
- Checked with a real Claude Code session against a temporary hub (never the user's hubs, sessions or tmux), the TUI
  in a terminal of your own, and the app on the Note20 through `flock /tmp/note20.lock`, with screenshots beside this brief.
  Never use the S24 or the tablet. Lint and full tests from `AGENTS.md` pass.

## Steps

Names on the wire, used by every step. All optional, so an older peer reads and writes as before:

- `ModEvent::Tasks { tasks: Vec<BackgroundTask> }` and `ModEvent::Crons { crons: Vec<CronJob> }`, each the whole
  list, replacing the last one (a hub from before them takes an unknown event and ignores it).
- `BackgroundTask { id, kind, description, command: Option, started_ms: Option }`; `kind` as Claude Code names it
  (`shell`, `monitor`, `workflow`, `MCP task`, `cloud session`).
- `CronJob { id, cron, human, prompt, recurring, next_ms: Option }`; `human` is Claude Code's `humanSchedule`, the cron
  expression again where it has no words for it.
- `SessionInfo.tasks` and `SessionInfo.crons`, left out when empty.

1. **The mod** (`plugins/hub/`). Version 0.13.0.
   - Item 32: the rule under Findings, as `plugins/self-compact` has it since 4e64581: settings windows read once and
     kept in `$.state`, read again when the lead's window changes with its model unchanged, definitions up the parent
     chain, a fork its parent's.
   - Tasks: added at a tool call's result (`backgroundTaskId` of `Bash`, `taskId` of `Monitor`; `started_ms` is the
     call's start), the list set right by `classic.Stop`'s `background_tasks`, an entry dropped by a
     `<task-notification>` with a `<status>` (queued at once when a task ends, also while idle) and by `TaskStop`.
     Left out: subagents and teammates (they have rows), Claude Code's own (`dream`, `auto-mode scan`, `memory
     save`), and tasks an agent started. Kept in `$.state`, so a hot reload keeps them.
   - Crons: `$.tool.call({ tool: 'CronList' })` (allowed without a rule, adds no transcript row) after a cron tool
     call, at the main turn's start and end, and every 10 s while there are any.
   - Both sent when they change and again after each hello.
   - Check: a real session against a temp hub; `claude-hub watch` shows the lists change.
2. **Hub and shared crate** (`crates/claude-hub/src/{protocol,state,watch}.rs`, `crates/claude-transcript/src/`, tests).
   - The types above. The hub keeps the last lists per session and puts them in `SessionInfo` only while the session is
     connected and not ended: cleared from the info at the disconnect, back when the mod is heard again, dropped for
     good at the end. A changed list is one `SessionUpdated`; the same list again is none.
   - `watch`: a session's line gets `tasks N` and `crons N`, and a changed list prints its entries.
   - `claude-transcript`: `running.rs` with the words both clients use: `cron_words(&CronJob)` (the `human` text, or
     words for a fixed time, weekdays and month days where `human` is the bare expression, else the expression).
   - Check: unit tests for each rule above, an old mod's and an old hub's JSON still parse, lint and full tests.
3. **The TUI** (`crates/claude-tui/src/`, tests).
   - `State::Tasks`, word `tasks running`: connected, no question, no turn, no agent busy, tasks there. The list
     marks it as it marks `Agents`, and sorts it with the running ones.
   - The right column, for the main conversation and its agents alike, gets `Running` and `Scheduled` under `Plan`,
     absent when empty. A task: its description, then `shell · since 01:28` muted, then the command muted when it
     says something else. A cron: its prompt, then `every 2 minutes` or `once`, then `next 01:33` (with the day when it
     isn't today). Five entries each, then `+N more`.
   - Check: unit and screen tests, then the TUI in a terminal of its own against the temp hub.
4. **The app, what is free now** (`crates/claude-app/src/`, its tests, new files `ui/running.js`, `ui/running.css`,
   `tests/running.test.mjs`). `polish-app-tablet` hasn't landed (the lead, 01:57), so no existing UI file is touched.
   - `SessionView` gets `tasks` (`BackgroundTask` as it is) and `crons` (`CronView { id, words, prompt, recurring,
     next_ms }`, `words` from `cron_words`). Both are empty unless the hub is reachable and the session connected and not
     ended. `running`, which orders the board, counts tasks but not cron jobs, as the TUI does.
   - `ui/running.js`, a `Running` object built with the page's `h`, `clock` and `since`:
     - `state(s)`: for a live, connected session whose own turn is idle, `["agents", "agents working"]` when an agent is
       busy, else `["tasks", "tasks running"]` when there are tasks, else null. The app says `idle` for both today.
     - `strip(s)`: one line for the session's header: the newest task's description, `+N` for the others, and a clock
       icon with the number of cron jobs. Null when there is nothing.
     - `groups(s)`: the cards `Running` and `Scheduled`, only those with entries, each entry as in the TUI. All of them,
       since the screen scrolls. Long text is cut to a line and opens on a tap.
   - `ui/running.css`: their look, from the page's own variables, light and dark.
   - Check: Rust and Node tests, lint, full tests.
5. **The app, the wiring**, after the lead says the tablet branch has landed and a rebase.
   - `ui/index.html`: the stylesheet, and the script before `agents.js`.
   - `ui/app.js`: `sessionState` asks `Running.state` before it says `idle`; the strip goes inside the header's agents
     button, which opens the agents screen; `withoutFigures` leaves out `crons`, which the home screen doesn't show.
   - `ui/agents.js`: `Running.groups(s)` between the lead's row and the tree, and the same in its test's stubs.
   - `ui/style.css`: `.state.agents` and `.state.tasks` beside `.state.busy`, if `running.css` can't hold them.
   - `ui/transcript.js`, `ui/usage.js` and `MainActivity.kt`: nothing.
   - Check: its tests, then the Note20 through its lock against the test hub, with screenshots: tasks and cron jobs in the
     header and on the agents screen, an entry leaving as its task ends, a one-shot firing, the session's end.

Who builds: step 1 the worker, since it rests on probing Claude Code live; steps 2 to 4 a `coder`, being three steps of
code to a spec. Step 5 the worker, since it is a few lines and then the device.

## Findings

### Item 32: which window an agent compacts at (01:30, from the code; the live check is below)

Claude Code 2.1.332's code (the JS source in the binary, minified names `XS`, `aos`, `K$n`, `QG`):

- An agent's window is the least of: the model's context window, the session's configured window for the agent's
  model, its definition's `autoCompactWindow`, and the definitions' windows of every agent above it. So a
  definition does only lower it (the mod API's types say so too), and a nested agent inherits its parent's.
- The configured window is `CLAUDE_CODE_AUTO_COMPACT_WINDOW`, else `modelSettings.<model>.autoCompactWindow`, else
  the top-level `autoCompactWindow`, else the model's default.
- These settings are read when the session starts, and again only when `/autocompact` runs in it. The mod read them
  live, which is the fault: settings.json went from 500k to 250k for opus at 18:01 on 12-09 (edb26ae), and the
  screenshot's session is older. Its lead compacts at 467k, and its opus worker at min(500k, 350k) - 33k = 317k.
- It compacts at the window less 20k for the answer and 13k of buffer.
- A `fork` has its parent's window; a built-in agent or one with no window set has no definition term.

In a session started since the edit, an opus agent of ours does compact at 217k: its definition's 350000 can't raise
the 250000.

### Items 34 and 35: what the mod can see (probe, 01:28 to 01:33)

A probe plugin in a Sonnet session of its own (`--setting-sources project`, a private tmux server), logging hooks:

- `classic.Stop` reaches a plugin with the whole hook input. Its `background_tasks` has the agents' own shells too, with
  nothing that tells whose they are; `tool.call` does (`agentId` on the call).
- A task's end queues a `<task-notification>` with `<status>` at once (`session.append`, door `queue`), also when the
  user stops it in the tasks panel while the session is idle, which starts no turn. A monitor's events come the same
  way without a `<status>`.
- `$.tool.call({ tool: 'CronList' })` works while idle, writes nothing to the transcript, and was allowed with no rule
  for it. It gives `humanSchedule` ("Every 2 minutes", or the expression for a pinned date) and `nextFireAt`, the
  scheduler's offset included. A fired one-shot is gone from it at once.

#### Checked with real agents (01:33)

A Haiku session of its own with `autoCompactWindow` 150000 in its project settings (the lead's point: 117000), agents
reading 17k-token files one at a time until they compacted by themselves (`compact_boundary`'s `preTokens`; the request
before it had stayed under the point):

| Agent | Window expected | Point | Last request without, then with compaction |
| --- | --- | --- | --- |
| `small`, definition 100000 | 100k | 67k | 61.8k, 74.5k |
| `big`, definition 300000 | 150k | 117k | 113.9k, 126.6k |
| `general-purpose`, no definition window | 150k | 117k | 114.4k, 127.1k |
| `general-purpose` under `small` | 100k | 67k | 62.2k, 75.1k |

A Sonnet session started with 350000 in the same file still had `rawMaxTokens` 350000 after the file was changed to
150000, so the settings' window is the start's. (`autoCompactEnabled` in the file did apply live.)

### The mod, checked in a session against a stub hub (01:35 to 01:40)

- A background shell, a monitor and two cron jobs were sent as each tool call returned, and the shell and the monitor
  went as each ended, the session idle. A shell started by an agent was not listed. The one-shot cron was gone within
  a second of firing.
- Stopping a shell in the tasks panel while idle dropped it at once.
- A hot reload keeps the tasks with their start times. The first version sent an empty list: `session.start` does fire
  on a reload, and it marked the list as known before the saved one was read.
- `/clear` leaves tasks and crons running, and the new session id gets both lists.
- Agents: `big` (definition 300000) at 117000, `small` (100000) at 67000, the `general-purpose` agent under it at 67000.
- Not checked live: the settings being read again after `/autocompact`. The test settings' own window overrode it.

**`/autocompact` writes to the user settings.** `/autocompact 130000` in the test session (01:39:55) saved
`modelSettings.claude-sonnet-5-5.autoCompactWindow` in the user's `settings.json`; the lead put the file back. So the
hub's mod must never run it on its own. `--setting-sources project` limits what a session reads, not where it writes.

Rules for tests since then (the lead, 01:41): every test session has its own `CLAUDE_CONFIG_DIR` under `/tmp`, and
nothing here writes to `~/.claude/settings.json` or `claude-config/`, not even to restore it. A session with its own
config directory has no login, so live checks wait for the lead's answer on that. The user's credentials are not copied.

Left in the user's config by the sessions before that, reported to the lead and not removed: a `/tmp/srun/proj` entry in
`~/.claude.json`, test prompts in `history.jsonl`, transcripts in `~/.claude/projects/-tmp-srun-proj`.

### The rig without a login (01:42)

`/tmp/srun/api/`: the self-rename worker's scripted Messages API stub on port 48131, with a `HOME`, `CLAUDE_CONFIG_DIR` and
runtime directory of its own (`launch.sh` starts a session, `p.sh` sends a prompt, `prompts.py` writes the scripts). The
user's `settings.json` had the same checksum after the runs below.

- `/autocompact 200000` in an Opus session that started at 250000: the main loop and our Opus agent went from 217000 to
  167000 at the next reading, a Haiku agent stayed at 317000. Claude Code's debug log has `effectiveWindow` 180000 and
  330000 for them, which is the same 167000 and 317000.
- Shells, a monitor, both kinds of cron job and an agent's own shell behaved as in the runs with a real model.

### The mod with the real hub (step 2's `claude-hub`, 01:45 to 01:50)

The hub had a `HOME`, state, config and port of its own (`/tmp/srun/api/hub.sh`), with `claude-hub watch` reading it.

- A hub started in the middle of a session got its tasks and crons with the hello, and so did a restarted one.
- `kill -9` on a session: its entries left the info at the disconnect, about 45 s later.
- `/exit` with work running in the background: the hub never got the `end`, with main's mod (0.12.0) too, so the session
  stayed connected until the disconnect. The process was gone before the mod's flush timer ran. The mod now sends what
  it has queued inside the hook, for 500 ms at most, and the entries go at the exit. With the hub down the hook still
  took 3 ms.
- Main's mod with the new hub: as before, no lists. The new mod with the installed hub: no lists, and rows, turns and
  the end as before.
- `nextFireAt` for `0 9 * * 1-5` is 09:30: Claude Code spreads repeating jobs, so the next run can differ from the
  schedule's words. A `*/2` job fired at the time given.

### The TUI in a terminal of its own (01:53 to 01:55)

The branch's TUI in a private tmux server, on the test hub, beside a session with two shells, a monitor and two cron jobs.

- The head says `tasks running` with the session idle, and the right column has `Running` and `Scheduled`.
- The short shell, the monitor and the fired one-shot left the column with nothing done in the session. The long shell
  left when it was stopped in the tasks panel, and the head went to `idle` with the repeating job still listed. At
  `/exit` both groups went and the head said `ended`.
- At 18 rows the groups give way: the head, Context, Plan and the agents stay. A terminal too narrow for the right
  column shows the groups only when that column takes the list's place.

Lint clean and 1186 tests passed on the coder's branch with steps 2 and 3 (01:53).

### Step 4, the app's free part (02:00)

b17cbdd: `SessionView.tasks` and `.crons`, and `ui/running.js` with its styles, which nothing loads yet. Lint clean, 1187
tests and 19 Node tests passed on the coder's branch. The app has had no word for a lead waiting on its agents (it said
`idle`), so `Running.state` gives `agents working` too, as the TUI does. Steps 1 to 3 are on `main` (45addd8).

### Step 5 on the Note20 (02:13 to 02:23)

The branch's app against the test hub with two real sessions on the stub: an idle lead with a long shell, a monitor and
a cron job with a long prompt, and one waiting on agents. Phone settings before: size override 1080x2316, density 420,
`accelerometer_rotation` 1, `user_rotation` 0, screen timeout 600000. Read back the same at the end; the pairing and the
port mapping are gone. The branch's app is still installed there.

- **Phone, upright** (`phone-header-and-ending.jpg`, `phone-agents-prompt-exit.jpg`): the board and header say `tasks
  running` or `agents working`. A 75 s shell left the list by itself with the agents screen open. A long command and a
  long prompt are cut to a line and open on a tap. The agents are in the tree only, with no `Running` card. When the
  lead exited with its screen open, both cards went and the word became `ended`.
- **Item 32**: on the same screen the `low` agent (definition window 150k) has its maximum at 117k, the others at 167k.
- **Phone sideways** (`phone-sideways.jpg`) and the **tablet's size both ways** (`tablet-upright.jpg`,
  `tablet-sideways.jpg`): nothing overlaps or is cut. The one-shot for 02:21 was gone from the count and the list after
  it fired.
- **The home card's forecast** in the upright side pane: `Wed 20:51` stays whole, but `runs out` is on the line above
  it, so the forecast takes two lines there. Sideways it is on one.

Two faults found there and fixed:
- The state's class `agents` was also the agent list's, which broke the board row of a session waiting on agents
  (464241e). The Node tests can't see this.
- On a sideways phone the strip squeezed the bars until the context figure ran into `PLAN` (ec406c0).

Two things about the rig: the phone's keyboard adds a space after the `?` of a typed pairing code, and `wm size` turns
auto-rotate back on, so the rotation has to be set after it. The first sideways shots at the tablet's size were upright
for that reason and were taken again.

Lint clean, 1188 tests and 33 Node tests passed on ec406c0 (02:26).

### Left open

- Not shown live: `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE`, a window Claude Code raises itself, and a definition edited after the
  session loaded it.

### For `docs/code.md` (the lead's file)

- `crates/claude-app/ui/running.js`: `Running`, with `state` (the word for an idle lead with work going), `strip` (the
  header's line) and `groups` (the `Running` and `Scheduled` cards on the agents screen); `running.css` is its look. Its
  state classes are `run-agents` and `run-tasks`, since `.agents` is the agent list's. Tests: `tests/running.test.mjs`.
- `SessionView.tasks` and `.crons` (`CronView`) in `board.rs`: empty unless the hub is reachable and the session live.
