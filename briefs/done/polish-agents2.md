# Brief: `polish` items 9–11: agents' states and who said what

Role: worker. Branch: `worktree-polish-agents2` from `main`. Files it may touch: `crates/claude-hub/`,
`crates/claude-app/` (not `gen/`), `plugins/hub/`. Not `docs/code.md`, `STATUS.md`, `plans/` or other briefs:
list what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

From the user's use of the app on 12-04 (`plans/polish.md`, items 9–11; decision 2 there: no hint prose,
states show by look). The user's screenshots are in `/tmp/polish-agents2/user-1.jpg` to `user-4.jpg`.

9. **"null" on an empty agent tree.** A session with no subagents shows the lead's card and then the word
   `null` (`user-1.jpg`). It should show nothing, or a word at most.
10. **Agents shown done while they work.** A sub-subagent that is building and running commands almost always
    shows `done`, while the agent above it shows `waiting` on it (`user-2.jpg`: the worker `waiting`, its coder
    `done`). The coder there was resumed with `SendMessage` for each step, as `worker.md` now has workers do,
    so an agent that finished once and was resumed is a likely case, but check it rather than assume it. Find
    where the state comes from (the mod, the hub's `state.rs`, the app's `board.rs`) and make an agent that is
    working show as running, at any depth. Related, from `briefs/done/polish-agents.md`'s open list: a note to a
    waiting agent is refused `agent_gone`, an agent still waiting when its session ends stays `waiting`, and a
    running agent the app hasn't seen busy shows no state word. Fix those on the way if they share the cause.
11. **Who is speaking.** In a subagent's transcript, the messages it gets from its supervisor (the spawn
    prompt, `SendMessage` notes) aren't told apart from its own text (`user-4.jpg`: "Understood; I'll release
    the phone..." is the worker's reply to a lead message that doesn't show as the lead's). In the lead's
    transcript, the notices and results coming from subagents look like the lead's own lines (`user-3.jpg`).
    Each message should show by look who it is from: the supervisor (by its name or role) into a subagent, and
    which agent into the lead, with the agent's name, tied to its transcript as now.

12. **Navigation loops** (lead, 12:00). From the tree you open an agent; its header's `Session ›` goes to the
    session; from there the tree again, and so on. Each hop pushes a screen, so Back walks through all of
    them. It should always be the same depth: session → its agent tree → one agent's transcript. Going to a
    screen already below you in that chain returns to it instead of pushing a copy; opening another agent
    replaces the current agent view. Check on the Note20 with Back from a few hops deep.
13. **An agent's autocompact point ignores its definition** (lead, 12:05). A `worker` shows 120k / 467k, the
    opus lead's point, but `.claude/agents/worker.md` sets `autoCompactWindow: 350000`, so it should be about
    317k if Claude Code honours that. `agentCompactAt` in the mod looks only at the model and the user's
    settings. Check that Claude Code applies a definition's `autoCompactWindow`, find how to read it, use it;
    check with an agent whose definition sets a small window.

Also, in the same rendering code: a sent prompt with images shows its `[Image: <path>]` lines as text (open
from `briefs/done/polish-sessions.md`); show them as thumbnails or an image tag instead.

## The evidence

`docs/code.md` (the hub and app sections), `briefs/done/polish-agents.md` (the agent tree, states, the open
list), `briefs/done/polish-sessions.md` (images in prompts), `briefs/done/app-s3-transcripts.md` (rows, agent
reports, the transcript items), `briefs/done/hub-s1-read-side.md` (what the mod reports per agent).
`~/.claude/projects/-home-norpie-repos-claude/66392b62-9916-4d4a-99da-a4d7858c3e48/` holds the lead session's
transcript with its subagents from last night and today (read-only), including a worker that resumed a coder.

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices or the user's live sessions. A test session that spawns a subagent, which spawns
  and resumes one of its own, reproduces 10 and 11; keep those agents tiny (haiku if the test allows).
- **The test phone** is the Note20 on USB, `ANDROID_SERIAL=R5CN807MWEY` on every adb command,
  `claude-app-install` included. Never the S24. Take `flock /tmp/note20.lock` and give it back between checks.
  Pair it only with your temp hubs and unpair at the end. Screenshots with `adb exec-out screencap -p`.

## What a good answer looks like

On the Note20 against a temp hub: no `null`; a resumed sub-subagent shows running while it works and done when
it has finished, with its supervisor's state matching; in a subagent's transcript the supervisor's messages
marked as the supervisor's, and in the lead's the agents' notices marked with the agent; a prompt's images as
images. Tests for the state cause (a recorded sequence in the style of the existing fixtures) and the app's
items. Lint and all tests pass; older hubs and apps still talk to each other. Findings: the cause of 10 with
the evidence, screenshot paths, lines for `docs/code.md`, what is left open.

## Steps

Probe first (mine, done 12:00, see Findings): the cause of 10 is the hub's `ended_ms`/`report_status`,
which stay set from an agent's first report when it is resumed. The probe's mod batches are recorded by a
socket proxy for the fixtures (`/tmp/pa2/proxy.log`, the run of 12:01).

1. **Hub: a resumed agent runs again** (items 10 and its open list; done, `ec936d0`, 546 tests pass). Files: `crates/claude-hub/src/state.rs`,
   `crates/claude-hub/tests/fixtures/resumed-agent.jsonl` (new; I put it there before the step), and
   `crates/claude-hub/tests/serve.rs` only if a test fits better there.
   - In `turn()`, a `TurnStart` for an agent whose `ended_ms` is set reopens it: `ended_ms = None`,
     `report_status = None`, and `info.status = "running"` when its status is final or `waiting`; emit the
     agent (before the `Turn` event, so a client sees it running when the turn arrives). A turn start is the
     signal, not a `running` status from the list: the probe shows the list still says `running` for an
     agent after its report and before `completed` (seq 33–41 in Findings), so a status rule would reopen
     every agent at its end.
   - `State::command`: a note is refused `agent_gone` only when the agent's status is final
     (`completed`/`failed`/`killed`), not on `ended_ms` alone, so a `waiting` agent (reported, still
     holding a background task) takes one. The mod still answers `agent_gone` itself if the append fails.
   - `End`: every agent of the session whose status isn't final gets `ended_ms` (the end's time, when none)
     and status `"ended"`; emit each changed one. (An agent still `waiting` at the end stayed `waiting`.)
   - Tests: replay `resumed-agent.jsonl` (its first line is the mod's `Hello`, every other line an
     `EventBatch`, in the order the mod posted them; slash commands taken out) through `State::hello` and
     `State::apply`, each with `now` the largest `at_ms` among its events (else the last `now`), and check
     for the sub-subagent `a589bfd2d982cbcf8` (supervisor `aa111b188da5e33a9`, resumed by `SendMessage`; the
     supervisor is itself resumed by the lead at the end): the sub-subagent shows `ended_ms` set after its first report; after the turn start of
     its resume, `ended_ms` and `report_status` are `None` and status `running`; at the end of the replay
     it is `completed` with `ended_ms` set again. Unit tests: a note to a `waiting` agent is pending, to a
     `completed` one `agent_gone`; an `End` with a `waiting` agent sets it `ended`.
   - Check: lint and `nix develop -c cargo nextest run --workspace` pass.

2. **Mod: an agent's own compaction window** (item 13; done, `dda0d87`; live 12:09: `tiny` showed `autocompact_at` 67000). File: `plugins/hub/hooks/register.ts` only.
   `MOD_VERSION` to `0.6.0`.
   - An agent definition's `autoCompactWindow` (frontmatter, a number) for `a.type`: read with `$.fs.read`
     from `<dir>/.claude/agents/<type>.md` for each dir from the agent's `a.cwd` (else the session's cwd) up
     to and including the session's repo root (`$.session.repo()`), then `<config>/agents/<type>.md` where
     `<config>` is `$CLAUDE_CONFIG_DIR` or `$HOME/.claude`. The first file found wins. Types with `:` (a
     plugin's) are skipped. Cache per (type, cwd) in `S`, the promise rather than the value so two sweeps
     don't read twice; a missing file or no key caches `undefined`.
   - `agentCompactAt(window, model, defWindow)`: as now, then `configured = min(configured ?? window,
     defWindow ?? Infinity)` (a definition only lowers it). The sweep key and `agentContext` pass it.
   - Check: `node --experimental-strip-types --check plugins/hub/hooks/register.ts`. The live check is mine
     (an agent defined with `autoCompactWindow: 100000` shows `autocompact_at` 67000, and whether Claude
     Code compacts it there).

3. **App: who is speaking** (item 11, the Rust side; done, `a3f2e27`, 550 tests pass). Files: `crates/claude-app/src/transcript.rs`,
   `crates/claude-app/src/board.rs` (tests and struct literals only), `crates/claude-app/tests/fixtures/agents.jsonl`
   (new, my recording; a `watch --json` log like `session.jsonl`).
   - A `Speaker { kind: "lead" | "agent", agent_id: Option<String>, agent_type: Option<String>,
     description: Option<String> }` (serialised `snake_case`), made from an agent id with `cx.agents`
     (unknown id: kind `agent`, the id, no type).
   - `Item::Prompt` gains `from: Option<Speaker>` (`skip_serializing_if` none). In an agent's conversation, a
     plain prompt is from its supervisor: the parent agent when `parent_id` names a known agent, else the
     lead. In the main conversation it stays `None` (the user).
   - Messages between agents, now dropped as meta rows (fixture `agents.jsonl`, the 12:01 run): a user row (meta or not) whose text starts
     `Another Claude session sent a message` and holds `<agent-message from="ID">BODY</agent-message>` is a
     `Prompt` with text BODY (trimmed) and `from` the agent ID (`main` is the lead); one that starts `The
     coordinator sent a message` is from the lead, with the text after the first line, less a last line
     `Address this before completing your current task.`. Checked before the `is_meta` skip; other meta rows
     stay skipped. A message to the lead comes twice: first a queue row (door `queue`, not meta) holding the
     bare `<agent-message from="ID">BODY</agent-message>`, then the delivered meta row with the wrapper; a
     text that starts with `<agent-message` is the same message, and the queue dedupe (`queued`) keys
     messages by (from, body) so only one shows.
   - `Item::Report` gains `from: Option<Speaker>` (its agent, when `agent_id` is known).
   - A `<task-notification>` row with door `queue` in the main conversation whose task is an agent with a
     known parent agent is left out: Claude Code puts a copy of a sub-subagent's notice in the main queue
     though only its supervisor gets it (probe, seq 35/63; the main transcript file has none).
   - Tests from `agents.jsonl`: the sub-subagent's spawn prompt is from the supervisor agent, the resume
     message too (text without the wrapper); the supervisor's spawn prompt and the lead's `bye` message are
     from the lead; in the main conversation the supervisor's `sub ran twice` message is from the
     supervisor, its reports carry it as `from`, and no report of the sub-subagent is there. Unit tests for
     the coordinator form and an unknown `from`.
   - Check: lint and tests pass.

4. **App: the page** (items 9, 11's look, the images, 12, and the state word; done, `dca4ce6`). Files:
   `crates/claude-app/ui/agents.js`, `app.js`, `transcript.js`, `style.css`. Not `gen/`. No hint prose
   (polish decision 2); existing palette variables only.
   - 9: `agents.js` `render` passes `null` to `replaceChildren` when the tree is empty, which prints `null`;
     pass only nodes. Check every other `replaceChildren`/`append` call in `ui/` for the same.
   - State word: `agentState` gives `running` for a running agent not known busy (it gave `""`).
   - 11: a prompt with `from` shows its speaker in the `who` line instead of `Task`/`You`: the `.a-type` tag
     (`lead`, or the agent's type) and the agent's description, the whole line a button opening that
     agent's transcript (the lead's tag opens the session's). A report with `from` shows the same tag and
     description before its summary. A prompt from an agent sits in a bubble of its own look (the
     `.bubble` with a left rule in the agent accent, as `.md.report` has), so the lead's transcript tells
     the user's prompts from agents' messages. `via` (sent from a phone) still wins over `from`.
   - Images: in a prompt's and a command's bubble, lines `[Image: <path>]` are taken out of the text and
     shown as image tags (a small chip with an image glyph and the file name) under the text.
   - 12: one helper in `app.js`, `go(hash)`, used for every move between a session's transcript (level 0),
     its tree (1) and one of its agents' transcripts (2), from `app.js`'s transcript head, `agents.js` and
     `transcript.js`'s `openAgent`. Each pushed entry keeps in `history.state.chain` the hashes below it in
     the chain. To a deeper level: push. Same level (another agent): replace. To a shallower level: when
     the target is in `chain`, `history.go(-n)` back to it; else replace. Another session or screen:
     `location.hash` as now. `pushState`/`replaceState` don't fire `hashchange`, so `go` calls `route()`
     after them. A transcript hash with a question (`?q=`) counts as its transcript.
   - Check: `node --check` on each changed file, lint and tests, `nix develop -c cargo build -p claude-app`.
     The phone check is mine.

5. **On the Note20** (mine; done 12:14 to 12:18, see Findings). Temp hub from this branch, a session with a supervisor that resumes its
   sub-subagent, the APK from this branch: no `null` (a session with no agents), the resumed agent
   `working`/`running` then `done` with its supervisor `waiting`, the speakers in both transcripts, a prompt
   with an image, Back from a few hops deep. Screenshots.

Steps 1 to 4 write code in four places, so a `coder` builds them (`worker.md`: three or more code steps);
the probe, the recordings, the live checks of 2 and step 5 stay with me.

## Findings

### The cause of 10 (probe, 11:58 to 12:00)

Temp hub from `main` (`/tmp/pa2`: socket `/tmp/pa2/mod.sock`, `127.0.0.1:47951`, own state dir),
`claude-hub watch --json` paired (`/tmp/pa2/watch1.log`), an interactive haiku session in tmux
(`/tmp/pa2/tmux.sock`) with this worktree's `plugins/hub` and `hub@claude-stuff` off. A background agent
(`acb89c`, the supervisor) started a background sub-subagent (`af4264`), waited for it, resumed it with
`SendMessage`, and waited again. The hub's events, in order (`/tmp/pa2/sum.sh` prints them):

```
32 TURN af4264 busy=false              first run ends
33 AGENT af4264 status=running ended=1796381937744 report=completed     agent.report
41 AGENT af4264 status=completed ended=... report=completed
45 TURN af4264 busy=true               resumed by SendMessage
47 ROW af4264 user meta=true "Another Claude session sent a message while you were working: <agent-message from=acb89c...>"
49 AGENT af4264 status=running ended=1796381937744 report=completed
53 AGENT acb89c status=waiting ended=null
56 ROW af4264 assistant Bash ...       working
61 TURN af4264 busy=false
71 AGENT af4264 status=completed ...
```

From 45 to 71 the sub-subagent is working, the list says `running`, and the hub still has the first run's
`ended_ms` and `report_status` (`merge_agent` and the `AgentReport` arm set them once and never clear them).
The app's `finished()` is `ended_ms.is_some() && status != "waiting"`, so it shows `done`, while the
supervisor is `waiting` on it: the user's `user-2.jpg` exactly. The agent keeps its id when resumed. Note
33–41: after its report the list still says `running` for a moment, so a reopen keyed on the status would
fire at every agent's end; a turn start after the end is the clean signal (step 1).

Also seen: Claude Code puts a copy of the sub-subagent's `<task-notification>` in the main conversation's
queue (rows 35, 37, 63, 65: door `queue`, no `agent_id`), though only the supervisor gets it (its own copy,
meta, door `prompt`) and the main transcript file has none. The app shows those as reports in the lead's
transcript. Messages between agents arrive as meta user rows (`origin.kind` `peer` in the transcript file,
`coordinator` for the lead's), which the app drops; a subagent's spawn prompt is a plain user row.

### Item 13: what Claude Code says

The mod API's types (`plugins/hub/.claude-plugin/types/claude-code/index.d.ts`, `AgentSpec.autoCompactWindow`,
"Token count, at least 100000, at which the agent compacts its own conversation as a subagent. It only
lowers the window the agent would otherwise get.") say a definition's window applies. `$.agent.list()`
doesn't give it, and there is no call listing definitions, so the mod reads the file (step 2).

### The recorded run for the fixtures (12:01 to 12:04)

Same temp hub, with `socat -v` between the mod and the hub's socket (`/tmp/pa2/proxy.log`; parsed by
`/tmp/pa2/scripts/batches.py` into `/tmp/pa2/posts.jsonl`, 43 posts). The lead started a background
supervisor `aa111b` that started sub `a589bf`, resumed it with `SendMessage`, sent `sub ran twice` to `main`,
and finished; the lead then resumed the supervisor with `SendMessage` (`bye`). Kept as
`crates/claude-hub/tests/fixtures/resumed-agent.jsonl` (hello, then the batches) and
`crates/claude-app/tests/fixtures/agents.jsonl` (the `watch --json` log of that session).

- The same fault at depth 1: the supervisor resumed by the lead (seq 179) was `running` with its first
  `ended_ms` until it finished again, so the app showed it `done` while it worked.
- The mod sent `agent_report` at each end (twice for each agent).
- The lead's own copy of a message from an agent: a queue row with the bare `<agent-message>` (seq 156), then
  the meta row with the wrapper (159). A message from the lead into an agent arrives once, as `The
  coordinator sent a message while you were working:` (180).

### Item 13: Claude Code honours a definition's window (12:04 to 12:05)

An agent type `tiny` in `/tmp/pa2/scratch/.claude/agents/tiny.md` (haiku, `autoCompactWindow: 100000`) read
eight 40–70 KB files one by one. Its transcript has three automatic `compact_boundary` records, `preTokens`
62610, 65877 and 80204; the API's input before the first was 56986, and the next read would have taken it
past 67k. With the user's 350k window it would not have compacted at all. So the definition's window
applies, and the point fits `min(window, 100000) - 33000` = 67000, the same buffer as the lead's. The mod
from `main` reported `autocompact_at` 317000 for it.

### Step 5: on the Note20 (12:14 to 12:18)

Temp hub from this branch (`ec936d0`'s hub, `/tmp/pa2`, `127.0.0.1:47951` through `adb reverse`), the APK
from `dca4ce6`, paired by pasting the payload, a haiku session in tmux with this worktree's mod (0.6.0).
Screenshots in `/tmp/pa2/` (not kept):

- 9: a session with no agents shows the lead's card and nothing under it (`s06.png`).
- 10: the supervisor resumed its sub with `SendMessage`; the tree showed the sub `working` (orange) and the
  supervisor `waiting` while the sub's 100 s command ran (`s07.png`; hub events: the report at 37 set
  `ended_ms`, the reopen at 46 cleared it before the turn at 47), the board card the same (`s13.png`), then
  both `done` with their figures when they finished (`s16.png`).
- 11: the sub's transcript shows its spawn prompt and the resume message each under a `general-purpose
  Supervisor` tag in an accent-ruled bubble, the resume without its wrapper (`s08.png`); the lead's shows
  `sub ran twice` once under the supervisor's tag, its report with the tag before the summary, and none of
  the sub's notices (`s14.png`).
- Images: a prompt with an image (sent by `watch`'s `image`) shows the text and a chip with the file name
  (`s15.png`); Claude read it ("Orange.").
- 12: session → tree → sub → `Tree ›` (back to the tree) → supervisor → its `Open its transcript ›` to the
  sub (replaced) → `Session ›` (back to the session, `s12.png`) → Back: the home screen (`s13.png`).
- Seen and fixed after (`c1d3544`, not seen on the phone): an agent's transcript head said `running` for a
  `waiting` agent (`s10.png`) while the tree said `waiting`.
- Afterwards: the hub removed in the app (`s18.png`) and revoked at the hub, `adb reverse` removed, the
  session, hub and watch stopped by PID.

Lint clean and `cargo nextest run --workspace` 550 passed after `c1d3544`.

## Lines for `docs/code.md`

- `src/state.rs` (hub): a turn start reopens an agent that had ended (a resume: `ended_ms`,
  `report_status` cleared, status `running`); a note is refused `agent_gone` only for a final status; a
  session's end marks its open agents `ended`.
- `plugins/hub/`: an agent's compaction point also takes its definition's `autoCompactWindow` (frontmatter of
  `.claude/agents/<type>.md` from the agent's cwd up to the repo root, then the config dir's), mod 0.6.0.
- `src/transcript.rs` (app): `Speaker` and `from` on `Item::Prompt`/`Item::Report`: a subagent's prompts
  are its supervisor's; messages between agents (`<agent-message>`, the coordinator's) are prompts from
  their sender, shown once; a sub-subagent's notice copied into the main queue is left out.
  `tests/fixtures/agents.jsonl` a recorded supervisor-and-sub session.
- `crates/claude-hub/tests/fixtures/resumed-agent.jsonl`: the mod's hello and batches from that session.
- `ui/app.js`: `go(hash)`, the one chain session → tree → agent (push deeper, back to one below, replace
  across); `ui/transcript.js`: speaker tags, image chips for `[Image: <path>]` lines.

## Open

- Thumbnails for a prompt's images: the app has no way to fetch a stored image from the hub, so they show
  as chips with the file name.
- A running agent's busy flag still comes only from `Turn` events, so after a reconnect a running agent
  shows `running` until its next turn event (it showed no word before).
- A message with the same sender and text sent twice in one conversation shows once (the dedupe can't tell
  it from the queue and delivered copies), as queued prompts already did.
- The definition lookup doesn't cover plugin agents (`plugin:name`) or ones registered with
  `$.agent.register`; their point stays the settings' estimate.
- A note to a `waiting` agent is now let through by the hub; whether `$.session.append` reaches such an
  agent wasn't tried live (the mod still answers `agent_gone` if the append fails).
