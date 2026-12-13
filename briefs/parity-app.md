# Brief: the app's side of parity (`parity` stage 7)

Role: worker. Branch: `worktree-parity-app` from `main`. Files it may touch: `crates/claude-app/` (its `ui/`,
`src/` and tests). Running at the same time: stage 5 (`crates/claude-tui/src/usage_ui.rs`, `usage_text.rs`); don't
touch `crates/claude-tui/`. A change to `crates/claude-hub` (the protocol) goes past the lead first: the plan's
decision 4 is no protocol changes unless an item needs one.

## Where it stands

Done (14:58). Items 39, 40, 42, 43, 45–50 built (steps 1–5 and one fix commit) and seen on the Note20 in two
passes; 41 and 44 written up as by design (Findings), for the plan's "Left open". Screens in
`briefs/parity-app-shots/`. Open: see "Left open" at the end of Findings.

## The symptom

`briefs/parity.md` items 39–50 (file:line on the TUI's side there): project headings on the board, a
waiting-on-question state, the agent tree beside the transcript, folded tool-call runs, answered questions with
every option, a notices list, reconnect, an editable device name when pairing, the queue's default option
preselected, git's folder path and old/new line numbers, usage's session shares, spread, daily budget and "could
run out", and /clear as a control.

Some may not suit a phone (41, the tree beside the transcript, on a narrow screen; 44, a notices list next to
the Android shade). For each, decide whether it belongs on the phone; if not, write up why, and it goes under
the plan's "Left open" as by design.

## What a good answer looks like

Each item does on the phone what the TUI does, in the app's style, or is written up as by design with the reason.
Tests where the app has them. Every change is checked on the test phone (the Note20) under
`workflow-lock --need note20` before reporting, with screenshots in the brief's findings; never the user's own
devices. Lint and tests pass; `workflow-land --check` before reporting.

## Steps

Paths are under `crates/claude-app/`. Each step ends with its check passing and a commit (lint first when
`src/` or `tests/*.rs` changed). JS tests: `node --test crates/claude-app/tests/*.mjs` (all must pass; the bare directory fails on Node 22).

1. **Board: project headings and the waiting state** (items 39, 40). Files: `ui/app.js`, `ui/style.css`,
   new `ui/board.js` + `tests/board.test.mjs`, `ui/index.html` (script tag before `app.js`).
   - `board.js` (pattern of `running.js`: an IIFE `Board`, no DOM beyond `h`): `groups(sessions)` → the running
     (not `gone`) sessions grouped by `s.project`, groups in order of their first session, sessions in board
     order; `waiting(s, inbox)` → true when the session is live, connected, not ended and has an inbox entry
     (`hub_id` and `session_id` match).
   - `sessionState(s)` in `app.js`: after the ended/stale/away checks, `["waiting", "waiting"]` when
     `Board.waiting(s, board.inbox)`, before busy. The transcript header picks it up through `sessionState`.
     CSS `.state.waiting` in `--warn` (text and dot, no animation).
   - `renderBoard`: each group gets a heading button `▾ <project>  <count>` (`▸` folded; class `b-head`,
     full width, muted small caps like other card heads), its cards under it unless folded. Folded projects
     persist in `localStorage["board.folded"]` (JSON array of names); a folded heading whose sessions include a
     waiting one shows a `waiting` tag in the heading. Under a heading a card drops the project name: its top
     line's title is the branch (or `no branch`), the branch span beside it is dropped; the rest of the card is
     unchanged. Starts stay above the groups; "Ended or away (N)" stays flat with project names on its cards.
   - Check: `tests/board.test.mjs` (grouping order, waiting true/false for ended, away, stale, other
     session's question); node tests pass.
2. **Transcript: folded tool runs, answered questions, /clear** (items 42, 43, 50). Files: `ui/transcript.js`,
   `ui/index.html`, `ui/style.css`, new `ui/runs.js` + `tests/runs.test.mjs`.
   - `runs.js`: `Runs.rows(items, open)` → the display list: each maximal run of 2+ consecutive `kind ===
     "tool"` items becomes a synthetic row `{ kind: "run", id: "run:<first tool id>", tools: [...], open }`,
     followed by its tools only when open. `open` is a `Map(runId → bool)`; a run not in it is open when it is
     the last row of the transcript (as the TUI: `transcript_pane.rs` `at + 1 == count`), else folded.
     `Runs.label(tools)` → `N tool calls · Read ×2 · Bash ×1` (names in first-seen order); `Runs.running(tools)`
     → any tool's `state === "running"`.
   - `transcript.js`: keep the hub's items in `raw` (all of `apply`'s splicing works on `raw`), and set the
     virtual list's `items = Runs.rows(raw, runOpen)` after each apply and on a run toggle. Heights move to a
     `Map(id → px)` (measured, else `estimate`), rebuilt into the `heights` array whenever `items` is rebuilt,
     so folding doesn't lose measurements. Pins (`pin.id`), `seekTarget` and `nodes` already go by id; make
     sure the pinned index is found again by id after the rebuild (fall back to no pin). A `run` row's node: a
     button row `▸`/`▾`, a running dot (`.working i`) when folded and any tool runs, the label in the tool
     colour; tap toggles `runOpen` and rebuilds; estimate 38. The node cache must rebuild a run row when its
     tools or open state change (compare a signature, not object identity). Tools under an open run get
     class `in-run` (indented 12 px).
   - Answered/closed questions (`questionNode`, `!open`): each question shows its header (if any), the text,
     then every option as a muted line `• label — description`; the chosen one(s) (in `it.answers[q]`, split on
     `, ` for multi-select) marked `on` (ink colour, a ✓ in place of •). An answer matching no option stays as
     the `→ answer` line. Keep `q-by`, result and sent lines.
   - /clear: a header button `Clear` (`#t-clear-btn`, beside `#t-end-btn`, same look), shown under the same
     conditions as End but needing no `stop` feature (main conversation, live, connected, not ended). It opens
     a confirm like End's (`#t-clear-confirm`: "Clear the conversation?" Keep / Clear); Clear sends
     `send({ type: "prompt", text: "/clear", images: [] })` (match the shape the composer's send uses).
     Opening one confirm closes the other.
   - Check: `tests/runs.test.mjs` (runs of 1 not grouped; 2+ grouped; last run open by default, others folded;
     map overrides; label counts); node tests pass.
3. **Machines and pairing** (items 45, 46). Files: `src/lib.rs`, `src/hubs.rs`, `tests/hubs.rs`, `ui/app.js`,
   `ui/index.html`, `ui/style.css`.
   - `reconnect` command takes `hub_id: Option<String>`: one hub's `kick`, or every hub's when None
     (existing callers pass nothing). `Hubs::reconnect_one(&self, hub_id)`.
   - Machines card: a `Reconnect` text button on each hub row whose state isn't `connected` (taps call
     `reconnect` with its id; the row's status shows `connecting…` on its own once the hub reports it), and a
     `Reconnect all` text button in the card head when any hub isn't connected.
   - Pairing: a `device_name` command returning `hubs::device_name()`; `pair` takes `name: Option<String>`
     (trimmed; empty or None uses the default) and passes it to `Hubs::pair(payload, name)`. The pair screen
     gets a labelled input `#pair-name` ("This device's name") above Pair, filled from `device_name` when the
     screen opens and empty; scanning pairs with it too.
   - Check: a test in `tests/hubs.rs` that pairs with a given name and finds it in the hub's client list (if
     the test hub's API exposes the list; else one that pairs with `Some("")` and still connects); lint and
     `cargo nextest run -p claude-app` pass.
4. **Queue default and git** (items 47, 48). Files: `ui/queue.js`, `ui/git.js`, `ui/index.html`, `ui/style.css`.
   - Queue answer form: the option equal to `it.default` gets class `is-default` (accent border and a small
     `default` tag inside the button) and is the first focus; when `it.default` matches no option and the
     draft is empty, the textarea starts with the default text. The `Default: …` line stays.
   - Git log: under the title, the folder (`folder` of the `git_log` reply) as a muted line (`#gl-folder`),
     shown when known; the commit and diff screens show it too when the log has it.
   - Diff: two number columns, old (`l.old`) and new (`l.new`), each blank when null and for hunk/note
     rows; widths from the largest number (CSS `ch`); kept on wrap (the text wraps under its own column).
   - Check: node tests pass; by eye on the phone in step 6.
5. **Usage: spread, budget, could run out, sessions by share** (item 49). Files: `ui/usage.js`,
   `ui/index.html`, `ui/style.css`.
   - Pace card (`renderFacts`, weekly all): `Expected` reads `100% <when>` or `<pct> at reset` followed by
     ` ± <spread>` when `f.spread` is a number (one decimal, as the TUI); a `Could run out <when>` fact when
     there's no `crosses_at` but there is `upper_crosses_at`; `Daily budget` `<pct> a day` when
     `f.daily_budget` is a number.
   - Each limit row (`limitRow`): a muted line under it with the same words as the TUI's `forecast_line`
     (`usage_text.rs`): `expected X at reset ± s · runs out <when> | could run out <when> · budget X a day`
     (the `at this pace` part is already in Pace, leave it out), only for a projected forecast.
   - A `Sessions by share of the week` card after Projects (`#u-sessions`): every board session with a
     `spend`, largest `spend.total.all` first; each row project, name or branch, machine, and three figures
     `own`, `total`, `Fable` (`fmtShare`; Fable from `spend.total.scoped` model `Fable`, blank when none);
     a tap opens its transcript. Reads `board.sessions` (global in `app.js`), redrawn on `Usage.tick()`. The
     sessions show for every account tab (the hub sends no account per session); "No sessions with a share
     yet." when none.
   - Check: node tests pass; by eye on the phone in step 6.
6. **Checks on the Note20** (me): build the APK, install on the Note20 under `workflow-lock --need note20`,
   a test hub with fixture sessions, screenshots of each item into `briefs/parity-app-shots/`, findings below.

Items 41 and 44 are by design (Findings). Steps 1–5 go to one `coder`, resumed per step (they write code to a
spec); step 6 stays with me (runs on the device and reading results).

## Findings

- **41, the agent tree beside the transcript: by design.** A phone is 360–410 px wide; a tree column would
  leave the transcript too narrow to read. The app has the tree one tap away (the header's agent button) and
  a swipe back, the running agents on each board card, and from 720 px wide home stays beside every screen as
  a side pane, which is where the tablet shows the board's agents next to the transcript.
- **44, a notices list: by design.** The TUI's `N` screen stands in for a notification shade a terminal
  lacks. On the phone the Android shade is that list, with answer buttons and grouping, and the app's
  "Waiting on you" card and the review queue list what's still open. A second list in the app would show
  the same posts with no actions the shade lacks.
- **Step 1 done (1f62ab6, 14:40)**: `ui/board.js` (`Board.groups`, `Board.waiting`), headings `b-head` folded
  in `localStorage["board.folded"]`, `.state.waiting`; 39 node tests pass. Not yet on the phone.
- **Phone test procedure** (from past briefs: `app-s4-start.md:95-102`, `polish-sessions.md:46-49`,
  `queue-git-followups.md:200-233`): APK `nix develop .#android -c claude-app-apk` (outside the lock), install
  `ANDROID_SERIAL=<serial> nix develop .#android -c claude-app-install` (keeps pairing). Temp hub from this
  branch's debug build `claude-hub serve --mod-socket /tmp/pa/mod.sock --state-dir /tmp/pa/state --listen
  0.0.0.0:<port> --config /tmp/pa/config.toml`, `adb reverse tcp:<port> tcp:<port>`, pair by `adb shell input
  text` (a dummy `z=0` first after `?`; the keyboard may add a space after `?`). Haiku sessions in a tmux
  server of its own, a wrapper setting `CLAUDE_HUB_SOCKET` with a no-op `claude-notify` first on PATH,
  `--plugin-dir <worktree>/plugins/hub --settings '{"enabledPlugins":{"hub@claude-stuff":false},"remoteControlAtStartup":false}'`.
  Screens `adb exec-out screencap -p`, taps from `uiautomator dump`. Record `screen_off_timeout` and DND before
  changing; clean up `adb reverse`, the hub and tmux by PID, and test folders under `~/.claude/projects/`.
- **Steps 2–5 done** (coder, reviewed by diff): 54f1eee transcript (`ui/runs.js`; `raw` vs display `items`,
  heights by id in `measured`; "new below" counts raw items; Clear button and confirm), f73e468 machines and
  pairing (`reconnect_one`, `pair(.., name)`, `device_name`; test `pairing_lists_the_device_under_the_given_name`
  against `/admin/clients`; 88 claude-app tests pass), 9cedd05 queue default (`is-default`, focus once) and
  git (folder from the open log only; `dl-old`/`dl-new` columns), fc364e6 usage (`ui/forecast.js`,
  `Board.byShare`, `#u-sessions`). 52 node tests pass. No hub/protocol change.
- **Test rig (15:00)**: hub `/tmp/pa/bin/claude-hub-pa` (copy of this branch's debug build), PID in
  `/tmp/pa/hub.pid`, port 47961 on 127.0.0.1, config `/tmp/pa/config.toml`; tmux server `/tmp/pa/tmux.sock`
  (PID `/tmp/pa/tmux.pid`), windows 1 `alpha` (main), 2 `alpha` worktree `feat`, 3 `beta`; 1 and 3 left on an
  AskUserQuestion (colour, fruits) after four Bash calls. Note20 is `R5CN807MWEY` (USB); `192.168.1.97` on adb
  is the user's tablet, not touched.
- **Phone pass 1 (14:51–14:53, APK at fc364e6)**, Note20 settings read: `screen_off_timeout` 600000, `zen_mode`
  1 (neither changed). Seen working: pairing as "note20-test" (the hub's `/admin/clients` lists that name),
  Reconnect and Reconnect all on the unreachable old hub `narr`, project headings and `waiting` on the board
  and in the transcript header, "4 tool calls · Bash ×4" folded and opened, an answer from the phone, Clear
  sending `/clear` (the session ended with `cleared` and the new one opened), the git folder line and the
  diff's two number columns, the forecast line under each limit, Pace's spread and daily budget, the
  sessions-by-share card, the queue's `default` option and a free-text default prefilled. Found:
  1. the project heading `b-head` draws as a grey filled button with dim text (button defaults not reset);
  2. answered questions draw on an orange fill with the unchosen options unreadable: the transcript's
     `.q-done` block takes the queue's `.q-done` (Done button) style;
  3. Clear has End's red outline, though it destroys nothing;
  4. the run row's chevron is tiny;
  5. `Reconnect all` floats mid-head between "Machines" and "Pair";
  6. the sessions card prints a bare "Fable" label when there is no Fable share, and the figures don't line
     up between rows.
- **Fixed in b8d298b (coder), phone pass 2 (14:55–14:57, APK at b8d298b)**: all six look right: plain
  headings with a `WAITING` tag on folded beta, answered options readable with ✓ on Red and Pear (answered
  from the phone), Clear in a neutral outline, Reconnect all beside Pair, the sessions card in columns
  without an empty Fable. Screens: `briefs/parity-app-shots/1-…9-*.webp`.
- **Clean-up (14:58)**: the app's pa-test pairing removed on the phone, `adb reverse` removed, the hub
  (PID 2939561; the saved 2939559 was its launching shell) and the tmux server stopped, test folders
  `~/.claude/projects/-tmp-pa-root-{alpha,beta}` deleted, Note20 settings unchanged (600000, zen 1). The
  coder's worktree and branch removed.

### Left open

- **Answered questions after an app restart** show every option unmarked plus the tool's result text: the
  hub's history carries no `answers`, only the result (`t3`, 14:56). The TUI gets the same data. Parsing the
  result text would fix both; not done (it is Claude Code's wording, not a format).
- **Reconnect on one hub** was tapped on the phone, but for a hub that stays unreachable nothing visible
  changes (the status line keeps its wording); the kick is covered by
  `pairing_lists_the_device_under_the_given_name` in `tests/hubs.rs`.
- **Seen in passing, not from this stage**: with no hubs' questions and the queue emptied by removing a hub,
  "Waiting on you" shows an empty card without "No open questions." until the next board; the "cleared"
  command line says "from note20-test" rather than "from this phone" after a reinstall. An old test hub
  `narr` (unreachable) is still paired on the Note20; it was there before this stage and was left alone.
