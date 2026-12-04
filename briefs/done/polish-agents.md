# Brief: `polish` items 2 and 6: the agent tree and every agent's context, tokens and time

Role: worker, a large stage: write the Steps first, then run a `chore` through them (`LEAD.md`,
"Large stages"). Branch: `worktree-polish-agents` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`, and `crates/claude-app/` **only after the lead tells you `polish-quick` has landed** (it
edits `crates/claude-app/ui/` and `src/` now; rebase onto `main` before touching the app). Never
`crates/claude-app/src/lib.rs` or `gen/` (the `notify2` worker's). Not `docs/code.md`, `STATUS.md` or
`plans/`. Do the hub side first.

## The symptom

The user's items 2 and 6 (`plans/polish.md`):

2. Agents were meant to be one of the app's strong points, but they sit in a collapsible strip at the top
   of the transcript, and the user has never seen the tree with more than one level. They want a proper
   view of the agent tree (nesting shown, each agent's state, how long it has run or ran, tokens used,
   its model and type), reachable from a session, opening each agent's transcript.
6. The lead (the main session) doesn't show its context level or how far it is from autocompact. Each
   agent should show the same where it applies.

Run time is already in the protocol (`AgentInfo.started_ms`, `Agent.ended_ms`). Tokens, context size
and the autocompact point aren't: find where they can come from (the rows' `message.usage` in the
transcript, anything the mod API gives: `investigations/APP_HUB.md`, the mod API docs it cites, the
statusline's input, the model's context window and Claude Code's autocompact threshold for it), say how
sure each figure is, and have the hub send them (protocol fields that old clients ignore). Check nesting:
whether the hub reports `parent_id` correctly for an agent started by an agent, live, with a real
two-level tree.

## The evidence

`crates/claude-hub/src/protocol.rs` (`AgentInfo`, `Agent`, `SessionInfo`), `state.rs`,
`plugins/hub/`, `briefs/done/hub-s1-read-side.md` (agents, the 2 s sweep), the app's agent strip in
`crates/claude-app/ui/transcript.js`, `docs/code.md`.

## Testing on a phone

The test phone is a Galaxy Note20 Ultra (Android 13, SDK 33), adb over Wi-Fi at `192.168.1.19:5555` (it was `R5CN807MWEY` on USB), on a charger for the night.
Run every adb command, `claude-app-install` included, with `ANDROID_SERIAL=192.168.1.19:5555` (or `-s`): the
user's own S24 must never be touched. It has no hubs paired; pair it only with temp hubs of your own (own
socket, port and state dir, the mod switched off in test sessions with `enabledPlugins: {"hub@claude-stuff":
false}` beside `--plugin-dir`), and don't touch the user's `claude-hub` service, its paired devices or their
sessions. Screenshots with `adb exec-out screencap -p`. Package lists need `--user 0` (a Secure Folder is
user 150). Build the APK with `nix develop .#android -c claude-app-apk` from your worktree.

**The phone is shared by three workers tonight**, and every install replaces the same app. Hold the lock for
the whole of each phone session (install, pair, check, screenshots), and keep sessions short:
`flock /tmp/note20.lock -c '<your commands>'`, or for a longer interactive spell take it with
`exec 9>/tmp/note20.lock; flock 9` in one shell and release it by closing that shell. Install your own build
at the start of each session, since another worker's may be on it; remove the temp hubs you paired before
releasing. Do builds and everything else outside the lock.

## What a good answer looks like

Hub: the figures in the protocol with tests, checked live on a temp hub with a session whose agent starts an
agent. App: the tree view and the context figures for the lead and agents, on the Note20, dark and light.
Lint and tests pass. Findings: where each figure comes from and how exact it is, what the user should try,
lines for `docs/code.md`.

## Steps

Steps 1 and 2 go to the chore; step 3 is the worker's. Steps 4 to 6 (the app) are written out once the lead
says `polish-quick` has landed and the branch is rebased onto `main`.

1. **Protocol and state** (chore). Files: `crates/claude-hub/src/protocol.rs`, `state.rs`, `watch.rs`, and
   only the struct literals that stop compiling elsewhere (`crates/claude-app/src/board.rs` and
   `transcript.rs` tests: add `..` fields as `None`, nothing else in the app).
   - `protocol.rs`: a new `ContextInfo { tokens: u64, window: Option<u64>, autocompact_at: Option<u64> }`
     (doc: tokens the context holds as of the last response; the model's window; the token count at which it
     compacts itself, absent when auto-compaction is off or unknown) and `TokenUsage { input: u64, output:
     u64, cache_read: u64, cache_write: u64 }` (an agent's own requests summed; `input` is the uncached part).
     Both `Default`, every field `#[serde(default)]`.
   - `AgentInfo` gains `context: Option<ContextInfo>` and `usage: Option<TokenUsage>`; `SessionInfo` gains
     `context: Option<ContextInfo>`; `EventBatch` gains `context: Option<ContextInfo>` (the main
     conversation's, sent on a batch rather than as an event so a hub older than the mod still takes the
     batch). All `#[serde(default, skip_serializing_if = "Option::is_none")]`.
   - `ModEvent` gains a last variant `#[serde(other)] Unknown`, ignored by `apply_event`, so a later mod's
     new event kind doesn't make a batch fail.
   - `state.rs`: `merge_agent` keeps the old `context`/`usage` when the new info has none; `apply` sets
     `info.context` from a batch's `Some(context)` and pushes `SessionUpdated` only when it changed (after
     the events, once per batch); a re-hello keeps `context`; new sessions start with `None`.
   - `watch.rs`: `session_summary` adds `ctx <tokens>/<autocompact_at or window>` when known;
     `agent_summary` adds `ctx <tokens>` and `out <output>` when known, and the model when known. Tokens as
     `12.3k`.
   - Tests: protocol (old JSON without the fields parses to `None`; new fields round-trip; a batch with an
     unknown event type parses and the known events beside it are kept); state (an agent update without
     `context` keeps the old one; a batch context sets the session's and emits one `SessionUpdated`, the
     same context again emits none, a batch without context leaves it; re-hello keeps it); watch (the
     summaries with and without figures).
   - Check: lint and `cargo nextest run --workspace` pass.

2. **The mod** (chore). File: `plugins/hub/hooks/register.ts` only. `MOD_VERSION` to `0.4.0`.
   - `convertAgent`: `context` from `$.agent.list()`'s `tokenCount` (absent when 0) and `contextWindowSize`,
     `autocompact_at` estimated as below; `usage` from `usage[]` summed (`input_tokens`, `output_tokens`,
     `cache_read_input_tokens`, `cache_creation_input_tokens`), absent when there is none.
   - The sweep's change key adds `tokenCount`, `contextWindowSize` and the usage sums, so token changes are
     sent (at most once per agent per 2 s sweep).
   - The main conversation: in the 2 s sweep, `$.session.usage()` (free): `context.tokens` and
     `context.window`. The autocompact point from `$.session.usage({ breakdown: 'summary' })` (local
     estimate, no API request): `context.breakdown.autoCompactThreshold` when `isAutoCompactEnabled`, and
     `rawMaxTokens`; read once at start (`begin`) and again in a new `session.measure` hook (observe: read,
     then `return next(e)`, with the read scheduled by `$.clock.after(0, ...)` so the hook doesn't wait).
     Keep `S.compact = { at, rawMax }` or undefined.
   - An agent's `autocompact_at`: with `S.compact` known and the agent's window known,
     `min(window, rawMax) - (rawMax - at)`; else absent.
   - Keep the last sent main context (JSON) in `S`; when the sweep's differs, set `S.contextOwed` and
     schedule a flush. `flush` sends `context` on the first batch while owed (clears it once posted; on a
     failure it stays owed), and sends a batch with no events when only the context is owed. After a hello
     (`sendHello`) the context is owed again.
   - `turn.complete` for an agent (`agentId` set): `await attempt(() => agentSweep($))` before `next(e)`,
     so an agent that leaves `$.agent.list()` right after its last turn still has its final figures sent.
   - Check: `node --experimental-strip-types --check plugins/hub/hooks/register.ts` passes (it parses;
     there is no typecheck). The live check is step 3.

3. **Live check** (worker, done 00:42, see Findings). A temp hub (own socket, port, state dir), `claude -p` on haiku with the
   worktree's `plugins/hub` and the installed mod off, a prompt whose agent starts an agent;
   `claude-hub watch` against the temp hub. Check: the tree shows two levels with `parent_id` right, each
   agent's context and output tokens, the session's context and autocompact point; the nested agent's final
   figures arrive.

2b. **Per-model compaction window** (chore). File: `plugins/hub/hooks/register.ts` only. The user's settings
   set `autoCompactWindow` 350000 and `modelSettings["claude-opus-5-5"].autoCompactWindow` 500000, so an
   agent on another model than the lead compacts at another point than the lead's window gives.
   - `readCompact` also keeps `S.compact.source` (`breakdown.autocompactSource`) and reads the settings with
     `await attempt(() => $.settings.read())`: `autoCompactWindow` and `modelSettings` (keep both in `S`).
   - `agentCompactAt(window, model)`: `buffer = rawMax - at` as now; the agent's configured window is, when
     `source === 'env'`, `rawMax`; else `modelSettings[model]?.autoCompactWindow` (model id with any `[...]`
     suffix dropped), else the top-level `autoCompactWindow`, else none. Result: `min(window, configured ??
     window) - buffer`; absent when `S.compact` or `window` is unknown.
   - Callers pass `a.model`; the sweep key uses the new result.
   - Check: `node --experimental-strip-types --check plugins/hub/hooks/register.ts`.

4. **The app's views** (chore). File: `crates/claude-app/src/board.rs` only.
   - `AgentView` gains `model: Option<String>`, `started_ms: u64` (`info.started_ms`, else `first_seen_ms`),
     `ended_ms: Option<u64>`, `context: Option<ContextInfo>`, `usage: Option<TokenUsage>` (the protocol's
     types; `skip_serializing_if` none for the options is not needed, `null` is fine).
   - `SessionView` gains `model: Option<String>`, `context: Option<ContextInfo>`, and `tree: Vec<AgentView>`:
     every agent of the session, not folded (the board card keeps `agents` and `finished_hidden` as now).
     Make `agent_tree` take the limit (`Option<usize>`: `Some(FINISHED_SHOWN)` for `agents`, `None` for
     `tree`); the same nesting and ordering rules.
   - Tests: an agent's figures and times reach its view; `tree` holds all finished agents where `agents`
     keeps three; a two-level tree nests in both; the session's `context` and `model` reach the view.
   - Check: lint and `cargo nextest run --workspace` pass.

5. **The tree screen** (chore). Files: `crates/claude-app/ui/agents.js` (new), `index.html`, `app.js`,
   `style.css`, `transcript.js` only where the header's agent strip is built (it is in `app.js`'s
   `renderTranscriptHead` now). Not `src/lib.rs` or `gen/`. No explanatory sentences anywhere: states by tag
   and colour (polish decision 2).
   - A screen `<main class="screen agents" id="agents" hidden>` scrolling inside itself like the other
     `.screen`s, route `#agents/<hub>/<session>` (ids URI-encoded); `agents.js` exposes `Agents.route(s)`,
     `routed(hash)`, `render()` (called from `app.js`'s `render()` with the board) and `tick()` (from the
     existing 1 s/minute tick; run times of running agents must move each second while the screen shows:
     give it its own 1 s interval while visible).
   - Its titlebar: back, the project name, the session's state pill (as on the transcript header).
   - The first row is the lead: tag `lead`, the session's model (short: `opus`, `sonnet`, `haiku` from the
     id, else the id), its state, its run time (from `first_seen_ms`, to the end when ended), and its
     context meter. A tap opens the session's transcript.
   - Under it, `tree` as nested rows (indent with a thin guide line per level): the type as the existing
     `.a-type` tag, the description on one line (ellipsis), the state (dot and word as the board's
     `agentState`: working, waiting, done, failed, killed), the run time (`started_ms` to `ended_ms` or
     now; `12s`, `3m 12s`, `1h 04m`), the model short, output tokens (`2.1k out`), and the context meter.
     A tap opens the agent's transcript (`Transcript.route({hub_id, session_id, agent_id})`).
   - The context meter: a thin bar of `tokens` over `autocompact_at` (else `window`), and the figure
     `142k / 317k`; when `autocompact_at` is known, the bar turns the warning colour past 80% and the
     danger colour past 95% (use the palette's existing variables). No meter when `context` is null.
   - The transcript header: for the main conversation, replace the collapsible `Agents (n)` strip with one
     row (a button) that opens the tree screen: the lead's context meter and `n agents` / `n running`;
     shown also when there are no agents (the meter alone). For an agent's transcript, keep `Session ›`,
     add `Tree ›` and that agent's context meter in its head.
   - Dark and light both from the existing variables; no new colours.
   - Check: lint and tests pass (no Rust change expected), and `nix develop -c cargo build -p claude-app`
     builds. The phone check is step 6.

6. **On the phone** (worker; first session 01:28 to 01:32, see Findings). A temp hub with a live session whose agent starts an agent, the APK from this
   branch on the Note20, the tree screen and the headers in dark and light, screenshots.

## Findings

### Where the figures come from (probe, 2026-12-04 00:30, Claude Code 2.1.332)

A probe mod (`/tmp/agents-probe/plugin`, not committed) logged `$.agent.list()` and `$.session.usage()` every
2 s, `turn.complete`, `session.measure` and a `summary` breakdown after each main turn, in `claude -p --model
haiku` whose general-purpose agent started an Explore agent.

- **Nesting**: `$.agent.list()` gives the nested Explore agent `parentId` = the general-purpose agent's id.
  The mod already passes `parentId` on as `parent_id`; the hub side is checked in step 3.
- **An agent's context**: `tokenCount` is the last request's input (uncached + cache read + cache write)
  plus that request's output. Checked: 8963 = 2 + 8723 + 238 after the first request; 10860 = 10745 input +
  115 output after the second. Exact, from the API's usage. `contextWindowSize` is the model's window
  (1,000,000 for `claude-haiku-5-5`).
- **An agent's tokens used**: `usage[]`, one entry per model, its requests' four counts summed. Exact.
- **The main conversation's context**: `$.session.usage().context.tokens` is the last response's input side
  (14856 = 2 + 629 + 14225, the same as `apiUsage` in the breakdown); `window` the model's (1,000,000).
- **The autocompact point**: `$.session.usage({ breakdown: 'summary' })` gives `autoCompactThreshold`
  317000, `rawMaxTokens` 350000 (source `settings`: the user's compaction window), `isAutoCompactEnabled`.
  The breakdown's `Autocompact buffer` row is 33000 = 350000 - 317000. Exact for the main conversation.
  For an agent there is no figure: estimated as `min(agent window, rawMaxTokens) - 33000`, which is Claude
  Code's own rule (window capped by the configured one, less 20k output reserve and 13k buffer) as far as
  the numbers show; an agent definition's `autoCompactWindow` could lower it and isn't visible.
- **Finished agents leave the list fast**: the nested Explore agent was gone from `$.agent.list()` within
  140 ms of its last `turn.complete`, so a 2 s sweep misses its final figures; hence the sweep at an agent's
  `turn.complete` (step 2).
- `session.measure` fires after each main turn with `context` (no threshold).

### Step 3: live on a temp hub (2026-12-04 00:42)

A hub from this branch on `/tmp/agents-live/mod.sock` and `127.0.0.1:47891` (own state dir and empty
config), `claude-hub watch` paired to it, and `claude -p --model haiku` in `/tmp/agents-probe/scratch` with
`--plugin-dir` this worktree's `plugins/hub`, `hub@claude-stuff` off, `CLAUDE_HUB_SOCKET` set. The prompt had
a general-purpose agent start an Explore agent. Both processes stopped after.

- The tree on the board, two levels, `parent_id` right:
  `a9a84404 general-purpose completed ... ctx 12.6k out 434` with `a6ba25da Explore completed ... ctx 7.9k
  out 211` under it.
- Snapshot JSON: session `context {tokens 14235, window 1000000, autocompact_at 317000}`; agents
  `context {tokens 7853 / 12558, window 1000000, autocompact_at 317000 (estimate)}`, `usage {input 4,
  output 211, cache_read 7249, cache_write 7731}` and `{4, 434, 10334, 12379}`.
- The nested agent's final figures arrived (ctx 7.8k out 91 at its first turn's end, then 7.9k / 211 with
  `completed`), from the sweep at its `turn.complete`.
- An agent shows first as `unknown unknown` for up to 2 s (its `turn_start` comes before the sweep lists
  it); that was so before this change.
- In `-p` the session ends at once after its last turn, so the main context stayed at the first turn's
  14.2k; in an interactive session the 2 s sweep sends the new one.

### The 317.0k compaction point for a haiku session (lead's question, 01:15)

It is right. Claude Code gives `claude-haiku-5-5` a 1,000,000-token window (`context.window` and the agent
list's `contextWindowSize` both said so), and the user's settings (`claude-config/settings.json`) set
`"autoCompactWindow": 350000`, with `modelSettings["claude-opus-5-5"].autoCompactWindow` 500000. The
breakdown reported `rawMaxTokens` 350000 with `autocompactSource: "settings"`, and the threshold is that
less a 33000 buffer: 317000. An opus lead would show 467000.

That per-model setting broke the agents' estimate as first written (`min(agent window, the lead's
rawMax) - 33000`): with an opus lead, a haiku agent would show 467k where it compacts at 317k. Step 2b
reads the settings for the agent's own model.

### Step 6: on the Note20, first session (01:28 to 01:32)

Temp hub from this branch (`--listen 0.0.0.0:47892 --address 192.168.1.94:47892`, state in
`/tmp/agents-phone/`), one interactive haiku session in tmux (`agents-test`) from `/tmp/agents-probe/scratch`
with this worktree's `plugins/hub`, the APK from `ff63e57`. Four runs of a general-purpose agent starting an
Explore agent. Paired by `adb input text` (the space after `?` deleted), the hub removed in the app before the
lock was released, the phone left in dark mode as found. Screenshots in `/tmp/agents-phone/shots/` (not kept).

- Tree screen, dark and light: the lead card (`lead`, `haiku`, state, run time, `22.1k / 317k` bar), then
  every agent nested under its parent with a guide line, type tag, description, state dot and word, run
  time, `haiku`, `439 out`, `12.1k / 317k` bar. Live: `waiting 27s` / `working 26s` ticking, then `done`.
- Session header: one row with the lead's meter and `6 agents ›`, opening the tree. Agent header:
  `Session ›`, `Tree ›` and the agent's figure.
- Faults found (sent back as fixes): the agent header's bar had no width; an Explore agent that reported but
  still held a background shell (hub status `waiting`, `report_status` `completed`) showed `done`; with
  figures updating every 2 s the home screen redrew that often and reset the two-tap `Remove?` (it took two
  quick taps).
- The user's settings hook blocks a bare `sleep N` in Bash, so test agents that should run a while need
  something else (`timeout 75 tail -f /dev/null` worked).

### Step 6: second session (01:38 to 01:40), after the fixes (`5b3768c`)

- The agent head's bar now spans the row (`5.9k / 317k`).
- The Explore agent that had reported but held a shell showed `waiting` until it finished, then `done` with
  its final figures (515 out became 808 out).
- **Taken back:** the `Remove?` reset was not the board redraw. `machineRemove` in `app.js` disarms itself
  after 3 s by design, and my two taps were more than 3 s apart in the first session; in the second session
  one tap then a wait of 4 s reset it the same way, two taps 0.8 s apart removed the hub. So
  `5b3768c` (skip the home redraw when only figures changed) is harmless and saves a redraw every 2 s while
  agents run, but its comment names the wrong reason: the real effect is that cards' buttons aren't
  replaced under a finger. Not verified on the phone either way.
- Two running Explore agents paired after their turns started showed no state word in the tree: `busy`
  comes only from `Turn` events, which a fresh connection didn't see, and `agentState` gives `""` for a
  running agent that isn't busy.

## Open

- `5b3768c`'s comment gives the wrong reason (above): correct it or drop the commit.
- The tree shows no state word for a running agent that isn't known to be busy (`agentState`'s `""`, kept
  for the board card); `running` there would be clearer. The app's snapshot has no per-agent busy flag.
- An agent shown `waiting` is refused a note by the hub (`agent_gone`: the hub sets `ended_ms` at the
  report), while the app's own check lets it through.
- If a session ends while an agent is `waiting`, the agent stays `waiting` (no final status arrives).
- The agents' autocompact point is an estimate (Claude Code's rule as far as the figures show, per-model
  settings read); an agent definition's own `autoCompactWindow` isn't visible to the mod.

## What the user should try

Update the hub (the mod reloads from the main checkout; a hub older than the mod still takes its batches),
install the app, open a session: the row under the header shows the lead's context against its compaction
point and the agent count; tap it for the tree. Each agent row opens that agent's transcript.

## Lines for `docs/code.md`

- `crates/claude-hub/src/protocol.rs`: add `ContextInfo` (tokens, window, autocompact point) and
  `TokenUsage` (an agent's requests summed) to the wire types; `AgentInfo.context`/`usage`,
  `SessionInfo.context`, the main conversation's context on `EventBatch.context`; `ModEvent::Unknown` for a
  later mod's events.
- `plugins/hub/`: also sends each agent's context and tokens (`$.agent.list()`), the main conversation's
  context (`$.session.usage()`) and the compaction point (`summary` breakdown, `session.measure`; an agent's
  estimated from the settings' per-model `autoCompactWindow`), and sweeps the agents at an agent's
  `turn.complete`.
- `crates/claude-app/src/board.rs`: `SessionView.tree` (every agent, unfolded), `model`, `context`;
  `AgentView` figures and times; an agent that reported but waits on a shell counts as running.
- `crates/claude-app/ui/agents.js`: the agent tree screen (`#agents/<hub>/<session>`): the lead with its
  context meter, every agent nested with state, run time, model, output tokens and context meter; opens each
  transcript. The transcript header's row opens it.
