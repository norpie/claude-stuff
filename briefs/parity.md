# App and TUI parity: the gap list

## Where it stands

Survey only (12-13 12:03), from three explorers reading the code of `crates/claude-app/` and
`crates/claude-tui/src/`; nothing was run or changed. Paths below: `app/` is `crates/claude-app/`, `tui/` is
`crates/claude-tui/src/`. Unless noted, the data is already in the protocol and the gap is in drawing it.
Items marked (unsure) were inferred, not traced. No milestone yet; the user picks what to bring over.

## The TUI lacks

### Status words and marks
1. **Agent waiting on a shell** (status `waiting`, turn over, command still running) looks like a plain idle
   agent: muted `●` in the tree (`tui/agents_ui.rs:28-33,72-90`); the app prints the status word
   (`app/ui/app.js:41-44`, `app/ui/agents.js:137`).
2. **Idle lead with tasks or agents running**: the prompt footer says `main · idle` (`tui/session_ui.rs:1131-1135`,
   uses `info.busy` only); the Running/Scheduled column folds away under 114 cells (`WIDE`, `:60`). The tree's
   main node gets a muted dot when only tasks run (`tui/agents_ui.rs:61-71`). App: "agents working" / "tasks
   running" plus a one-line task strip in the header at any width (`app/ui/app.js:33-38,268-285`).
3. **Per-agent state word** (working, done, failed, killed): marks only; failed and killed share red
   (`tui/board.rs:366`). With an agent open, the header still shows the session's state
   (`tui/session_ui.rs:1908`); the app swaps in the agent's (`app/ui/app.js:242-247`).
4. **Unreachable hub**: "stale" and `HH:MM` only, no date, raw error text, "connected" without the address
   (`tui/ui.rs:60,74-95`); app says "unreachable since", dated when not today, address shown.

### Board
5. **Agents on a session row**: `SessionRow.agents` is computed (`tui/board.rs:193`) and never drawn.
6. **Ended sessions** are only counted and can't be opened from the board (`tui/board.rs:185-188`); away ones
   carry `○` with no word. App: an "Ended or away (N)" section with times (`app/ui/app.js:140-170`).
7. **Row content**: one label, mark, machine tag; no branch beside a name, question count, times.
8. **Order**: no tier for stale-hub sessions; the app puts reachable hubs first (`app/src/hubs.rs:1704-1722`).
9. **Starts on the board** (starting, trust prompt, failed): none; the app shows cards for 10 min
   (`app/ui/app.js:120-138`).
10. **Inbox rows** lack branch, name, agent description, "+N more" (`InboxRow.questions` unused), "sending…",
    stale dimming (`tui/inbox_ui.rs:38-66`).

### Agents and context
11. **Per-agent figures in the tree**: no model, run time, output tokens, context bar or plan share on the rows;
    only the selected node's context/plan as text (`tui/usage_text.rs:280-319`). `AgentInfo.model`,
    `started_ms`, `usage`, `ended_ms` unread. Lead's model and run time also missing.
12. **Context meter**: text with no warn/crit colouring (app: 80% / 95%, `app/ui/agents.js:40-58`).
13. **Done group**: every ended agent goes flat under `N done`, so a finished parent with live children loses
    its place (`tui/agents_ui.rs:72-135`); the app keeps nesting (`app/ui/agents.js:160-190`).
14. **Running/Scheduled entries** are cut to the column, first 5 only, no way to read a full command
    (`tui/running_ui.rs:14,79-130`); the app expands on tap.

### Transcript and prompt
15. **Open an agent's transcript from its Agent/Report/speaker row**: Enter does nothing
    (`tui/transcript_pane.rs:98-108`); app has "Open its transcript ›" (`app/ui/transcript.js:554,565`).
16. **Images in tool results and `[Image: path]` prompt lines**: ignored / printed raw (`tui/render.rs:530,552`);
    `Want::ToolImage`/`Want::Image` exist. Needs a terminal graphics protocol or a chip.
17. **Sending images**: always `images: Vec::new()` (`tui/prompt_ui.rs:170`). Would need a path attach or
    clipboard read.
18. **Question option previews**: dropped (`tui/session_ui.rs:2120`); `QuestionOption.preview` exists.
19. **Result text of an unanswered question row** (`it.result`): dropped (`tui/render.rs:677-684`).
20. **"New below ↓"** when items arrive while scrolled up: only `line N/total` (`tui/session_ui.rs:1093-1115`).
21. **Older-history failure** shown as a raw reason (`tui/session_ui.rs:1072-1090`); app words it, with Try again.
22. **"from" label** on own prompts probably reads `from tui@host`; `Via.mine` ignored (`tui/render.rs:519-523`)
    (unsure).
23. **Stop** has no confirm (`tui/session_ui.rs:1343`); **End** isn't gated on the hub's `stop` feature.
24. **"End + new"** (stop, then start in the same folder): missing (app `transcript.js:1225-1235`).

### Queue
25. **Teaser** shows one item, no first body line or "updated" mark (`tui/side_ui.rs:267-302`); app shows 5.
26. **History rows** don't say how they ended (answered "x", done by, seen) outside the dialog.
27. **Links** in items are plain text, not openable (`tui/queue_ui.rs:733-739`).
28. **"Start a session there"** when no session of the project is live: text only
    (`tui/queue_ui.rs:184-189`); `Starter::begin_at` exists.
29. **`QueueOpened`** sent only when the queue screen opens, not while the teaser is on screen (unsure if it
    matters).

### Start, git, usage
30. **Start progress**: one line per start, raw codes like `failed: tmux_failed` (`tui/start_ui.rs:156-166`);
    app has a step screen with pane output and trust-prompt wording, reasons in words (`app/ui/start.js:13-36,419-478`).
31. **Model when resuming**: always the hub default (`tui/projects_ui.rs:289-296` passes `None`).
32. **Agent descriptions** in the start form: name only (`tui/start_ui.rs:829-833`).
33. **Git commit view**: no parents, refs or "more files" (`files_cut` unread) (`tui/git_ui.rs:936-997`).
34. **Git feature gate**: opens anyway and times out after 20 s (`tui/git_ui.rs:207-224`).
35. **Git refresh**: reopening shows the old status/commit/diff until `r` (`tui/requests.rs:35-52`) (unsure).
36. **Diff**: no wrap toggle.
37. **Usage chart and history**: none, though `Shown.view.history` arrives; no projects, pace card, even-pace
    mark or "left out of the forecast" note (`app/ui/usage.js:81-87,227,273-629`).

### Notifications
38. **No alert of any kind** when a notification arrives (no bell, toast, or count in the sidebar); the `N`
    screen has to be opened.

## The app lacks

39. **Project headings** on the board, foldable (`tui/side_ui.rs:149-170`); the app repeats the name per card.
40. **A waiting-on-question state** for a session (TUI: own state and colour, `tui/board.rs:376-398`).
41. **Agent tree beside the transcript** (app: a separate screen).
42. **Tool-call runs** folded into one row (`tui/transcript_pane.rs:60-86`).
43. **Answered questions** with every option listed (`tui/render.rs:350-377`).
44. **A notices list** (TUI's `N` screen); the app has only the Android shade.
45. **Reconnect** button (TUI `r` and "Reconnect all").
46. **Editable device name** when pairing.
47. **Queue**: default option preselected when answering (app only prints it).
48. **Git**: folder path shown; old and new line numbers in diffs.
49. **Usage**: sessions by share of the week; forecast spread, daily budget, "could run out"
    (`tui/usage_text.rs:123-147`).
50. **/clear** as a control (TUI `C`); the app needs it typed.

## Different by design, left as is

Navigation (hash routes and swipes vs overlays, keys and palette), copy, newline/send keys, all-accounts on
one screen vs tabs. Phone-only: Android notifications and their buttons, quiet hours, the service, dictation, QR.
Terminal-only: palette, key help, `claude-tui pair`/`hubs`, directory lock, `CLAUDE_TUI_LOG`.

## Neither has

Abort for an agent (protocol `Abort` is main-only); agent cwd/worktree, `name`/`label` on board or tree;
watched sessions marked on the board; followable links in transcript Markdown.
