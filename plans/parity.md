# Plan: `parity`, the app and the TUI at parity (2026-12-13)

PLAN.md's `parity`: what one client shows or does, the other does too, unless it is phone- or terminal-specific.

## Where it starts

The gap list in `briefs/parity.md` (50 items, from a code survey on 12-13; nothing run). Most gaps are the TUI
not drawing data it already receives; a few need the app. Items there are cited by number below.

## Decisions

1. **The exit (the lead's default, 12-13).** Every item in `briefs/parity.md` is in both clients, or listed
   under "Left open" as by design, parked or moved; the user has used the TUI after stage 1 and calls it done.
2. **Order (the user, 12-13: "go ahead").** Status indicators first, then the board and agents, the
   transcript, the other screens, the usage chart, images, and the app's side last.
3. **Images in the TUI (the user, 12-13).** Inline graphics where the terminal supports them, a text chip (kind,
   size) that opens the desktop viewer otherwise.
4. **No protocol changes** unless a stage shows one is needed; the TUI reads what the hub already sends.

## Stages

Files are the stage's own so that stages running at once don't share one; stages 1 and 4 run first, in parallel.

1. **Status words in the TUI** (done 12:38). Items 1–4: an agent waiting on a shell, an idle lead with tasks or
   agents running (footer and narrow widths), per-agent state words and the agent's state in the header, hub
   status with dated times, the address and cleaned errors. Files: `tui/agents_ui.rs`, `tui/board.rs`,
   `tui/session_ui.rs`, `tui/ui.rs`, `tui/side_ui.rs` (row marks only), tests. Brief `briefs/done/parity-status.md`.
   - [x] waiting agent
   - [x] idle lead with work running
   - [x] per-agent state words, agent state in header
   - [x] hub status
2. **Board and agents in the TUI** (done 14:23). Brief `briefs/done/parity-board.md`. Items 5–14, 25, 29, 38.
   - [x] board: stale-hub tier, "Ended or away (N)" fold, detail line, up to 3 agents (Enter opens), starts
   - [x] teaser: 3 items with first body line and "updated"; QueueOpened while it shows
   - [x] notifications: count in the sidebar, a toast each
   - [x] inbox columns, (+N more), sending…, stale rows muted
   - [x] agents: done group nests, run line and context colour (80/95%) for the selected node, full running entries
3. **Transcript in the TUI** (done 14:03). Brief `briefs/done/parity-transcript.md`. Items 15, 18–24.
   - [x] Enter opens an agent from its rows (on a card too; Space folds)
   - [x] option previews, an unanswered question's result
   - [x] "new below" in the footer's first fact
   - [x] worded history errors, `r` retries
   - [x] "from this terminal" (`Via.by` held `tui@<host>`, a real gap)
   - [x] Stop asks y/n; End refused without `stop`
   - [x] End + new (`+` in the End dialog; needs the folder under a hub root)
4. **Queue, start and git in the TUI** (done 12:47; item 29 moved to stage 2). Items 26–36. Files: `tui/queue_ui.rs`, `tui/start_ui.rs`,
   `tui/projects_ui.rs`, `tui/git_ui.rs`, `tui/requests.rs`, tests. Brief `briefs/done/parity-screens.md`.
   - [x] queue: history endings, links (`1`–`9`, `xdg-open`), start a session there (`n`)
   - [x] start: progress and worded reasons, model on resume (`m`), agent descriptions
   - [x] git: commit parents, refs and cut files, feature gate, refresh, wrap (`w`)
5. **Usage chart in the TUI** (done 15:42). Brief `briefs/done/parity-usage.md`. Item 37.
   - [x] meters with expected and even-pace mark; excluded note; pace card; projects
   - [x] history chart per window (blocks, `[` `]`, readout on `h` `l`), 80 and 120 columns
6. **Images in the TUI** (done 16:03). Brief `briefs/done/parity-images.md`. Items 16, 17, by decision 3.
   - [x] tool-result and prompt images inline (kitty placeholders, sixel, iTerm2) or as a chip; `v` or a click opens
   - [x] attach by a path typed or dropped as the prompt's line, or Ctrl-V from the clipboard (`wl-paste`, `xclip`)
7. **The app's side** (done 15:34). Brief `briefs/done/parity-app.md`, screens `briefs/parity-app-shots/`.
   - [x] board: project headings (foldable), waiting state
   - [x] transcript: folded tool runs, answered questions with every option, Clear
   - [x] reconnect per machine and all; device name when pairing
   - [x] queue default preselected; git folder and old/new line numbers
   - [x] usage: forecast line (spread, could run out, daily budget), sessions by share of the week
   - [-] 41 and 44 by design (Left open)

## Left open

- 41, the agent tree beside the transcript: by design; a tree column leaves a phone's transcript too narrow.
- 44, a notices list in the app: by design; the Android shade is that list.
- Answered questions reloaded after a restart show no ticked option in either client: the hub's history
  doesn't carry the answers (a protocol change; not taken, by decision 4).
- `docs/code.md` lacks the app's new `board.js`, `runs.js`, `forecast.js` and the `device_name`, `reconnect`
  (one hub) and named `pair` commands.

## Log

- 2026-12-13 12:13 Plan written from `briefs/parity.md`; stages 1 and 4 started.
- 2026-12-13 12:44 Stage 1 landed (6dd3d5b): `◐ waiting` agent, state words in tree, footer and header, footer
  strip under 114 cells, hub `connected via` / `unreachable since <date time>`. Agent rows word only waiting,
  failed and killed (a word on every row cost 9 of the column's 30 cells). Not seen by eye on a live hub.
  Stages 2 and 3 started.
- 2026-12-13 12:53 Stage 4 landed (de0605b). Reopening git showed stale status/commit/diff (item 35, a real bug):
  now asked again on entry. Untested: the no-`git` message, `begin_in`'s not-under-roots error. Two git paging
  tests take over 60 s under load (known, `timing-tests` follow-up).
- 2026-12-13 14:03 Stage 3 landed (807aa73), after a rebase over stage 4 (both added a `set_starter` line in
  `ui.rs`). Not seen by eye. End refused without `stop` is unit tested only (the test hub always has it).
  `board::a_stopped_hub_shows_unreachable_while_the_other_stays_live` failed under load twice (likely the
  16-row test screen clipping a row when an error wraps); passed to stage 2.
- 2026-12-13 14:23 Stage 2 landed (01d4b52). The board flake was layout: the reconnect error wrapped the hub line
  to 5 rows and pushed a session off the 16-row test screen; the hub line is now two fixed rows. Open: away
  sessions unit tested only; start rows open nothing; per-agent figures for the selected node only (30 cells);
  run times update on data changes, not each second. Not seen by eye. Stage 5 started.
- 2026-12-13 14:25 Stage 7 started beside stage 5 (no shared files; the order in decision 2 kept the app last
  in planning, not as a dependency). Stage 6 waits on the user's answer on images.
- 2026-12-13 14:24 The user chose inline images with a chip fallback; stage 6 started.
- 2026-12-13 15:34 Stage 7 landed (235b517), checked on the Note20 in two passes (the first found six look faults,
  among them answered questions on an orange fill from a CSS class shared with the queue). Its own
  `workflow-land --check` failed twice on TUI timing tests (no TUI file changed; the machine had three stages
  building); a full workspace run passed 1304/1304 and the land's check passed. No protocol change.
- 2026-12-13 15:42 Stage 5 landed (3ff8cb1): block characters over braille (a braille cell takes one colour, so
  stacked layers smear), a painter on tuidom's canvas (`tuidom-charts` has no stacked areas). Seen only as text
  dumps. A test fixture's unrounded reset time made a project's share swing 3.4–6.1%; fixed. Stage 7's APK
  (f4a524b) installed on the S24 and the tablet at 15:40.
- 2026-12-13 16:03 Stage 6 landed (cce632c). tuidom needed no change: its `image` element draws kitty placeholders,
  sixel, iTerm2 or half-blocks and reports what the terminal supports. The user's terminal (alacritty-graphics in
  tmux with passthrough) should get sixel; unconfirmed. `CLAUDE_TUI_IMAGES=chip|inline` overrides. Paths as the
  prompt's line attach because tuidom has no paste event. The first land failed on a race in the new sixel test
  (it stopped at the first of two images); fixed by the lead. The worker's check once failed
  `claude-app::hubs a_hub_restart_neither_reposts_nor_cancels_a_standing_review` (the restarted test hub couldn't
  write `state/clients.json`; passed alone), passed to the `timing-tests` follow-up. Not seen by eye: sixel
  drawing, image size, a real Ctrl-V.
- 2026-12-13 16:43 Closed: the user called it good for now. Left open as listed above.
