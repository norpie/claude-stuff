# Brief: what a session still has running, its cron jobs, and agents' real compaction point

Role: worker. Branch: `worktree-session-running` from `main`. `polish` items 32, 34 and 35. Files it may touch:
`plugins/hub/`, `crates/claude-hub/`, `crates/claude-transcript/`, `crates/claude-tui/`, then
`crates/claude-app/` (see the order below), their tests, this brief.

**Order.** Another worker (`briefs/polish-app-tablet.md`) is in `crates/claude-app/ui/`, `usage_text.rs` and
`watch.rs`'s percent texts. Do the mod, hub and TUI first. Before the app part, message the lead (`main`), who says
when that branch has landed; rebase onto `main` then.

## The symptom

- **32. Agents' context bars have the wrong maximum.** `briefs/session-running/context-tablet.jpg`: an Opus worker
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

## Findings
