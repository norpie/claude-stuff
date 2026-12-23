# Plan: `polish`, the app from use (2026-12-04)

PLAN.md's `polish`: what the user wants changed or added in the app after using it (from 12-09 also the TUI,
the app's notifications and the desktop usage window, whose milestones closed), kept as a running list and
worked in batches. Items that need the hub say so.

## Where it starts

`app` and `hub` closed 2026-12-03; the user uses the app on both machines. Agents carry `started_ms` and
`ended_ms`, so run times are already in the protocol; tokens, context level and the autocompact point aren't.

## Decisions

1. **The exit (default, 2026-12-04).** The list is empty, or what's left is parked or moved, and the user calls
   it done.
2. **No hint prose (user, 2026-12-04).** States show by look (a tag, a colour, an icon), not by sentences
   explaining them, across the app.
3. **Stopping sessions (user, 2026-12-04).** The app can stop a session, which `plans/hub.md` decision 6 had
   ruled out.

## Stages

The list, numbered as the user gave it. Batches are formed from it as work starts.

- [x] 1. **Hint prose out.** The orange "Queued: runs when the current turn ends" under the composer, and
  sentences like it elsewhere (decision 2). App only.
- [x] 2. **The agent tree.** Not a collapsible strip at the top of the transcript: a view of its own that shows
  nesting (not yet seen with more than one level), with each agent's run time, tokens used and state. Tokens
  need the hub.
- [x] 3. **Resume and known projects.** Resume or continue a past session; offer projects known from earlier
  sessions as well as starting in a folder (that stays). Hub and app.
- [x] 4. **No scrollbar**, anywhere, ever. App only.
- [x] 5. **Images in a prompt.** Attach from the phone (paste or pick); the hub stores the file (e.g. under
  `/tmp`) and the prompt refers to it so Claude reads it. Whether a path in a submitted prompt attaches like a
  pasted image in the terminal is to be checked. Hub and app.
- [x] 6. **The lead's context.** Its context level and how far it is from autocompact, as for agents (2). Hub
  and app.
- [x] 7. **Slash command completion.** A menu of commands and skills while typing `/`. The hub lists them.
- [x] 8. **Queued prompt shown twice.** A prompt queued during a turn stays in the transcript as "queued" after
  it has been sent, so it shows twice: User (queued) "hi", Claude's tool calls, User "hi". The queued row
  should give way to the sent one. App, maybe the hub's command state.
- [x] 9. **"null" on an empty agent tree.** A session with no subagents shows `null` under the lead's card.
- [x] 10. **Agents shown done while they work.** A sub-subagent building and running commands shows `done`
  while its supervisor shows `waiting` on it.
- [x] 11. **Who is speaking.** A subagent's transcript doesn't mark its supervisor's messages, and the lead's
  doesn't mark the notices and results from its agents.
- [x] 12. **No endless back stack.** Session, agent tree and an agent's transcript link to each other, and each
  hop pushes a screen, so Back walks through a loop. Always session → tree → one agent; going up returns to
  the screen already there.
- [x] 13. **An agent's own compaction point.** The tree shows a worker at `/ 467k`, the opus lead's point,
  though `worker.md` sets `autoCompactWindow: 350000`; the mod's estimate reads only the model and the
  user's settings, never the agent's definition.
- [x] 14. **A repeated message shows once.** Sending the same text twice in a row shows one prompt. App.
- [x] 15. **Busy state after a reconnect.** A busy lead or agent shows idle or `running` until its next turn
  starts. Hub and app.
- [x] 16. **The `/` menu.** It offers commands that only work in the terminal, and `/clear` is missing. Hub and
  mod.
- [x] 17. **Thumbnails for sent images.** A prompt's images show as a chip with the file name; the app needs
  to fetch the file from the hub. Hub and app.
- [x] 18. **Abort stops the running Bash.** An abort ends the turn, but the Bash it ran keeps going and its
  result starts a new turn. Hub and mod.
- [x] 19. **Stop a session** (decision 3). Hub, mod and app.
- [x] 20. **A hub that can't be reached shows it.** The board goes stale with no sign today (decision 2: by
  look, not prose). App.
- [x] 21. **Sent commands read as what they do.** A sent `/compact` shows as a request to compact, not the
  raw command text; the same for other commands. App.
- [x] 22. **Collapse finished agents.** A first-level subagent that is done, with all its own subagents done,
  can be collapsed away in the tree. App.
- [x] 23. **Images Claude reads show.** A `Read` of an image shows `(empty)` as its output in the app; it
  should show the image, as the terminal gives it to Claude (the transcript's tool result holds it as base64).
  The same for files sent with `SendUserFile`. Before `spend` (user, 12-04). Hub and app.
- [x] 24. **A new session from End.** The End button also offers to start a new session in the same project.
  After `queue` (user, 12-05). App, maybe the hub.
- [x] 25. **A better logo.** Closer to Claude's mark without copying it: an irregular, hand-cut splotch of
  rounded rays, white on terracotta, with a different ray count and shapes of its own. A few rays run on through
  a thin neck into a smaller splotch of their own, as a lead connects to its workers. The launcher icon at
  every density (user, 12-05). App.
- [x] 26. **Finished agents off the board.** A session's card on the home screen still lists agents long done
  (a worker and its coder, both `done`, under an idle session). An agent that is done, with all its own
  agents done, leaves the card; the agent tree screen keeps it (item 22 folds it there). App.
- [x] 27. **Elsewhere on the app's usage chart.** The desktop window draws the usage the models don't account
  for (claude.ai chats and the like) as a hatched grey band; the app's chart, drawn from the same code, doesn't.
  The hub passes the view's JSON through, so a hub built from `main` already sends `elsewhere`; the app's
  `ui/usage.js` needs the band, legend total, hourly-strip segment and readout rows. App.
- [x] 28. **Tablet screens.** The app is laid out for a phone held upright; on a tablet (or a phone turned
  sideways) it should use the width, for instance the board or session list beside the open transcript, and
  the usage chart wider. Checked on the Note20 turned sideways, and on a tablet or an emulator if one is on adb. App.
- [x] 29. **Messages between sessions.** Sessions message each other now (SendMessage, ListAgents); the TUI and
  the app show a `<cross-session-message>` as the user's prompt with the raw tag. Show it as a message from that
  session, as `<agent-message>` already is, and outgoing ones as messages to it. TUI and app.
- [x] 30. **The board ordered by activity.** Running sessions at the top, then idle ones from the most recently
  active to the longest idle. TUI and app.
- [x] 31. **The usage chart on large screens in landscape.** On the tablet it is drawn wider than its card, over the
  cards beside it. App, and the desktop window if it has the same fault.
- [x] 32. **Agents' context maximum.** The bar takes the session's compaction window, not the one the agent is set
  to: a worker read 303k / 217k. Hub's mod, and the self-compact plugin's `context`.
- [x] 33. **Usage at 0.1% precision** wherever it is shown: app, TUI, desktop window, waybar, notifications.
- [x] 34. **What the lead still has running**, seen from the session window itself. App and TUI, needs the hub.
- [x] 35. **A view of the cron jobs set in a session.** App and TUI, needs the hub.
- [x] 36. **A session renames itself**: a `rename` tool in the self-compact plugin, which leads use when a new
  milestone or plan starts (a rule in `workflow/LEAD.md`).
- [x] 37. **Enter sends on a physical keyboard** in the app, Ctrl+Enter adds a newline.
- [x] 38. **Sessions the hub starts stay out of the tmux picker**, and their pane goes when the session ends.
- [x] 39. **Nix rebuilds only what changed**: a package's hash depends on the crates it uses.
- [x] 40. **The summaries between tool calls**, the lines ending in "· summary" in the native TUI. App and TUI,
  needs the hub.
- [x] 41. **Session and agent shares at 0.001% again**: item 33 was meant for the headline usage. App, TUI, `watch`.
- [x] 42. **The headline's tenth estimated** from the local usage since the API's last whole-percent step, instead
  of always `.0`. The daemon, and what shows it.
- [x] 43. **Finished agents fold at every level of the tree**, as the top level's "45 done" does, and each level
  lists working agents first, then waiting, then done, so a working one isn't lost among finished ones (12-14: on
  the tablet a worker's working coder sat between three done explorers). App and TUI. After `lockview`.
- [x] 44. **No client can connect once the hub's snapshot passes 16 MiB** (12-14 20:45: 17.2 MB on jupiter; tungstenite's
  default frame limit, so the app, TUI and `watch`, old and new, reconnect every second). The hub keeps its snapshot
  bounded, and the clients accept larger frames. Hub, and the client the app and TUI share.

## Left open

- From 28: from 1300 px the composer's hint and error lines lose their inset; a
  sideways phone with the keyboard open not tried.
- From 30: a session
  with no turn since the hub started is placed by its last hello; the TUI checked by its tests only.
- From `attach` (12-22): save a viewer image on Android (needs a native command); a downloaded `.log` gets `.txt` added
  by Android while the app names it without.

## Log

- 2026-12-04 The first eight items from the user.
- 2026-12-05 01:39 Item 24 from the user, for after `queue`.
- 2026-12-05 01:46 Item 25 (the logo) from the user.
- 2026-12-09 01:03 Items 26 and 27 from the user, for the next day, with a screenshot of the board card.
- 2026-12-09 01:43 Item 28 (tablet screens) from the user.
- 2026-12-05 03:15 Items 24 and 25 to a worker (`briefs/polish-end-logo.md`); `queue` stage 2 has landed.
- 2026-12-04 00:32 Test phone: Note20 Ultra (Android 13), `adb -s R5CN807MWEY`; package lists need `--user 0` (a Secure Folder is user 150).
- 2026-12-04 01:10 Items 1, 4, 8 landed (`briefs/done/polish-quick.md`): hint sentences are short tags (full list in the brief; the stop confirmation no longer warns that a running Bash keeps going); no scrollbar anywhere, which needed each screen to scroll inside its own element since the WebView draws its own bar for page scrolling; a queued prompt gives way to its row whatever the hub's state. On the Note20 the queued case showed once each time, but the user's ordering (row before `done`) didn't reproduce, so #8 rests on its unit test; a prompt whose text Claude Code changes (merged or rewritten) would still show twice.
- 2026-12-04 01:41 Items 2 and 6 landed (`briefs/done/polish-agents.md`): the hub carries each agent's context and tokens and the lead's context with its compaction point (mod 0.4.0; older hubs still take its batches); the app has an agent tree screen from the transcript header, the lead's context bar against the compaction point, nesting checked live two levels deep. The compaction point: the user's settings cap it at 350k (500k for opus) less a 33k buffer, so a haiku lead shows 317k; an agent's is estimated. Open: a running agent the app hasn't seen busy shows no state word; a note to a waiting agent is refused `agent_gone` (the hub ends it at its report); an agent still waiting when its session ends stays `waiting`.
- 2026-12-04 11:41 Items 3, 5, 7 landed (`briefs/done/polish-sessions.md`), checked on the Note20 against a temp hub: a Projects card and a project screen with Continue and past sessions (resume keeps the session id; a live session opens its transcript instead); images picked on the phone reach Claude as files it may `Read` (scaled to 1568 px, 4 per prompt, 5 MB); a `/` menu of the session's commands and skills from the mod (0.5.0), a picked command runs. The worker specced it and a Sonnet coder built steps 2–6. Open: a prompt's bubble shows `[Image: <path>]` as text; terminal-only plugin commands (`/diff`) are offered; `/clear` isn't; the first projects listing reads every transcript once (not timed); image paste not tried on the phone.
- 2026-12-04 11:55 Items 9–11 from the user, with screenshots; started with the image bubble from 3/5/7's open list (`briefs/polish-agents2.md`).
- 2026-12-04 12:21 Items 9–13 landed (`briefs/done/polish-agents2.md`), checked on the Note20 against a temp hub. Cause of 10: the hub kept an agent's first `ended_ms` and report after a `SendMessage` resume, so the app counted it finished; a turn start now reopens it. Also: notes to `waiting` agents go through, a session's end closes its agents, an unseen running agent says `running`. Speaker tags on supervisor and agent messages; image chips; one navigation chain; mod 0.6.0 reads an agent definition's `autoCompactWindow` (checked live: Claude Code honours it). Open: thumbnails (no image fetch from the hub), busy state after a reconnect waits for the next turn, a repeated identical message shows once, plugin agents' definitions aren't read, a note to a `waiting` agent not tried live.
- 2026-12-04 18:07 Items 14–22 from the user and the parked lists; decision 3 (stopping sessions). Two workers: hub-side 15–19 (`briefs/polish-hub.md`), app-side 14, 20–22 (`briefs/polish-app.md`); `notify2` stage 2 after the hub side lands, since both change the protocol and the mod.
- 2026-12-04 18:23 Items 14, 20–22 landed (`briefs/done/polish-app.md`), checked on the Note20 against two temp hubs. Cause of 14: the app's set of queued texts never emptied, so any later row with a once-queued text was dropped; queue rows now pair with their delivered copies. Finished first-level agents start folded; stale sessions stay in the running list. Open: no compaction row or context change after `/compact` (passed to `polish-hub`), a queue row an abort clears hides the next identical prompt once, a typed `/tmp is full` reads as a command.
- 2026-12-04 19:15 Items 15–19 landed (`briefs/done/polish-hub.md`), checked on the Note20 against a temp hub; mod 0.7.0. Stop and `/clear` run through the mod (`$.command.run`), the abort stops the turn's background Bash with `TaskStop`, images come from the hub only from its own folder, `/compact` now sends its summary and new context. Also fixed: after `/clear` the old session's end went out under the new id. Open: a queued prompt Esc clears in the terminal still hides the next identical one (no event for it; the hub's abort keeps the queue); an aborted turn's background agents keep running; terminal-only commands are a hand list in the mod; a mod reload mid-turn loses the main turn; the "End requested" row checked by lint only. APK from `main` 19:16 installed on the S24 over Wi-Fi.
- 2026-12-04 19:32 Item 23 from the user, who couldn't see the header mockups in the app (`briefs/polish-images.md`).
- 2026-12-04 19:52 Item 23 landed (`briefs/done/polish-images.md`), checked on the Note20 against a temp hub: the mod and history pages kept only a tool result's text; rows now carry each image's type and size and the app fetches it on demand (about 115 KB, 0–8 ms); `SendUserFile` files are read from disk, sniffed, 10 MB cap; mod 0.9.0. Open: no real `SendUserFile` seen (a crafted transcript instead), an image-only Read row still says `(empty)` when expanded, the backward scan untimed on a large transcript.
- 2026-12-05 03:20 Items 24 and 25 landed (`briefs/done/polish-end-logo.md`, screenshots in `briefs/done/polish-end-logo/`), checked on the Note20 against a temp hub: the End confirm has Keep / End / End + new, which stops the session and starts a new one in its folder with the default model, the new transcript replacing the old in history; hidden when no root holds the folder. The logo: a white splotch of nine rounded rays on terracotta, two more rays necking into two small splotches (a lead and two workers), from `icons/logo.py` and `icons/render.sh`; the home title's dot is now the logo. Open: the logo is the user's to accept; dark mode's accent is a shade lighter than the icon; a failed start after End + new goes back home, not to a folder (not tried live).
- 2026-12-05 10:52 Renamed to Code Remote (a6a1e16); review screens spaced and quiet hours moved to a settings page behind a gear on home (`briefs/done/queue-ui-spacing.md`), checked on the Note20, installed on the S24.
- 2026-12-09 01:50 `tui`, `notify2` and `desktop` closed; their changes from use come here as items.
- 2026-12-09 13:14 Items 26 and 27 to a worker (`briefs/polish-board-usage.md`); 28 to another (`briefs/polish-tablet.md`), which plans while the first changes `app.js` and codes after it lands.
- 2026-12-09 13:28 Items 26 and 27 landed (`briefs/done/polish-board-usage.md`, screenshots beside it), checked on the Note20 against a temp hub: a card lists an agent only while it or one under it runs, a finished one kept only above a running one (in `board.rs`, so the tree screen keeps every agent); the app's chart has the elsewhere band, legend total, strip segment and readout rows, and draws as before without `elsewhere`. Workspace 1134/1134. Open: in light mode elsewhere's grey is close to the strip's other-model grey (as on the desktop); an older hub without `elsewhere` not run, only the same path with it removed.
- 2026-12-09 13:45 Item 28 landed (`briefs/done/polish-tablet.md`, screenshots beside it), checked on the Note20 upright, sideways and at tablet sizes (800 and 1280 px): from 720 px home is a side pane beside what it opens, usage full width in two columns, Back closes the right pane, a side-pane tap replaces it, rotation keeps the screen and scroll; a phone sideways gets a tighter transcript head and a chart fitted to the height. Workspace 1134/1134 on the rerun; the first run failed `claude-app::hubs an_unreachable_hub_is_marked_and_its_sessions_go_stale`, with no Rust changed, its second sighting today (also in `hub-exit-dialog`'s run). `polish` 1–28 done.
- 2026-12-09 13:47 APK from `main` 9652eb2 (polish 26–28) installed on the S24 over Wi-Fi.
- 2026-12-09 20:07 Three more timing-bound tests failed once each under load during dictation's runs (`claude-notify` ask and wait, `claude-hub` serve), with the stale-hub test's two: brief `briefs/done/timing-tests.md`, queued after dictation.
- 2026-12-09 21:12 Items 29 and 30 from the user, to a worker (`briefs/done/polish-messages-order.md`).
- 2026-12-09 21:40 Items 29 and 30 landed (0897abe..76e6b80, `briefs/done/polish-messages-order.md`, screenshots beside it), checked on the Note20 against a temp hub: a `<cross-session-message>` shows once as a card under the sending session's name with only its body, an outgoing SendMessage reads `SendMessage → <who> · <summary>`; a session moves to the top when its turn starts. The hub now stamps turns (`SessionInfo.active_ms`, `Event::Turn.at_ms`), so the order survives a reconnect; older hubs and clients still work. Workspace 1163/1163, lint clean.
- 2026-12-10 01:25 Items 31–37 from the user, in three briefs: `briefs/done/polish-app-tablet.md` (31, 33, 37), `briefs/done/session-running.md` (32, 34, 35) and `briefs/done/self-rename.md` (36).
- 2026-12-10 01:33 Item 36 landed, and item 32 for the plugin (`briefs/done/self-rename.md`, self-compact 0.3.0): a `rename` tool that runs `/rename` at the turn's end, and `context` giving an agent the point where it really compacts. Claude Code reads the windows once, at the session's start, and a definition only lowers them, so Opus agents in sessions started since 12-09 18:01 compact at 217k; whether to keep that is with the user. The plugin was checked in real sessions with a stub model, so no real model has called it yet.
- 2026-12-10 01:59 Items 32, 34 and 35 landed for the mod (0.13.0), the hub and the TUI (474b868..63a46a4, `briefs/done/session-running.md`); the app's part of 34 and 35 follows. An idle session with a background command or monitor reads "tasks running", and lists them and its cron jobs. Agents' compaction points match Claude Code's, checked by letting agents compact. A session that exits with work running now ends at once instead of after 45 s. One test ran `/autocompact`, which Claude Code saved to the user's settings (01:39:55 to 01:40:52, restored; no session started meanwhile): test sessions now have their own config directory and a stub model.
- 2026-12-10 02:08 Items 31, 33 and 37 landed (2f5fa86..8aa3872, `briefs/done/polish-app-tablet.md`, screenshots beside it), checked on the Note20 at the tablet's size too. 31: the chart was drawn before the two columns applied, and the observer compared sizes with its own last drawing, so it skipped the redraw. 33: one decimal everywhere, `<0.1%` under that. 37: the page can't tell the keyboards apart, so `HardwareEnter.kt` notes a device's Enter before the keyboard app has it; checked with a uinput keyboard, the user's own on the tablet is left.
- 2026-12-10 02:30 The app's part of 34 and 35 landed (492cca7..ecff366, screenshots in `briefs/done/session-running/`), checked on the Note20 at phone and tablet size: the state word, a line in the session header, and Running and Scheduled cards on the agents screen. With it fc17dce: since item 33 the TUI's package no longer compiled, because it used the hub's server-only code; the workspace builds every crate with the hub's server in, so only the nix build showed it. 1188 Rust and 33 node tests pass. All of 31–37 are done.
- 2026-12-10 10:04 The user's answer on Opus's compaction point: back to 317k for leads and agents. The 250k Opus window of 12-09 (edb26ae) is removed, so the general 350k applies; sessions take it when they start.
- 2026-12-10 14:16 Items 38 and 39 from the user, landed (3bd6b59, 0de427b). 38: the tmux session is `__ai_claude-hub__` and the typed line ends in `&& exit`; checked with three haiku sessions on a temp hub and tmux server under fish, one ended with a background `sleep` running: no pane left, and the next start made the session again. A claude that fails leaves its pane, now hidden. 39: checked by adding a file to each crate in a copy: app none; notify, tui and usage-app their own package; transcript the TUI; hub also the TUI; usage also the hub and TUI. `Cargo.lock` or the root `Cargo.toml` still rebuild all four. 1188/1188, lint and flake check clean.
- 2026-12-10 21:47 Item 40 from the user, landed (09675a3). Claude Code 2.1.332 keeps these lines as `thinking` blocks whose signature says `narration`; the mod and the history reader dropped all thinking text. Checked with an Opus session on a temp hub, live and resumed, and on the Note20; the installed hub takes the new mod's rows. A tool's output stays folded behind its line.
- 2026-12-11 16:37 Items 41 and 42 from the user, to a worker (`briefs/done/polish-usage-estimate.md`). On the recorded readings a whole-percent step takes 1.00 of modelled usage (sd 0.13–0.18), and the API seems to round up.
- 2026-12-11 16:56 Items 41 and 42 landed (7246a55..0ee7900, `briefs/done/polish-usage-estimate.md`), checked on the Note20 and, for the rest, on a temp hub or a copy of the data; the desktop window not run. The API rounds up (a 15 is above 14, at most 15; 0 until about half a percent), so `current` sits up to one below `percent`. Like for like, the backtest changes by at most 0.03. The scale is still fitted to the rounded-up readings, which shifts it by about 1%.
- 2026-12-22 21:29 The image viewer landed (7fbca1a, `briefs/done/viewer.md`): pinch and double-tap zoom, bounded pan, back and a close button, checked on the Note20 (screenshots in `briefs/done/viewer-shots/`). Save is hidden on Android: it needs a native command to write to Downloads or open the share sheet (left open).
- 2026-12-23 06:38 The leftovers of 28, 29, 31, 37 and `attach` fixed (`briefs/done/polish-leftovers.md`, screenshots in `briefs/done/polish-leftovers-shots/`), the app's checked on the Note20 against a temp hub. Back: Tauri registers its callback only on the process's first activity, so Wry's is on as well. Focus: the WebView moved it to the page's first element whenever it was asked for focus with a physical keyboard in use; turned off, and `asdf` and Enter arrive with Samsung's keyboard and Gboard. A SendMessage shows the result's message, a refused one as failed (TUI too). The desktop usage window scrolls when its content doesn't fit. `queue-files` holds 100 MB at most and drops a file once it is in Downloads; thumbnails keep the image's shape; rows show `3 files`.
