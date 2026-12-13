# Brief: status words in the TUI (`parity` stage 1)

Role: worker. Branch: `worktree-parity-status` from `main`. Files it may touch: `crates/claude-tui/src/agents_ui.rs`,
`board.rs`, `session_ui.rs`, `ui.rs`, `side_ui.rs` (row marks and state words only), `running_ui.rs` if the
footer needs a helper from it, and `crates/claude-tui/tests/`. Another worker runs `parity` stage 4 at the same time
in `queue_ui.rs`, `start_ui.rs`, `projects_ui.rs`, `git_ui.rs`, `requests.rs`; don't touch those. If you find you
need a shared file outside your list (`sessions.rs`, `render.rs`, `claude-transcript`), message the lead first.

## Where it stands

Done (12:38): all five steps built by a coder and reviewed; workspace tests 1228/1228, lint clean. Items 1-4
of `briefs/parity.md` show in the TUI. Outside the file list: `sessions.rs` (`TreeRow.status`, approved by the
lead) and one assertion in `hubs_ui.rs`. Not checked by eye in a terminal against a live hub; the integration
tests render against a temp hub. Not drawn: the Running group still folds away under 114 cells; narrow screens
get the footer's state word and one-line strip instead.

## The symptom

The user noticed the TUI doesn't show an agent that has ended its turn but still runs commands; the app does.
`briefs/parity.md` items 1–4 have the full set, with file:line on both sides:

1. An agent with status `waiting` (turn over, shell still running) draws like a plain idle agent.
2. An idle lead with tasks or agents running: the prompt footer says `main · idle`; the Running/Scheduled column
   folds away under 114 cells; the tree's main node is muted when only tasks run.
3. No per-agent state word (working, waiting, done, failed, killed; failed and killed share red); with an agent
   open, the header shows the session's state, not the agent's.
4. Hub status: "stale" only, `HH:MM` with no date, raw errors (the app strips the rustls doc URL), "connected"
   without the address.

## What a good answer looks like

Each of the four shows in the TUI what the app shows, in the TUI's own style (the app's words are in
`crates/claude-app/ui/app.js`, `agents.js`, `running.js`; match the wording where it fits). Narrow widths keep
at least the state word for an idle lead with work running. Tests in `crates/claude-tui/tests/` (board,
session, look) cover each new state. Lint and tests pass; `workflow-land --check` before reporting. Note any
rendering you couldn't check without a live hub.

## Steps

Words used everywhere below (one helper, `agents_ui::word`, so tree, footer and header agree):
- agent: busy `working`; live with status `waiting` `waiting` (turn over, a shell still running); live otherwise
  `idle`; ended `done` (completed, as `board::failed` decides), `killed` (status `killed`), else `failed`.
- main: ended `ended`; busy `working`; waiting on the user `waiting`; else `ui::state_word` of the head's state
  (`agents working`, `tasks running`, `idle`, `stale`, `away`).

1. **Tree state words and the waiting agent.** Files: `crates/claude-tui/src/sessions.rs` (only: `TreeRow.status:
   String`, the agent's `AgentInfo.status`, empty for main, set in `tree` and `walk`), `agents_ui.rs`,
   `session_ui.rs` (`agent_nodes` call only). `nodes(rows, main: State, width)` takes the head's `board::State`
   instead of `waiting: bool` (the caller passes `head.state`, `Idle` when there is none). Each node gets its
   word as `TreeNode::detail` (main too); `cut_labels` leaves room for `2 + width(detail)` cells. Marks: a
   waiting agent gets `◐` in `Accent` (other live idle agents keep their muted/accent `●`); main's dot is
   `Accent` for `State::Agents` and `State::Tasks` (now muted when only tasks run). `pub fn word(row, main)`
   as above. Unit tests in `agents_ui.rs`: each word, the waiting mark, killed vs failed words, main accent with
   tasks only, labels cut with the detail. Check: `cargo nextest run -p claude-tui agents_ui` and lint pass.
2. **Prompt footer and narrow widths.** Files: `session_ui.rs` (`box_facts`), `running_ui.rs` (a new
   `pub fn strip(tasks, crons) -> Option<String>`). The footer's state fact is `word` of the shown row (not
   `idle`/`ended`); the spinner still replaces it while busy. When the screen is narrower than `WIDE` and the
   session has tasks or crons, a fact after the state: the newest task's title (description, else command,
   else kind, else id; newest by `started_ms`, else last) cut to 24 cells, ` +N` for the others, ` · N
   scheduled` for crons (app `running.js` `strip`). Unit tests for `strip` in `running_ui.rs`. Check: unit
   tests and lint pass.
3. **Header shows the open agent's state; stale session says since when.** Files: `session_ui.rs`, `ui.rs`
   (pass the `SharedBoard` to `Session::new`). `head_facts_of(h, agent_word: Option<(&str, LabelTone)>,
   down: Option<String>)`: with an agent open, its word replaces the session's state (`agent` when the agent
   isn't in the tree), toned `Destructive` for failed/killed, `Success` for done, else as now. For a session
   whose hub is down (`State::Stale`), add `unreachable since <when>` (step 4's helper) toned `Warning`, rank
   1. Update the existing `head_facts_of` tests and add ones for both. Check: unit tests and lint pass.
4. **Hub status words.** Files: `ui.rs`. `hub_text` keeps its signature and calls a pure
   `hub_text_at(machine, status, tz, now_ms)`: `connected via <address>`; `unreachable since <since> ·
   <error>` where `since` is `HH:MM` today and `D Mon HH:MM` otherwise (`pub fn since(ms, tz, now_ms)` in
   `ui.rs`; `running_ui::when` then calls it) and the error has every `http(s)://…` run removed with a `:` or
   space before it (app.js `hubStatus`), trimmed. Unit tests in `ui.rs`. Check: unit tests and lint pass.
5. **Integration tests.** Files: `crates/claude-tui/tests/` (`board.rs`, `session.rs`, `look.rs`, `common/`).
   With the temp hub: an agent with status `waiting` shows `waiting` in the tree; an idle lead with a task
   shows `tasks running` in the footer at a width under 114, and the strip; with an agent open the header
   shows its word; a killed agent reads `killed`; the left column's hub line reads `connected via`. Check:
   `workflow-lock --build nix develop -c cargo nextest run --workspace` passes, lint passes.

Builder: a `coder` builds steps 1-5 (they write code across several files); I review each diff and run the
checks.

## Findings

- 12:22 Step 1 done (175a38b, 3ebc956, ba905b4; crate tests 361/361, lint clean). Decision: a word on
  every agent node cost labels 9 cells of the 30-cell column (six integration tests lost their label text), so
  an agent node carries a word only for `waiting`, `failed` and `killed`, where the mark can't say it; main
  always has its word. The footer and header use `word` for every state. Main's dot stays accent while any
  agent is live, and is now also accent when only tasks run.
- 12:25 Step 2 done (9b0d710; crate tests 365/365, lint clean). With crons and no tasks the strip reads
  `N scheduled`. Steps 4 then 3 next (3 uses 4's `since`).
- 12:33 Steps 4 (17664e9) and 3 (964ea96, dbb4ebc) done; crate tests 367/367, lint clean. Step 4 also
  changed one assertion in `hubs_ui.rs` (its status column now reads `connected via <address>`). Step 3: an
  open agent's word made the header one line shorter than the session's `agents working`, and the tree moved
  (`the_agents_rows_stay_put_between_main_and_an_agent`); the head group now keeps three rows at least.
- 12:38 Step 5 done (ef59167): integration tests for the waiting agent's mark and word, killed and failed
  words, the open agent's word in the head, `connected via` in the left column, and the footer's word and
  strip at 100 and 120 columns. Workspace tests 1228/1228, lint clean.
