# Brief: the orchestrator's pinned row in the app and the TUI (`orchestrator` stage 7)

Role: worker. Branch: `worktree-orchestrator-row` from `main`. Files it may touch: `crates/claude-app/`,
`crates/claude-tui/`, `crates/claude-transcript/` only if a shared client helper belongs there, this
brief. Not `crates/claude-hub/` or `crates/hub-protocol/` (stage 6, landed); if the protocol is missing something,
message the lead before working around it.

## Where it stands

Built, reviewed and run live in the TUI and on the Note20 (12-23). It waits for the user's look at the screenshots, listed
under "Live run", before stage 8 builds on it.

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

## Steps

**1. The shared helpers and the TUI.** Files: `crates/claude-transcript/src/{lib,starts,orchestrator}.rs`,
`crates/claude-tui/src/{board,side_ui,session_ui,start_ui,sessions,keys,palette}.rs`, `crates/claude-tui/src/style.rs` if a
style is missing, `crates/claude-tui/tests/` (`starts.rs`, `common/mod.rs`, or a new `orchestrator.rs`), and in
`crates/claude-app/` only what a new `StartView` field needs to compile.

- `claude-transcript/src/orchestrator.rs`: `offered(features: &[String]) -> bool` (`orchestrator` is among them);
  `running<'a>(impl Iterator<Item = &'a SessionInfo>) -> Option<&'a SessionInfo>`: marked `SessionRole::Orchestrator`,
  `connected`, `ended` empty; of several, the earliest `first_seen_ms`, then the smaller id;
  `off_the_list(info, row: Option<&str>) -> bool`: a marked session that is the row's own (`row` is its id), or has
  ended or isn't connected. A second running one is not off the list: it shows as an ordinary session, so that it
  can be seen and ended. Callers use both only for a hub that offers the feature; on any other, a marked session is
  an ordinary one.
- `Starts::sending_orchestrator(start_id, now_ms) -> ClientMsg` sends `ClientMsg::StartOrchestrator`; a resend after a
  reconnect sends the same message with the same id. `StartView.orchestrator: bool`; its `root` is the hub's once it
  has answered, `agent` is `orchestrator`. `failed` with `running` counts as settled.
- `Board` (TUI) keeps each hub's features (from `Welcome` and `Snapshot`). `Board::orchestrators() ->
  Vec<OrchestratorRow { hub_id, machine, connected (the hub), session: Option<SessionRow> }>`, one per hub that offers
  it, by machine then id. `rows()`, `gone()` and `ended_count()` leave out the sessions off the list.
- The side list starts with the orchestrators, above the starts and the projects: `Entry::Orchestrator { hub_id,
  row: Option<Box<SessionRow>>, tag, .. }` with key `EntryKey::Orchestrator(hub_id)`, drawn as `◆`, a space, the state's
  mark (`mark_of` when running, a spinner while starting, a muted `○` when not), a space and `Orchestrator`. The `◆` and
  the name are in `--primary`, the name bold; the machine's tag stands right-aligned as on a session.
  - Running: under it the same detail and agent lines as a session (`live_lines`); Enter or a click opens it.
  - Otherwise `Entry::OrchestratorNote { hub_id, line, text, failed }` under it, one entry per line, the text wrapped at
    words to the detail lines' room: `not running · enter starts it`; `unreachable` when the hub isn't connected; the
    latest orchestrator start's `state_text` while it is on its way (for `START_SHOWN_MS`) or has failed (for
    `FAILED_SHOWN_MS`, in the destructive colour); `running · not connected yet` for `failed` with `running` whose
    session isn't on the board. A start that is `ready` or `running` and on the board, or lost, says nothing: the row
    goes by the session alone. For this row `unknown_agent` reads `No orchestrator agent on this machine`.
  - Orchestrator starts make no `Entry::Start`. In the start screen's list their place reads `orchestrator`.
- Activating a row that isn't running (its note too) asks first: `Confirm::StartOrchestrator` in the session screen's
  dialog, title `Start the orchestrator?`, message `A session starts on <machine>.`, label `Start`, not destructive,
  working with no session open. `y` or the button sends it, `n`, Esc and an Enter in passing don't (the dialog's focus
  starts on Cancel). While one is on its way, or waits at the trust prompt, activating does nothing. With the hub not
  connected it is a toast (`Not sent`, `machine offline`), without a dialog.
- `Starter::send_orchestrator(hub)`: a fresh `tui-start-…` id, followed like the others: its session opens once ready
  and on the board. `failed` with `running`: no failure toast; the named session opens once it is on the board.
- The first selection stays the first ordinary session; without one, the first row. Opening the orchestrator from
  elsewhere selects its row. `[`/`]` and the palette's sessions include the running orchestrators, first, called
  `Orchestrator`. The empty middle counts a running orchestrator as a session; the facts line doesn't.
- Tests: `orchestrator.rs` (the pick, off the list, the `Other` role); `starts.rs` (the message, the resend, `running`
  settled); board (kept out of rows, gone and the ended count; a second running one listed; a hub without the feature
  lists a marked session as usual and has no row); entries (first of all, above starts; every state's note; two hubs by
  machine with their tags); end to end on the temp hub with an `orchestrator_dir`: the row not running, Enter then Enter
  sends nothing, Enter then `y` sends it and the session opens at its hello, its row then without the note; one that
  runs already while this client's start is answered `running`: that session opens; no row on a hub without the
  directory.

Check: the lint command and `cargo nextest run -p claude-transcript -p claude-tui -p claude-app`.

**2. The app.** Files: `crates/claude-app/src/{board,hubs,lib,starts}.rs`, `crates/claude-app/ui/{app,board,start}.js`,
`ui/style.css`, `crates/claude-app/tests/{hubs.rs,board.test.mjs}`.

- `BoardView.orchestrators: Vec<OrchestratorView { hub_id, machine, live (the hub is connected), session_id: Option }>`,
  one per hub that offers it, in the machines' order. `SessionView.orchestrator: bool` for a session off the list; those
  stay in `BoardView.sessions` (links and transcripts look there).
- `Hubs::start_orchestrator(hub_id) -> Result<String>` beside `start_session_on`, and the command `start_orchestrator`.
- `ui/board.js`: `ordinary(sessions)` (without `orchestrator`), and `orchestrator(o, board, now)` giving the row's state:
  `{ kind: "running", session }`, `{ kind: "starting" | "trust" | "waiting" | "failed", start }`, `{ kind: "offline" }` or
  `{ kind: "off" }`, by the same rules and times as step 1. The board, its count, `Ended or away` and the empty text use
  `ordinary`; orchestrator starts make no start card.
- `renderBoard` puts one card per orchestrator first in `#board`, before the empty text too: class `orch`, a filled
  `--accent-soft` panel with an `--accent` edge on the left, `◆ Orchestrator` in the accent colour, the state on the right
  as on a session, the machine and the note under it, and when running the session's name, open questions and agents. No
  other session looks like that. Light and dark.
- A tap: running opens the transcript; starting, trust and waiting open the start's progress; offline does nothing;
  off or failed opens a question inside the card (`Start the orchestrator on <machine>?`, `Start` and `Cancel`, styled as
  `c-confirm`), kept across re-renders. `Start` disables itself, calls the command and pushes `#start/<hub>/<id>` (from
  the side pane of a wide window, home first, as `new-open` does); a refusal by the command shows as text in the card.
- `start.js`: the progress of an orchestrator's start is headed `Orchestrator`, its last button says `Back`;
  `unknown_agent` reads as in step 1; `running` opens the session once it is on the board, and until then reads
  `It runs already; waiting for it to connect`, not as an error.
- Tests: `hubs.rs` against its temp hub (the row, no row without the feature, the message sent, `running` naming the
  session) and the views; `board.test.mjs` (each state, `ordinary`).

Check: the lint command, `cargo nextest run -p claude-app`, `node --test crates/claude-app/tests/*.test.mjs`.

**3. Live run and screenshots**, as "What to build" 5 says, and `workflow-land --check`.

Steps 1 and 2 go to a `coder`, as they are code to a written spec; step 3 stays with the worker, being a run.

## Findings

- **All orchestrator rows come first**, by machine, since both lists are grouped by project.
- **A second running orchestrator stays in the ordinary list.** Stage 6 leaves one way to get two (a start left at the
  trust dialog, then another). Hiding the second would leave a session running that nobody sees.
- **The TUI's first selection.** A hub names its features before its sessions, so the orchestrator's row would be picked
  first and kept. A selection made before any session is listed moves to the first one, unless the user has moved.
- **A start holds the row only while its note shows** (10 minutes on its way, 2 at the trust prompt). After that Enter
  asks again, so a start left at the trust dialog can still be followed by a second.
- `+` in the End dialog of the orchestrator offers an ordinary session in its folder when that is under the hub's roots.
  The default folder isn't. Left as it is.
### Live run

The temp hub is this branch's debug build in `/tmp/orch-row.9RXs` (`hub.sh`, `config.toml`, port 47987, `hub.pid`): its own
state, sockets, tmux server and data directory, with a wrapper that points the session's mod at it.

- **TUI (15:04 to 15:06), passed.** The row said `not running · enter starts it`. Enter asked, a second Enter cancelled and
  nothing had started. Enter then `y` showed `waiting for Claude to start` with a spinner; the session was open within 10
  s, and the count stayed at 0 sessions. `E` then `y` ended it, and the row went back to not running, with nothing under
  `Ended or away`. No prompt was sent. Captures: `orchestrator-row-shots/tui-1-running.webp`,
  `tui-2-not-running.webp` (the two other sessions are made-up hellos).

- **The Note20** (`R5CN807MWEY`, USB). Settings as found: `screen_off_timeout` 600000, `screen_brightness` 0, `zen_mode` 1,
  `accelerometer_rotation` 1, `user_rotation` 0, night mode `yes`; the app installed (05:37 today).
- **The app on the Note20 (15:08 to 15:13), passed**, against the same hub. The row said `not running · tap to start it`;
  Cancel started nothing; Start showed the progress and then the transcript (Opus 5.6). Home then showed the row `idle`,
  outside the count. A tap on it opened the session, End ended it, and the row went back to not running. Sideways, with
  another session open beside the list, a start from the row opened the transcript, and one Back returned home.
- **Found and fixed:** the question's box touched the card's lower edge (its margin collapsed out of the card).
- **For the user's look**, in `orchestrator-row-shots/`: `app-1-not-running.webp`, `app-2-question.webp`,
  `app-3-starting.webp`, `app-4-running.webp`, `app-5-running-light.webp`, `app-6-wide.webp` (four steps), and the TUI's two.
- **Afterwards:** the hub, both tmux servers and the temp directory are gone; the phone's settings read as found, its
  pairing with the temp hub and the port are removed, and this branch's APK is still installed. An older test's pairing,
  `narr`, was there before and is untouched. `~/.claude.json` gained one trust entry, `/tmp/orch-row.9RXs/data`, left there.
  No prompt was sent in any of the three sessions.
- **Not tried live:** the failure texts, a start answered `running`, and two hubs at once (tests cover the states; the
  app's texts for them were only seen in a browser with made-up data). The desktop window wasn't opened; it is the same
  page as the sideways phone.

### Notes

- **The app's empty board** says `Nothing else running.` under a running orchestrator.
- After `no_hello` the app opens the start's progress for 2 minutes before it asks again; the TUI asks at once.

- `docs/code.md` isn't in this brief's files; the new module, command and rows need lines there from the lead.
- `workflow-notes` isn't installed on this machine, so the notes are still committed in this repo.
