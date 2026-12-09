# Brief: let a session see its own context size, and nudge the lead to compact

Role: worker. Branch: `worktree-self-context` from `main`. Files it may touch: `plugins/self-compact/`
(`hooks/register.ts`, `hooks/hooks.json`, `.claude-plugin/plugin.json`, a README if it needs one), this brief.

## The symptom

A model in Claude Code doesn't know how large its own context is: the status line shows it to the user, not
to the model. The usage week (`reflections/2026-12-09-usage-week.md`, "The leads' context") found that calls
past 150k cost 1.7–3.8× one under 100k, and leads spent 5.2% of the week past 150k. Leads compact
themselves often (58 of 64 compactions, the `compact` tool of this plugin), but only when they think of it.
The user's decision (12-09): the lead compacts at the next natural break once past about 150k, and the
model needs to know its size for that.

What has to exist:
1. A tool in this plugin, `context`, that returns the caller's context: tokens held now, the model's window,
   and the point where auto-compaction fires. For the main session these come from `$.session.usage()` and
   its `summary` breakdown. For a subagent calling it, its own figure from `$.agent.list()`'s `tokenCount`, if
   the `tool.run` event says which agent called (check; if it doesn't, the tool says it only knows the main
   session's).
2. A nudge for the main session only: after a turn in which the context passes 150,000 tokens, the model
   gets one short note on its next turn ("context is at N k; compact at the next natural break, not mid-step
   or while waiting on the user"), repeated only after each further 50k, and reset by a compaction. The
   threshold should be easy to change in one place. Subagents get no nudge (they reach 150k in a median 7–11
   minutes, so a nudge there would interrupt their first work).

## The evidence

- `plugins/self-compact/hooks/register.ts`: the existing `compact` tool, registered on `session.start` with
  `$.tool.register`, run on `tool.run`, and the compaction on `turn.complete` (main session only:
  `e.agentId !== undefined` returns early).
- `briefs/done/polish-agents.md`, Findings "Where the figures come from": a probe mod logged
  `$.session.usage()` (`context.tokens`, `context.window`), `$.session.usage({ breakdown: 'summary' })`
  (`autoCompactThreshold`, `rawMaxTokens`) and `$.agent.list()` (`tokenCount`, `contextWindowSize`), with the
  meaning of each checked against the API's usage. The hub mod uses the same calls (`plugins/hub/hooks/`).
- The mod API's types: ask Claude Code's installed package or the hub plugin's build where they are; don't
  search the filesystem from `/` (`claude-config/CLAUDE.md`, "Finding files").
- How a mod adds text to the model's next turn is for you to find (`$.session.append`, a tool result, a hook's
  additional context); `briefs/done/polish-agents2.md` notes what `$.session.append` reaches.

## What a good answer looks like

- In a throwaway `claude -p` session (a cheap model is fine; `--plugin-dir` or however the probe in
  `polish-agents.md` loaded its mod), the `context` tool's figures match `$.session.usage()`, and a subagent
  calling it gets its own or the stated limit.
- The nudge shown once when a test session passes a threshold lowered for the test, again after the next
  step, and not after a compaction. Show the note's text as the model received it, from the transcript.
- A plugin the workflow runs is committed on a branch and used once for real before it reaches `main`
  (`workflow/RULES.md`): the run above is that use. Never load it into the user's running sessions, hubs or
  tmux. Stop everything you started before reporting.
- Findings and the commits in this brief.

## Steps

1. **Probe** (no repo files; a throwaway mod in `/tmp/selfctx/`). In `claude -p --model haiku` with the
   installed `self-compact@claude-stuff` and `hub@claude-stuff` off: does `tool.run` carry `agentId` for a
   subagent's call; what `$.session.usage()` (with and without the `summary` breakdown) and `$.agent.list()`
   give; which way of adding text to the main model's next turn arrives (`$.session.append` of a user row at
   `turn.complete` or `turn.start`, or a changed `turn.start` event), and how it reads in the transcript.
   Ends with the answers in Findings.
2. **The `context` tool**: `plugins/self-compact/hooks/register.ts`, `.claude-plugin/plugin.json` (the
   description). Registered beside `compact`; for the main session tokens, window and auto-compaction point
   from `$.session.usage`; for a subagent its own `tokenCount` and window if step 1 says the caller is known,
   with the compaction point stated as an estimate or left out. Check: a throwaway run where the main session
   and a subagent call it, the figures compared with the probe's `$.session.usage()` / `$.agent.list()`.
3. **The nudge**: `register.ts`. One constant for the threshold (150,000) and one for the step (50,000); at
   each main `turn.complete` read the context, and when it has passed the next mark, queue one note for the
   next main turn by the way step 1 found; a compaction (`session.compact` on main) resets the marks.
   Subagents get none. Check: a throwaway multi-turn session with the threshold lowered (an environment
   override read through `$.env.get`, so the test runs the committed code): the note once past the mark, again
   past the next, not after a compaction; the note's text quoted from the transcript.

Two of these steps write code, and step 1 is a probe, so the work stays with me rather than a coder.

## Findings

### Step 1: the probe (17:47, Claude Code 2.1.332)

A throwaway mod (`/tmp/selfctx/probe`, not committed) in `claude -p --model haiku` sessions in
`/tmp/selfctx/scratch`, with `self-compact@claude-stuff` and `hub@claude-stuff` off through `--settings`, and
`/tmp/selfctx/drive.py` feeding stream-json prompts one turn at a time (sent all at once, the second prompt
is queued into the first turn).

- **`tool.run` names the calling agent**: a subagent's call carries `agentId` (`ab9af8e92718ab508`); the
  main session's has none. The event's other fields are `tool` and `tool_use_id`.
- **The figures**: `$.session.usage().context` is `{ tokens, window, percent }` for the main conversation
  even when a subagent calls (40306 = 2 + 25018 + 15286, the main loop's last request, while the agent's own
  `tokenCount` was 18475). The `summary` breakdown is at `usage.context.breakdown`: `autoCompactThreshold`
  317000, `rawMaxTokens` 350000, `autocompactSource` `settings`, `isAutoCompactEnabled`, `model`. `$.agent.list()`
  gives each running agent's `tokenCount` and `contextWindowSize` (1,000,000 for haiku). So the tool can
  report a subagent's own tokens and window; its compaction point is the settings estimate the hub uses
  (`agentCompactAt` in `plugins/hub/hooks/register.ts`).
- **Reaching the next turn**: `$.session.append({ message: { type: 'user', content: [text] } })` from the
  main `turn.complete` (after `next`) is stored as an `isMeta` user row and held (`plugin_note` attachment,
  `heldContent`); with the next prompt it is sent beside it, as the API request shows:
  `<system-reminder>\nNote from the selfctx-probe plugin, not from the user:\nPROBE-NOTE-A appended at
  turn.complete\n</system-reminder>` before the prompt's text. The model quoted it. The same append at
  `turn.start` also arrives, in that turn. Returning a changed `text` from `turn.start` does nothing (the
  model saw no note). The nudge uses the append at `turn.complete`.

### Step 2: the `context` tool (17:48)

`claude -p --model haiku` with `--plugin-dir` this worktree's `plugins/self-compact` and the probe; the main
session and a general-purpose subagent each called `context` and the probe in one message.

- Main: `Context: 15,657 tokens. / Window: 1,000,000 tokens. / Auto-compaction at 317,000 tokens (301,343 to
  go).` The probe at the same moment: `context {tokens 15657, window 1000000}`, `autoCompactThreshold` 317000.
- Subagent `ac249ae804671be1e`: `Context: 18,941 tokens. / Window: 1,000,000 tokens. / Auto-compaction at
  about 317,000 tokens (298,059 to go, estimated from the settings).` The probe's `$.agent.list()`:
  `tokenCount` 18941, `contextWindowSize` 1000000; `$.session.usage()` in the same call gave 40780 (the main
  loop's), which the tool rightly doesn't use for an agent.

### Step 3: the nudge (17:52)

- **The module check**: Claude Code refuses a hooks module that passes `$` to a function not declared at the
  top level, or calls `$.env.get` with a non-literal name (the plugin silently had no tools; `claude -p
  --debug` named the line). So the nudge is a top-level function and its state a module-level object.
- **The run**: `SELF_COMPACT_NUDGE_AT=25000 SELF_COMPACT_NUDGE_STEP=10000`, eight prompts through
  `drive.py` (session `bccb74bb-51d9-4afa-b11d-4fe560aeb982`, transcript in
  `~/.claude/projects/-tmp-selfctx-scratch/`). Main context at each `turn.complete`: 15.5k, 48.7k, 48.9k,
  65.3k, 65.4k, `/compact` (64.9k to 6.7k), 22.6k, 23.6k.
  - After the 48.7k turn the next request carried, as sent to the API:
    `<system-reminder>\nNote from the self-compact plugin, not from the user:\nYour context is at 49k tokens.
    Compact it with the compact tool at the next natural break, not mid-step or while waiting on the
    user.\n</system-reminder>`, and the model quoted it.
  - None after the 48.9k turn (under the next mark, 55k). After the 65.3k turn: the same with `65k`.
  - None after the compaction, in either of the two turns after it (the transcript has no further
    `plugin_note`; the model's one "note" there was Claude Code's own post-compaction file note).
- **Subagents**: a general-purpose agent read 87 KB (its last request read 62.7k from cache) with the
  threshold at 25k; no `plugin_note` in its transcript or the main one (main stayed at 22.8k).
- `/compact` typed in a stream-json session fires `session.compact` (trigger `manual`) but no
  `turn.complete`.

### Result and what is open

Commits on `worktree-self-context`: `34330bb` (steps), `3301582` (probe findings), `406ad1e` (the `context`
tool), `73efbd8` (the nudge), and the last one naming the test variables in the comment. The runs above
are the plugin's first real use; it hasn't been loaded into any running session.

- Not tried: the nudge followed by the model's own `compact` call in an interactive session (`$.session.compact`
  isn't available in `-p`). On a turn where `compact` was called the nudge is skipped, so the two don't
  meet; the compaction path itself is unchanged.
- A subagent's compaction point is an estimate from the settings, like the hub's, without the agent
  definition's own `autoCompactWindow`.
- The installed plugin (directory marketplace on this repo) should pick this up once `main` has it, version 0.2.0; not checked. Running sessions keep the old module
  until restarted.
