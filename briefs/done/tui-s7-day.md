# Brief: tui stage 7, first batch: row colours, a session's own busy state, short machine tags

Role: worker. Branch: `worktree-tui-s7-day` from `main`. Files it may touch: `crates/claude-tui/`, this
brief. tuidom is worked on by its own session; don't change `~/repos/tuidom`, and keep the TUI's stopgaps for
its open issues (`~/repos/tuidom/.plans/ISSUES.md`).

## The symptom

`plans/tui.md` stage 7 and Left open:

1. **Glanceable transcript.** In the user's screenshot (12-06) the lead's replies, `✓ SendMessage …`,
   `worker · … ✓ Agent … is waiting …` and `✓ Background command … completed` are all the same plain grey.
   Each kind needs its own colour so it reads at a glance: a tool call, a message to the user, a subagent's
   message, a background task's notice.
2. **A session's row spins while any of its agents is busy**: `crates/claude-tui/src/board.rs` folds
   `agent_busy` into the session's state (line ~200). The lead's own state and "agents working" should look
   different on the row.
3. **Two hubs leave about 13 cells for a session's name** in the 30-cell left column after the machine name.
   The user chose (12-08) a short machine tag: one or two letters, coloured per machine, so the name gets
   nearly all the width.

## The evidence

- `plans/tui.md` (decisions, stage 7, Left open); `briefs/done/tui-s6-look.md` for the palette and look rules.
- `crates/claude-tui/src/transcript_pane.rs`, `render.rs`, `board.rs`, `side_ui.rs`, `sessions.rs`.

## What was ruled out, and how

Nothing tried yet.

## What a good answer looks like

Headless render tests for each of the three, and screenshots (or captured tmux panes) of the transcript, a
session row with only agents busy, and the list with two hubs, in the brief. Colours from the TUI's existing
palette. Lint and tests pass. Don't run anything against the user's real hubs or sessions (12-07 a TUI test run
opened one of the user's sessions): use temp hubs.

## Steps

Colours come from the theme's palette only (`--chart-N`, `--muted-foreground`), by role: tuidom's guide
keeps `--primary` for focus and `--success`/`--warning`/`--destructive` for status, so the kind colours are
the chart series, which are for categories. In the dark palette `--chart-1` is `--primary` and `--chart-4`
equals `--warning`, so those two are not used; `--chart-2` (blue, 230), `--chart-3` (teal, 165) and
`--chart-5` (pink, 324) are. Each step ends with `nix develop -c cargo nextest run -p claude-tui` passing and
the lint clean, then a commit.

1. **Row colours** (`src/render.rs`, `src/transcript_pane.rs` only if a test needs it, `tests/look.rs` or
   `tests/session.rs`). Kinds and their colour:
   - a tool call (`Item::Tool`'s glyph-and-name, a run header's `N tool calls · …` text): the name, and the
     run's text, in `--chart-2`; the target stays plain foreground; failure stays `--destructive`.
   - a message to the user (`Item::Reply`): unchanged, plain foreground, the brightest text on screen.
   - a subagent's message: the speaker tag (`worker · …`) of an `Item::Report` with `from`, the header of an
     agent's card (`Item::Prompt` with `from` an agent, closed or open) and `Item::Agent`'s agent type, in
     `--chart-5`, still bold.
   - a background task's notice (`Item::Report` without `from`, e.g. `Background command … completed`): its
     summary in `--chart-3`.
   Unit tests in `render.rs`: each kind's distinguishing span has its colour, and the four colours (the
   reply's being none) are pairwise different. A headless test with a temp hub at 120 columns: a session with
   a reply, a tool call, a subagent report and a background notice; the cells at each row's first letter
   have four different foregrounds.
2. **A session's own busy state** (`src/board.rs`, `src/side_ui.rs`, `src/ui.rs`, `src/session_ui.rs` if a
   match needs the new arm, `tests/board.rs`). `State::Agents` (the session's own turn idle, an agent's
   running) between `Busy` and `Idle` in `state_of`; `state_word` `agents working`. `Mark::AgentSpinner`: the
   same braille frames as tuidom's `Spinner` at the same 80 ms, drawn with the `frames` primitive in
   `--muted-foreground` (tuidom's `Spinner` has no colour prop), so the lead's own turn is the purple spinner
   and agents-only a grey one. Unit tests: `state_of` and `mark_of` for both; the board test
   (`AgentUpdated` busy, the session's `busy` false) gives `Agents`. Headless test: two sessions, one with
   its own turn, one with only an agent busy; the two marks' cells differ in foreground.
3. **Machine tags** (`src/side_ui.rs`, `tests/board.rs`). `machine_tags(machines) -> BTreeMap<String, Tag>`
   over the hubs' machines and the rows' machines, sorted: the tag is the first letter, upper-case; where two
   machines share it, the first two letters (`Ma`, `Me`); where those clash too, the first letter and the
   machine's place (`M1`, `M2`). The colour is `--chart-2`, `--chart-3`, `--chart-5` by sorted place,
   cycling. `Entry::Session`'s `machine: bool` becomes `tag: Option<Tag>`; the row is `  ● name…  T`, the
   tag right-aligned in its own cells (the widest tag's), so the name gets `room - tag width - 1` (19 or 20
   of 21 cells, against ~13 now). The hubs' fact lines under the title get the hub's tag before them in its
   colour, so the letters can be learnt. With one hub, no tag (as now, no machine). Unit tests: tags for
   `jupiter, mars`, `mars, mercury`, `mars, mars2`; the room for the name. Headless test with two temp hubs
   at 80 and 120: a long name keeps at least 19 cells, both tags show and their foregrounds differ.
4. **Captures and findings** (this brief only). A real run in a private tmux server (`-L tui-s7`) with two
   temp hubs (`claude-hub serve`, machines `alpha` and `beta`), sessions and events posted through their sockets, a TUI paired into a
   temp `--dir`: `tmux capture-pane -e` of the transcript (step 1), a row with only agents busy (step 2) and
   the list with two hubs (step 3), saved under `/tmp/tui-s7-run/cap/` and quoted (plain text) here. Not the
   user's hubs, sessions or the `claude-hub` tmux session. Lint, the workspace tests.

Built by a `coder` for steps 1-3 (three steps that write code, as the rules ask); I review each diff and run
step 4 myself, since it is runs and captures.

## Findings

- 16:12 Start. Branch `worktree-tui-s7-day` at f111dc9, tuidom pin 2c0c79d. Read the board, side and render code; the palette is tuidom's `Palette::dark()` (`theme/palette.rs` at the pin).
- 16:16 Step 1 (6558d37, coder): tool name and run text `--chart-2` (an ok `✓` too), agent tags and cards `--chart-5` bold, a background notice's summary `--chart-3`; a subagent report's summary stays plain. Unit test `each_kind_of_row_has_its_own_colour`, headless `session::a_reply_a_tool_a_subagent_and_a_background_notice_are_four_colours` (120 columns). claude-tui 328/328, lint clean.
- 16:18 Step 2 (4aecc84, coder): `State::Agents` (own turn idle, an agent busy), word `agents working`, `Mark::AgentSpinner` the braille frames in `--muted-foreground` (a copy of tuidom's frames and 80 ms; its `Spinner` has no colour prop and doesn't export them). `agents_ui.rs` untouched. Headless test in `tests/board.rs`: own-turn and agents-only marks differ in foreground. claude-tui 329/329, lint clean.
- 16:22 Step 3 (5f59362, coder): `machine_tags` and `Tag` in `side_ui.rs`, tags right-aligned in the widest tag's cells, the name gets `INNER - 5 - width - 1` (19 with one letter, 18 with two; was ~13), hub fact lines prefixed with the coloured tag, none with one hub. Unit test `a_tag_is_a_letter_then_two_then_a_place`; headless `board::a_long_name_keeps_nearly_the_whole_row_and_each_machines_tag_has_its_colour` (80 and 120). claude-tui 331/331, lint clean.
- 16:25 Step 4, real run (debug build of 5f59362): two temp hubs (`claude-hub serve`, machines
  `alpha` on 127.0.0.1:47911 and `beta` on :47912, state in `/tmp/tui-s7-run/{a,b}`), four sessions posted
  through their mod sockets (`/tmp/tui-s7-run/populate.sh`, names from `custom-title` lines in fake
  transcript files), a device `tui-s7` paired into `/tmp/tui-s7-run/tui`, the TUI in a private tmux server
  `-L tui-s7`. No real hub, session or the `claude-hub` tmux session touched. Captures, with colour, in
  `/tmp/tui-s7-run/cap/` (`*.ansi` for `cat` in a terminal, `*.txt` plain). The list with two hubs, 120
  columns (`01`):

  ```
  A alpha connected
  B beta connected

   ▾ claude  3
  ┃  ● Stage seven colours A
     ⠇ Agents only, lead … A
     ● A very long sessio… B
   ▾ tandem  1
     ⠇ Own turn running    B
  ```

  `A` is drawn in `--chart-2` (rgb 0,173,228), `B` in `--chart-3` (55,198,149); the agents-only spinner in
  `--muted-foreground` (152,151,159), the own turn's in `--primary` (162,119,255). The same at 80 (`03`).
  The transcript (`02`), 120 columns:

  ```
   I'll start a worker for it and keep an eye on the build.        <- foreground (222)
   ✓ SendMessage  Step 2                                             <- ✓ and name blue, target plain
   worker · Frame gen wiring to screen ✓ Agent                       <- tag pink (244,147,253), bold
   "Frame gen" is waiting for a reply
   ✓ Background command "cargo build" completed (exit code 0)        <- teal, both wrapped rows
   ▸ 2 tool calls · Bash ×1 · Read ×1                                <- blue
  ```

  The agents-only session open (`04`): the sidebar's facts read `claude · main · alpha · agents working`,
  wrapped inside the state (`agents` / `working` on two rows) at the 30-cell sidebar. Left as it is: the
  fact line wraps by word and a shorter word would still wrap there. The TUI log had no warning or error.
  The temp sessions went `away` after a few minutes without a mod polling; a second hello brought them
  back for capture `04`.
- Cleanup: tmux server `-L tui-s7` killed, both temp hubs stopped by PID (425832, 425833), their state and
  the TUI's credentials deleted; captures and scripts kept in `/tmp/tui-s7-run/`. `ps` shows nothing from
  the run.
- Not done here (outside this brief's files): `docs/code.md` for `State::Agents`, `Mark::AgentSpinner`,
  `machine_tags` and the kind colours in `render.rs`; `plans/tui.md` stage 7 item 1 and the two Left open
  lines (name room, merged busy state) to close. `agents_ui.rs` still marks main with live agents and no
  turn by a `--warning` dot, which the session list uses for "waiting on you".
- 16:45 Final checks at bc91fba's code: lint clean. Workspace nextest: first run failed two claude-notify
  tests (`ask::answer_waits_for_a_reply`, `wait::nothing_open_ends_at_once`, timing ones) and stopped;
  claude-notify alone then passed 129/129, and a second full run passed 1097/1097. This branch doesn't touch
  claude-notify; the two look like timing flakes under load, for the lead.
