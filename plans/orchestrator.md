# Plan: `orchestrator`, one session that gives the repos' leads their worker slots (2026-12-22)

PLAN.md's `orchestrator`: during a big spend (the Holiday reset burn, Dec 24-25) and after it, many repos have
a lead running workers at once. One session holds the machine-wide count of worker slots, gives freed slots to
the repo with the highest priority, and starts a lead in a repo that has ready work and none running.

## Where it starts

- Each lead decides its own worker count (`LEAD.md`, "How many agents"), from the daemon's `usage_now` advice
  and what it can see. Nothing counts workers across repos. `workflow-lock` serialises builds, tests and shared
  devices machine-wide, but not how many agents run.
- 12-22: the survey of 13 repos for the reset burn (`/tmp/reset-plan/{A,B,C}.md`) found about 8-10 workers of
  ready, mostly-coding work and, behind your decisions, three milestones to plan (coexist `build`, image-editor
  `power`, seer `ux`). The review queue has one item per repo (`reset-<repo>`).
- `usage_now`'s advice gives `more_agents_fit` at the weekly pace (0.24% of the week an hour per agent before
  the promo's half rate counted) and the active agents on this machine.
- `SendMessage` reaches other local sessions by name (`ListAgents`). The hub starts sessions.

## Decisions

1. **Priority between repos (user, 12-22):** a table the user agrees with the orchestrator beforehand. The
   orchestrator holds it and doesn't change it on its own; if it thinks the table is wrong it asks.
2. **Lead lifetime (user, 12-22):** a lead stays while its repo has queued work or running workers. When both
   are gone it releases its slots and the orchestrator closes it. Milestones that overlap in one repo keep one
   lead, which owns all that repo's workers. A restarted lead starts from `STATUS.md`.
3. **Where it lives (user, 12-22):** this repo, in `workflow/`.
4. **The split.** Counting slots and enforcing a cap are mechanical: a tool, not a model. The orchestrator
   session does only what needs judgment: starting and closing leads, sending freed slots by the priority
   table, posting to the review queue. Hooks and tools start in warn mode, as the bash hook did.
5. **Default until decided: who sets the per-repo cap.** The cap is the daemon's `more_agents_fit`, less load
   and disk, split by the priority table.
6. **The ready signal is each repo's `STATUS.md` (user, 12-23).** Every repo has its milestones planned ahead,
   and one `reader` over its `STATUS.md` finds them. No per-repo ready file.
7. **Its own data directory (user, 12-23).** The orchestrator keeps its state in a directory of its own: the
   priority table, and a surface-level note per project (path, what it is, its milestones and when they were
   last read). Default until decided: `~/.claude/orchestrator/`, outside git.
8. **A session of its own per machine (user, 12-23).** Started from its pinned row in the app or TUI, not kept up by
   the hub; it runs in its data directory, so it is in no repo.

## Stages

1. **`workflow-slots`** (done, 763a2e5). A machine-wide semaphore beside `workflow-lock`: `take N`, `release [N]`,
   `status`, with holders recorded per repo and session, dead holders dropped, the cap from a settings file
   with the daemon's advice as an optional input. Warn mode first: a lead that skips it isn't blocked.
   `workflow-checkin` prints the slots a lead holds. Brief: `briefs/done/slots.md`.
2. **The data directory and the table** (done, 8e93ba2). The orchestrator's directory (decision 7) with the priority table and
   one note per project, refreshed by a `reader` over each repo's `STATUS.md` (decision 6). Running workers
   come from `workflow-slots status`.
3. **The orchestrator's rules and agent** (done, 8e93ba2). `workflow/ORCHESTRATOR.md` (short) and an agent definition. Run by
   hand for the reset burn: the user and the lead of this repo fix the table and the lead acts as the
   orchestrator with `workflow-slots`.
4. **The launcher** (done, ac064ef). Start a lead in a repo unattended. Surveyed (`briefs/orchestrator-launcher.md`): no door for it
   today; the smallest version is a `workflow-lead start` script over tmux, with no hub change. Building, on the
   user's default choices (`briefs/orchestrator-lead.md`).
5. **After the burn.** Read what the slot table and the warnings showed, decide which rules in `LEAD.md` ("How
   many agents") it replaces, and shorten them.
6. **The machine's orchestrator session in the hub** (done, dac9fe5; user, 12-23: a permanent feature). One orchestrator session
   per hub (machine), run in `~/.claude/orchestrator/` (its data directory) with `--agent orchestrator`. Started
   from a client, not by the hub on its own; it stays until ended. The hub refuses a second while one runs, marks
   it in the session list (`SessionInfo`), and starts it outside the usual roots. Brief: `briefs/done/orchestrator-hub.md`.
7. **The pinned row in the app and the TUI** (done, 6367566). Each hub's orchestrator at the top of the session list, styled
   apart from the other sessions; with none running, the row says so and starts one. Checked on the Note20.
   Look point: the user looks at the row before stage 8 builds on it. Brief: `briefs/done/orchestrator-row.md`.
8. **A long-lived orchestrator** (done, fe9180c). `ORCHESTRATOR.md` and its agent for a session started from the row: what it
   does when started (the table, `workflow-projects`, what is ready), its check-in timer only while leads it
   started run, and its reports in the review queue.

## Left open

## Log

- 2026-12-22 14:05 Milestone started on the user's go. Stage 1 briefed (`briefs/done/slots.md`).
- 2026-12-22 14:17 Landed (763a2e5). Open: `--wait` favours a holder that releases and retakes; reading the cap from the daemon needs a `claude-usage advice --json`.
- 2026-12-22 14:12 Stage 1 built on `worktree-slots`: `workflow-slots` (take/release/status, dead holders by
  owner pid and start ticks, cap 8 by default, warn log) and checkin's two `slots:` lines; tested in the
  package build and used for real by two shells. `--wait` isn't fair to a waiter (`briefs/done/slots.md`).
- 2026-12-22 14:17 Landed (763a2e5). Open: `--wait` favours a holder that releases and retakes; reading the cap from the daemon needs a `claude-usage advice --json`.
- 2026-12-23 03:11 Stage 2 changed on the user's word: the ready signal is each repo's `STATUS.md`, and the
  table and project notes live in the orchestrator's own data directory. Stages 3-5 agreed as written.
- 2026-12-23 03:41 Stages 2 and 3 built on `worktree-orchestrator-table`: the data directory (23 notes, a draft table for
  the user to agree), `workflow-projects` (which notes are out of date), `workflow/ORCHESTRATOR.md` and the agent
  (`briefs/orchestrator-table.md`). Not yet run as a live session.
- 2026-12-23 04:18 Stages 2 and 3 landed (8e93ba2). Open: `more_agents_fit` is given only on spend; the table waits for the user's agreement (review item `orchestrator-table`).
- 2026-12-23 05:34 Stage 4 surveyed (c133aa8): the hub has no start route for a local session; a tmux script is the smallest launcher. Four choices for the user before it is built.
- 2026-12-23 14:14 The user took the defaults: the table as drafted (now `AGREED`), and for stage 4 a tmux script, bypassed permissions, the table as the go only for approved work, the user closes leads. Stage 4 started (`briefs/orchestrator-lead.md`).
- 2026-12-23 14:24 The user made the orchestrator a permanent feature: one session per machine, pinned at the top of the session list in the app and TUI, started from its row, run in its data directory. Stages 6-8 added; stage 6 started (`briefs/orchestrator-hub.md`).
- 2026-12-23 14:26 Stage 4 landed (ac064ef): `workflow-lead start <repo> --slots N [--dry-run]`, refusing on a draft table, no free slot, a session in the repo, a launch in the last 30 min or an untrusted folder; one live start in a scratch repo. Open: only a fake `claude` tried on the default tmux server; two first starts at once can fail one; `land-test.sh` failed once on a late "Killed sleep" line (`briefs/done/orchestrator-lead.md`).
- 2026-12-23 14:50 Stage 6 landed (dac9fe5): `ClientMsg::StartOrchestrator`, `SessionInfo.role`, hub feature `orchestrator`; the hub starts it in `orchestrator_dir`, refuses a second with `running`, knows it by folder and agent across restarts. Live on a temp hub: ready in 4 s, a second refused, refused after a restart. Open: a start left at the trust dialog (`auto_trust = false`) isn't counted, so a second could start. Stage 7 started (`briefs/orchestrator-row.md`).
- 2026-12-23 15:16 Stage 7 landed (6367566): each hub's orchestrator as a `◆` row in the accent colour at the top of the board in the app and the TUI, out of the list and counts; not running, Enter or a tap asks before starting. Live against a temp hub in the TUI and on the Note20 (upright and wide); screenshots in `briefs/done/orchestrator-row-shots/`. Open: failure messages, a `running` answer and two hubs untried live; the desktop window not opened. Look point: stage 8 waits for the user's look (review item `orchestrator-row`).
- 2026-12-23 15:20 The user approved the row's look (review item `orchestrator-row`). Stage 8 done (fe9180c): `ORCHESTRATOR.md` and the agent now describe a session per machine started from its row and run in its data directory; at its start it reports what each ranked project has ready and acts only on what the table allows; the same steps after a compaction or resume; a 15-minute timer only while leads it started run; reports in the queue under `orch-` keys. Not tried as a live session yet: that needs the deployed hub.
