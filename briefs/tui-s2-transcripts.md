# Brief: `tui` stage 2, agent trees and transcripts

Role: worker. Branch: `worktree-tui-s2` from `main`. Files it may touch: `crates/claude-tui/`, `docs/code.md`
(the crate's entry), and `Cargo.toml`/`Cargo.lock` if it needs a dependency. Not `crates/claude-hub/` or
`crates/claude-app/` without asking the lead first (a shared helper moved out of `claude-app` is fine to
propose). Not `plans/` or `STATUS.md`: those are the lead's.

## The symptom

Stage 1 (`briefs/done/tui-s1-board.md`) built the board. Enter on it does nothing yet. At the end of this
stage:

- **The board's selection follows its row.** It is keyed by hub, session and agent id, so a line added above
  doesn't move it onto another row. This was seen live in stage 1.
- **Enter opens a session.** The session view shows its agent tree (the main conversation and every agent,
  with type, description, busy or idle, and ended ones marked) and the selected agent's transcript.
  - Moving in the tree switches the transcript.
  - The view stays live as the hub sends rows.
  - A key goes back to the board.
- **The transcript follows `plans/tui.md` decision 6.**
  - Prompts, replies and agent reports are shown in full, with markdown rendered (tuidom's `markdown_view`
    or similar).
  - Each tool call is one line (tool, target, ok or failed) that expands to show its input and output.
  - Thinking is hidden.
  - A question or permission check that's open shows in its place in the transcript. Answering it is stage
    3, so here it's only shown.
- **Long transcripts are virtualized.** Older history is paged in from the hub as the view scrolls up
  (`ClientMsg::History`). The view sticks to the bottom while new rows arrive, until the user scrolls up.
- **Vim keys** (`j`/`k`, `g`/`G`, Ctrl-d/Ctrl-u, Enter or Space to expand), with the keys in the `?` help and
  the palette.

## The evidence

- **The protocol:** `crates/claude-hub/src/protocol.rs`. The rows are `Row` and `Block`, including
  `Block::ToolResult`. Agents are `AgentInfo`. Live rows arrive as `Event`s on the stream the board already
  reads. `ClientMsg::History` is answered by `ServerMsg::History(HistoryPage)`. Questions are
  `OpenQuestion` and `Question`.
- **How the app does it:** `crates/claude-app/src/transcript.rs` folds rows and history into a view, and
  `crates/claude-app/ui/transcript.js` and `agents.js` draw it. Follow its rules for tool lines, merging
  tool results into their call, and agent reports. Read the tool-line format from it rather than inventing
  a new one.
- **`claude-hub watch`:** `crates/claude-hub/src/watch.rs` prints rows and history as text, and can be
  checked against the TUI's view.
- **Stage 1's code:** `crates/claude-tui/src/{board,hubs,ui}.rs`. Board writes go through
  `hubs::SharedBoard`, because tuidom's `Signal::update` drops writes from other threads; see the brief's
  findings and `~/repos/tuidom/.plans/ISSUES.md`. Any state written from the hub tasks must avoid
  `update` the same way.
- **tuidom:** `~/repos/tuidom`, pinned at 5fdc7e0. Read `docs/virtualization.md`, `docs/scrolling.md`,
  `docs/routing.md` (board and session as two screens) and the `markdown_view`, `code_view` and
  `log_view` components.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- The lint and full tests from `AGENTS.md` pass, over several full runs, since stage 1's tests were flaky
  under concurrency.
- Headless tests against temp hubs cover:
  - opening a session from the board;
  - the agent tree and switching agents;
  - a live row appearing;
  - a tool line expanding;
  - thinking hidden;
  - history paged in when scrolling up past the loaded rows;
  - the board selection staying on its session when a line is added above it.
- A real run on jupiter, using the existing `tui@jupiter` pairing, opening a long multi-agent session: the
  lead's own session is long. Record how it reads and scrolls, and anything that lags, in the findings.
- A short report of anything the protocol lacks for transcripts.

## Steps

## Findings
