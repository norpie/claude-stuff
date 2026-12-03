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

4. to 6. **The app** (to be written): the agent tree as a screen of its own reached from a session, the
   lead at its root with its context and autocompact distance, each agent's state, run time, tokens, model
   and type, opening its transcript; `board.rs` views and `ui/` only.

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
