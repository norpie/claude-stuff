# Plan: `redesign`, one integrated TUI (2026-12-13)

PLAN.md's `redesign`: the TUI reworked so it feels like one tool rather than separate screens, with overlays
over the board and session, keys that work from anywhere, and one look throughout.

## Where it starts

The TUI after `parity` (cb4371d): 31 modules, about 25,800 lines, drawn with tuidom (pinned rev 1331f6e, which
has `modal`, `drawer`, `command_palette` and `confirm_dialog` components and a `docs/look-and-feel.md`). Starting
a session, notices, the queue, git, usage, projects and hubs are full screens; most keys act only on the focused
element; an open question is answered in a modal opened with Enter or `a` on its row.

## Decisions

1. **The exit (the user, 12-13, in PLAN.md).** The user has worked through the reworked TUI for a day and calls it
   done.
2. **Overlays (the user, 12-13).** Starting a session, the notices and the queue open over the board or session.
   Git, usage, projects, hubs and help stay full views, reached the same way as everything else.
3. **Answering (the user, 12-13).** An open question is answered in place, as in Claude Code and the phone app:
   its options take the keys as soon as it is the open question, with no Enter or `a` and no modal.
4. **Keys (the user, 12-13).** A command palette lists every action and view. Direct keys stay, and more of them
   are global instead of working only on the focused element.
5. **Look point (the user, 12-13).** Stage 1 ends with a live prototype the user runs in their own terminal on
   fake data, with text renders of each view. Nothing after stage 1 is built until the user has looked.
6. **`lockview` (the user, 12-13).** The design reserves a place for the locks and landings view; `lockview`
   fills it later in both clients.
7. **No protocol changes** (the lead's default): the redesign reads what the hub already sends.
8. **After an answer (the user, 12-13).** The prompt box keeps the keys in normal mode, as stage 6 built it.

## Stages

Order and files from `docs/tui-design.md` § Stages 2–6: stage 2 alone, then 3–5 in parallel (5's Review tab after 3), then 6 alone.

1. **Design study and prototype** (look point; built 17:57). Brief `briefs/redesign-study.md`.
   - [x] survey: every view, flow and key today, with its scope (global, view, focused element)
   - [x] the design: layout, overlays, the global key map, the palette's contents, answering in place, the
     style sheet (colours, borders, spacing, headings), the `lockview` slot
   - [x] a prototype the user runs with one command on fake data, plus text renders at 80 and 160 columns
   - [x] the user's look (18:16, "looks good, go ahead")
2. **Global keys and the palette** (done 18:53). Brief `briefs/done/redesign-keys.md`. A key layer with global, view and element scopes; the palette.
3. **Answering in place** (done 20:04). Brief `briefs/done/redesign-answer.md`. The open question's options in the transcript take the keys; the modal goes.
4. **Starting a session as an overlay** (done 19:20). Brief `briefs/done/redesign-start.md`.
5. **Notices and the queue as overlays** (done 20:37). Brief `briefs/done/redesign-drawer.md`.
6. **One look** (done 22:18). Brief `briefs/done/redesign-look.md`. The style sheet applied to every view. Also: the start modal's width as the screen less 4 (fixed 76 now), the Start rows of the Keys help (`keys.rs`).

## Left open

## Log

- 2026-12-13 16:43 Planned after `parity` closed; the user's decisions 2–6 from four questions. Stage 1 started.
- 2026-12-13 18:01 Stage 1 landed (360e1b3): `docs/tui-design.md`, a prototype run with
  `nix develop -c cargo run -p claude-tui --example redesign` (canned data; `crates/claude-tui/examples/redesign/`),
  44 renders in `briefs/redesign-study-renders/`. No tuidom change needed. tuidom faults for stage 2: `display: none`
  on a view switch panics in taffy ("invalid SlotMap key used"; the prototype sizes the box 0×0); `on_mount`
  doesn't fire inside a reactive block. Proposed order: 2, then 3–5 in parallel (5's Review tab after 3), then 6.
  Waits on the user's look.
- 2026-12-13 18:16 The user looked at the prototype: "looks good, go ahead". Stage 2 started.
- 2026-12-13 18:53 Stage 2 landed (14a52d4): `keys.rs` (scopes: element or overlay, session at home, global; alt
  forms in text fields), `overlay.rs`, a palette built per open, help as a Keys view from the key table, a Locks
  placeholder (`K`). 1387/1387. Seen by eye without sessions; session keys by tests only. `i` on the list no
  longer opens the inbox (`A` does); git's `q` goes back a level. Possible older bug: going back to a session
  shown earlier leaves the other's transcript up about 30 s (repro in the brief; unchecked on main). The first
  land was refused by an orphaned `tmux-autoreload` from the worker's tmux test (second time today); later briefs
  say to run tmux with `-f /dev/null` on an own `-L` socket. Stages 3, 4 and 5 started.
- 2026-12-13 19:20 Stage 4 landed (f89dcd2): New session is a centred modal over any view (`n`, the palette,
  `n` on a project at its folder); steps machine, root, folders, form, New folder as a step; Esc back then
  closed; a start closes it and goes home to the `starting` row. The worker's call, open to the user: parity's
  start progress and worded reasons are seen by reopening the modal (`n`); the row has the word, a failure
  toasts. Starts are now followed with the modal closed, so End + new's session opens when ready (new). 535/535
  in claude-tui. Not seen in a real terminal. Four `tmux-autoreload` processes left by 12-08 test runs in `/tmp`
  stopped.
- 2026-12-13 20:04 Stage 3 landed (b64c51c): the question card (`question_ui.rs`) takes the prompt box's place for
  the shown session's oldest open question: digits pick and send, multi toggles, Other types, several questions
  page to Submit, `<agent> asks`, settled elsewhere returns the draft with a 4 s note, a failed send keeps the
  picks. The answer modal is gone. 1403/1403. Seen as text renders only. For stage 6 or the user: after a send
  the box has the keys, so the list is three Esc away (insert, normal, out). Stage 5 told to embed the card.
- 2026-12-13 20:37 Stage 5 landed (b23c60a): one drawer, titled Inbox, with Questions, Review and Notifications
  tabs and counts; `A`/`R`/`N` open, switch or close it, `h`/`l` between tabs; two-line lists; Review groups
  Unseen, Open and Earlier and opens an item in place, a decision answered on stage 3's card. The old three
  screens are gone; a Needs you block and a `Locks  not tracked yet  K` line replace the side teaser. Two
  review-cursor faults fixed on the way (selection by index across a mark; rows found at a fixed width 56).
  1418/1418. Text renders only. Left for stage 6: two hint lines while a decision's card has the keys.
  `sending…` and `Refused:` covered by unit tests only (the test hub can't refuse). Two more orphaned
  `tmux-autoreload` processes, from earlier workers' deleted worktrees, stopped before landing. Stage 6 started.
- 2026-12-13 22:18 Stage 6 landed (4f1abf3): `style.rs` holds every colour, padding and border; no literal left
  in `ui.rs` or a `*_ui.rs`. One frame for the full views (bold title, muted facts; footer `esc back`, own
  hints, `? keys`, `ctrl+p commands`). One empty-state line with its key; load failures where the data would
  be; a failed session key in the session footer for 5 s instead of a toast. The leftovers: start and pairing
  modals the screen less 4 (up to 76), Start rows from the handlers, Esc says `back`, palette images entry,
  `ctrl+s` pairs, remove-hub `y`/`n`, one Esc to the list after an answer (the box in normal mode), one hint
  line under a decision's card. `tests/look.rs` renders 21 views at 80 and 160 and checks the rules; renders in
  `briefs/redesign-look-renders/`. 567/567 in claude-tui. Text renders only. Open for the user's day: the
  drawer is titled "Inbox"; at 80 columns the home footer drops `ctrl+p commands`; after an answer plain
  global keys need alt or one Esc (normal mode is vim's); the Review tab needed `j` twice to reach its second
  item in the render flow (unchecked); the start modal's no-hub state is two dim lines. Ten orphaned
  `tmux-autoreload`/`entr` processes in deleted worktrees stopped. All six stages built; the exit is the
  user's day of use.
