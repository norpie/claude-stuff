# Brief: the orchestrator's pinned row in the app and the TUI (`orchestrator` stage 7)

Role: worker. Branch: `worktree-orchestrator-row` from `main`. Files it may touch: `crates/claude-app/`,
`crates/claude-tui/`, `crates/claude-transcript/` only if a shared client helper belongs there, this
brief. Not `crates/claude-hub/` or `crates/hub-protocol/` (stage 6, landed); if the protocol is missing something,
message the lead before working around it.

## Where it stands

Not started.

## What the user wants (12-23)

"I'd like to make the orchestrator thing a permanent feature, with integration in the app. It should be a singleton
type session on each machine, and should be at the top of the session list clearly distinguished from regular
sessions." Decided with the user: it is **started from its row** (the hub never starts or restarts it on its own),
and it stays until the user ends it.

## What to build

Read first, in one turn: `briefs/done/orchestrator-hub.md` ("For the clients (stage 7)" and "Choices and limits"
under Findings: the protocol), `plans/orchestrator.md` (decision 8, stages 6-8), `docs/code.md` (the hub protocol
entry and the app and TUI sections), then the session lists: `crates/claude-app/src/board.rs` and
`crates/claude-tui/src/board.rs`, `sessions.rs`, `start_ui.rs`, `nav.rs`.

1. **The row, per hub.** At the top of the session list, for each hub whose `HubInfo.features` has `orchestrator`,
   one orchestrator row, styled clearly apart from the sessions (its own mark or colour, not just a name), and kept
   out of the ordinary list, sort and counts. With several hubs, each hub's row heads its own group if the list is
   grouped by hub, otherwise all orchestrator rows come first, labelled with their hub. A hub without the feature
   shows no row.
2. **States.** Running (the session with `role == Some(Orchestrator)`, connected, not ended; any others marked are
   ended ones and stay hidden): the row opens the session like any other and shows what a session row shows
   (busy, waiting on a question). Not running: the row says so and starting from it sends
   `ClientMsg::StartOrchestrator` with a fresh `start_id`, shows the start's progress as the usual start view does,
   and opens the session once it is ready. `failed` with `running`: open `session_id`. Other failures
   (`unknown_agent`, `off`, ...) show as a plain message on the row.
3. **Both clients.** The app (Android and desktop) and the TUI. The TUI's keys follow its list: the row is selectable
   like a session; starting needs a deliberate key or a confirm, so a stray Enter doesn't start an Opus session.
   Same in the app: a tap on a not-running row asks before starting.
4. **Tests** in each crate's style: the row's placement and states from fixture sessions, no row for a hub without
   the feature, the start message sent, `running` opening the named session.
5. **Live.** A temp hub built from `main` (its own config, port, socket, tmux socket and a temp `orchestrator_dir`;
   never the user's hub or tmux), the TUI against it: the row not running, a start, the row running, then end it.
   The app on the Note20 (`workflow-lock --need note20`) against the same temp hub: screenshots of both states into
   `briefs/orchestrator-row-shots/` and named in Findings, for the user's look. Keep the orchestrator's prompt to nothing
   or one short line. Remove what you made, and check the trust entry the live run adds to `~/.claude.json` is
   for the temp folder only (leave it; say so).

The user looks at the row before stage 8 builds on it, so the screenshots are part of the deliverable. Commit, run
`workflow-land --check`, then report.

## Findings
