# Brief: `polish` items 14, 20–22: repeats, unreachable hubs, sent commands, collapsing done agents

Role: worker. Branch: `worktree-polish-app` from `main`. Files it may touch: `crates/claude-app/` (not
`gen/`). Another worker (`polish-hub`) changes the hub and mod and later the app's other files; if you need a
hub change, message the lead instead of making it. Not `docs/code.md`, `STATUS.md`, `plans/` or other
briefs: list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

From `plans/polish.md` items 14 and 20–22; decision 2 holds (no hint prose, states by look).

14. **A repeated message shows once.** Sending the same text twice in a row shows one prompt in the
    transcript (open in `briefs/done/polish-agents2.md`). Find whether the app's dedupe (the queued-row
    handling from item 8, or the transcript merge) drops it, and show both.
20. **A hub that can't be reached shows it.** When a hub drops or can't be reached, the board shows its last
    sessions as if live. Show by look which hub is unreachable and since when, and mark its sessions as
    stale; it clears when the hub is back. Check both machines' hubs being paired: one down, one up.
21. **Sent commands read as what they do.** A sent `/compact` shows as the raw `/compact` (and Claude Code's
    command rows as their tag text). Show it as an event: "Requested compaction", with its argument if any;
    the same for the other common commands (`/clear`, `/model`, `/resume` and the rest the `/` menu offers),
    and a plain fallback for unknown ones. Look at how command rows appear in a real transcript
    (`~/.claude/projects/-home-norpie-repos-claude/*.jsonl`, read-only) and in `crates/claude-hub`'s fixtures.
22. **Collapse finished agents.** In the agent tree, a first-level subagent that is done, with all its own
    subagents done, can be collapsed to one line; a running one never is. Choose whether finished ones start
    collapsed and say why in Findings.

## The evidence

`docs/code.md` (the app section), `briefs/done/polish-agents.md` and `polish-agents2.md` (the tree, states,
speakers, navigation), `briefs/done/polish-quick.md` (item 8, the queued row), `briefs/done/app-s2-*` (the
board and connections).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions. Two temp
  hubs cover item 20.
- **The test phone** is the Note20 on USB, `ANDROID_SERIAL=R5CN807MWEY` on every adb command,
  `claude-app-install` included. Never the S24. Take `flock /tmp/note20.lock` for one check and give it back
  between checks; another worker shares it. Pair it only with your temp hubs and unpair at the end.
  Screenshots with `adb exec-out screencap -p`, kept in `/tmp/polish-app/`, not the repo.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

On the Note20 against temp hubs: "hi" sent twice shows twice; a stopped hub shows as unreachable with its
sessions stale, and recovers when it's back; `/compact` sent from the app reads as a compaction request; a
finished first-level agent with finished children collapses. Tests where the app has them. Lint and all tests
pass. Findings: the cause of 14, screenshot paths, lines for `docs/code.md`, what is left open.

## Steps

Written 18:08. Every step: lint and `nix develop -c cargo nextest run -p claude-app` pass before its commit;
one commit per step (Conventional Commits, scope `app`). Paths are under `crates/claude-app/`.

1. **Sent commands read as what they do (21).** Files: `src/slash.rs` (new), `src/lib.rs` (the `mod`),
   `src/transcript.rs`, `src/commands.rs`, `ui/transcript.js`, `ui/style.css`.
   - `slash.rs`: `parse(text) -> Option<(name, args)>` for a typed command line: trimmed text starting with
     `/`, a name of `[a-z0-9:_-]+` (lowercase first char) ending at whitespace or the text's end, the rest
     trimmed as args (`/home/x`, `/ x`, `/Tmp` are not commands). `describe(name, args) -> String`, the event
     text: `compact` "Requested compaction", `clear` "Cleared the conversation", `model` "Changed the model"
     (with args "Changed the model to <args>"), `resume` "Resumed a session" / "Resumed <args>", `rename`
     "Renamed the session" / "Renamed the session to <args>", `context` "Showed the context", `cost` and
     `usage` "Showed the usage", `status` "Showed the status", `help` "Showed the help", `init` "Requested a
     CLAUDE.md", `review` "Requested a review", `security-review` "Requested a security review", `memory`
     "Opened the memory files", `config` "Opened the settings", `agents` "Opened the agents", `mcp` "Opened
     the MCP servers", `hooks` "Opened the hooks", `permissions` "Opened the permissions", `plugin` "Opened
     the plugins", `reload-plugins` "Reloaded the plugins", `reload-skills` "Reloaded the skills", `export`
     "Exported the conversation", `rewind` "Rewound the conversation", `add-dir` "Added a directory",
     `output-style` "Changed the output style", `todos` "Showed the todos", `doctor` "Ran the checks",
     `exit`/`quit` "Ended the session", `login` "Logged in", `logout` "Logged out". Any other name: "Ran
     /<name>". Where the entry has no form with args, non-empty args go after ": ". Unit tests for both.
   - `transcript.rs`: a new `Item::Slash { id, at_ms, line, text, via }` (`line` the typed line `/name args`,
     `text` from `describe`, `via` as on `Prompt`, skipped when none). A user row with `<command-name>` tags
     (today a `Notice` with the line) and a user row whose whole trimmed text parses as one command line
     (the hub's history turns command records into the typed line) both become `Slash`. `at_ms`/`id` as the
     other arms; `Item::id`/`at_ms` and the rest of the matches extended. A test for each form, from a row as
     the fixture `tests/fixtures/session.jsonl` has it (door `command`, the tags) and the typed form.
   - `commands.rs`: `place` lets a heard, unrefused prompt command whose text parses as a command line mark
     the first `Slash` after its place with the same `line` (as it marks `Prompt` rows today). `Item::Command`
     gains `slash: Option<String>` (the `describe` text when a prompt's text parses; skipped when none). Test:
     `/compact keep notes` sent, then its row: one `Slash` with `via`; without the row, a `Command` with
     `slash` "Requested compaction: keep notes".
   - `ui/transcript.js`: `slash` items render as an event line (the notice's look, a small `/` glyph or the
     accent dot, the `text`, the clock, ` · from this phone` / `from <device>` when `via`); the long-press or
     tap shows nothing extra. A `command` item with `slash` renders as the same event line followed by its
     state (as the abort line does) instead of a prompt bubble. `estimate` for `slash`: 34; for a command with
     `slash`: 40. No explanatory prose.
   Check: the unit tests above pass; a `/compact` command placed before and after its row in a test gives one
   item. Done 18:09, `c8f8294` (coder; also `board.rs`'s test match; the plain typed form becomes `Slash`
   only in the main conversation, so an agent's message starting `/word` stays a prompt).
2. **A hub that can't be reached shows it (20).** Files: `src/hubs.rs`, `tests/hubs.rs`, `ui/app.js`,
   `ui/agents.js` (only if `sessionState`'s change needs it), `ui/style.css`.
   - `Hub` gains `down_since_ms: Option<u64>`: set to now on `Update::Disconnected`/`Refused` when it is
     None, cleared on `Update::Connected`; a retry doesn't move it. `HubView` gains `down_since_ms`
     (serialized, null when up). Sessions already carry `live` (the hub is connected).
   - `ui/app.js`: `sessionState(s)`: a session that hasn't ended and isn't `live` is `["stale", "stale"]`
     (checked before `connected`), so the board card, the transcript header and the tree all show it. The
     card's meta drops "hub offline, may be out of date" for `unreachable since <clock>` (the hub's
     `down_since_ms`, `clock` from `transcript.js`, or a date if not today); the transcript header's sub
     "hub offline" becomes the same. Stale sessions stay in the running list, after the live ones.
     `hubStatus` for `disconnected`: `unreachable since <clock> · <error>`; `refused` unchanged. The
     `.state.stale` badge: grey dot, muted text; the card's `.stale` dimming stays.
   - Test in `tests/hubs.rs` (beside `pair_see_sessions_and_reconnect`): two hubs paired, one stopped: its
     `HubView` has `down_since_ms` set and its sessions `live` false while the other's stay live; it restarts
     on the same address and state dir: `down_since_ms` back to None and its sessions live.
   Check: that test. Done 18:12, `45f1bee` (coder; `Refused` sets the time too but only `disconnected` shows
   it; live sessions sort before stale ones in `Hubs::view`).
3. **Collapse finished agents (22).** Files: `ui/agents.js`, `ui/style.css`.
   - A first-level agent of `s.tree` that isn't running and has no running descendant is collapsible. Shown
     collapsed: its `ag-top` line alone (no `ag-sub`, no children), with a count `+N` of its descendants when
     N > 0. A toggle button (a chevron, its own tap target at the row's left, not the row's open-tap) expands
     and collapses it. Finished ones start collapsed; ids the user expanded are kept in a `Set` for the app's
     life, so a re-render keeps them open. A running agent, or one with a running descendant, is never
     collapsed and has no toggle.
   - The board card's `agentList` is unchanged.
   Check: no Rust; `node --check ui/agents.js`; the lint and tests still pass; looked at on the phone in step 5.
   Done 18:14, `5795207` (coder; `+N` counts descendants at every depth).
4. **A repeated message shows once (14).** Files: `src/transcript.rs`. Cause in Findings. In `items`/
   `user_items`, `queued` becomes counts (`HashMap<String, usize>`): a `queue` row adds one to its key and
   shows; a later row of another door with a count above 0 takes one off and is left out (it is that queue
   row's delivered copy); otherwise it shows. The same for messages between agents, keyed by (from, body):
   the bare `<agent-message` queue row counts, the delivered wrapper takes one off. Tests: two queue rows
   "plum" then two delivered "plum" give two prompts; a queue row "plum", its delivered copy, then a later
   prompt-door "plum" give two; two idle prompt rows "hi" give two; the existing agent-message tests still
   pass (one message shown once; the same message sent twice, each queued then delivered, shows twice).
   Check: those tests. Done 18:16, `b66ffbf` (coder; a `<task-notification>` keeps the old rule, any repeat
   dropped: Claude Code files a delivered notification as a second `queue` row (fixture `session.jsonl`, seq
   38/50 and 45/51), and each holds its own task id, so a repeat is always a copy).
5. **On the Note20** (mine): two temp hubs, the four checks from "What a good answer looks like",
   screenshots in `/tmp/polish-app/`.
   Done 18:22 (Findings, "On the Note20").

Built by: a `coder` for steps 1 to 4 (four steps that write code, per my definition); the probe for 14 and
step 5 stay with me.

## Findings

### 14: the cause (probe 18:10 to 18:20)

Temp hub `pa-alpha` (`/tmp/polish-app/a`, main's `claude-hub` binary, `127.0.0.1:47961`), `claude-hub watch
--json` paired (`/tmp/polish-app/a/watch.log`, summarised by `/tmp/polish-app/sum.py`), a haiku session in tmux
(`/tmp/polish-app/tmux.sock`) with this worktree's mod and `hub@claude-stuff` off.

- Sent through the hub (as the app does), idle or while a turn ran: no `queue` rows. The mod holds the
  prompt (`queued` command state) and Claude Code files each one as its own `prompt`-door row with its own
  uuid when the turn ends (seq 36/37: two `pear` rows). `Commands::place` marks each with a different
  command, so the app shows both.
- Typed in the terminal while a turn ran: two `queue`-door rows `plum` (seq 48/49), then two `prompt`-door
  rows `plum` (54/55). `user_items` (`src/transcript.rs`) keeps a set `queued` of queue-row texts: the first
  queue row goes in and shows, the second finds its text there and is dropped, and both delivered rows are
  dropped too. One `plum` shows. The set is also never emptied, so once a text has been queued, every later
  row with that text in the conversation is dropped, however it was sent. Messages between agents have the
  same set keyed by (from, body).
- Fix: count queue rows per text and let each delivered row take one off (step 4).

### On the Note20 (18:17 to 18:22)

APK from `2269b9e` (built 18:17), Note20 on USB, temp hubs `pa-alpha` (`127.0.0.1:47961`) and `pa-beta`
(`127.0.0.1:47962`) through `adb reverse`, each with a haiku session, paired by typing the payload (the
keyboard's space after `?` deleted with key events). Screenshots in `/tmp/polish-app/` (`-s.png` the scaled
copies):

- 20: `pa-beta`'s hub stopped: the pill reads "1 of 2 live", `scratch-b` dims with a grey `stale` badge and
  "pa-beta · unreachable since 18:19", the machine line "unreachable since 18:19 · no address answered ..."
  (`s09-b-down.png`); `pa-alpha` stays live. Restarted on the same state dir and port, all live again within
  15 s (`s10-b-back.png`).
- 14: `pear` twice through the hub while a turn ran, `plum` twice typed in the terminal while a turn ran (the
  case that showed once), and `hi` twice from the phone: each shows twice (`s13-tr-up.png`, `s14.png`,
  `s16-hi.png`).
- 21: `/compact` sent from the phone reads "/ Requested compaction 18:21 · from this phone" as one line, no
  bubble (`s18-sent.png`); the session compacted.
- 22: the tree shows the finished `general-purpose` agent folded to one line with `+1` (`s20-tree.png`); the
  chevron opens it with its finished child (`s21-tree-open.png`). A running agent wasn't seen in the tree in
  this run (the rule is a one-line check in `agents.js`).
- Both hubs removed in the app afterwards (`s25.png`), the `adb reverse` ports removed, hubs, sessions and
  `watch` stopped, `~/.claude/projects/-tmp-polish-app-scratch` deleted.

Tests: lint clean, `cargo nextest run --workspace` 558 passed, 0 skipped (18:17, at `2269b9e`).

### Decisions

- Finished first-level agents start folded: the tree is for seeing what runs now and what each agent cost;
  finished ones folded keep the running ones near the top, and their figures are one tap away.
- Stale sessions stay in the running list, after the live ones, instead of moving to "Ended or away": the
  hub being unreachable says nothing about whether the session still runs.
- A typed line (`/word args`) in an agent's conversation stays a prompt; only the main conversation turns it
  into an event, since agents' prompts come from other agents.

### For `docs/code.md` (the lead adds these)

- `src/slash.rs`: typed command lines (`parse`, `line`) and their event text (`describe`, a table of the
  `/` menu's built-ins, "Ran /<name>" otherwise).
- `src/transcript.rs`: `Item::Slash` (a command row or a typed `/name args` line in the main conversation,
  with `via` once a sent command marks it); queue rows counted per text, each delivered copy taking one off
  (`shows`), a `<task-notification>` repeat always dropped.
- `src/commands.rs`: `place` also marks a `Slash` row; `Item::Command.slash` the event text of a prompt that
  is a command line.
- `src/hubs.rs`: `HubView.down_since_ms` (first failure since the last connection); live sessions sort before
  stale ones.
- `ui/app.js`: `sessionState` gives `stale` for a session whose hub is unreachable; `since`, `unreachable`.
  `ui/agents.js`: finished first-level agents fold to one line (`expanded` holds the ones opened).

### Left open

- After `/compact` the app shows the request but no "Compacted" line and the lead's context meter stayed at
  21.3k: the live feed had only the `/compact` row (seq 127). Whether the mod sends the compaction's summary
  row and new context is the hub side's question.
- A queue row whose delivered copy never comes (the queue cleared by an abort) leaves its count, so the next
  identical prompt in that conversation is hidden once.
- The plain typed form `/word` in the main conversation is taken for a command even when someone typed it as
  text (`/tmp is full` reads "Ran /tmp: is full").
