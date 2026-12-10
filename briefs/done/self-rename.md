# Brief: a session that can rename itself

Role: worker. Branch: `worktree-self-rename` from `main`. `polish` item 36, and item 32's rule in this plugin. Files it
may touch: `plugins/self-compact/`, its entry in `.claude-plugin/marketplace.json`, this brief.

## The symptom

Leads' sessions keep the title Claude Code made from the first prompt, so the board shows names like "Session
start inquiry" for a lead that has long been on something else. The user wants the plugin that lets a session compact
itself to also let it rename itself, so leads can name their session after the milestone or plan they start.

## The evidence

- `plugins/self-compact/hooks/register.ts`: the `compact` and `context` tools, and how the plugin waits for the
  turn to end. `briefs/done/self-context.md` has how it was tested.
- The hub's mod runs slash commands with `$.command.run`, and lists `rename` among those a phone may run
  (`plugins/hub/hooks/register.ts`). Types: `/tmp/claude-1000/bundled-skills/2.1.332/*/plugin-authoring/types/claude-code.d.ts`.
- `/rename` writes a `custom-title` row to the transcript, which the hub reads (`crates/claude-hub/src/title.rs`).
- `agentCompactAt` in the plugin takes an agent's compaction window from the settings and not from its definition's
  `autoCompactWindow`, so it tells our agents 217k when they are set to 350k.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- A `rename` tool taking the new name. It takes effect without the session losing its turn or getting a stray
  prompt, refuses an empty name, trims an overlong or multi-line one, and refuses a subagent (the name is the main
  session's). Its description says when to use it, in a sentence, as it is in every session's context.
- The new name shows in Claude Code and in the transcript's `custom-title`, checked in a real test session of your own
  with a temporary config, never the user's sessions or tmux.
- `context` gives an agent the point where it really compacts. The worker on `briefs/done/session-running.md` is finding the
  rule in Claude Code's code for the hub's mod; the lead passes it on. Do the rename first.
- The plugin's version goes up. The lead writes the rule for leads in `workflow/LEAD.md`.

## Steps

1. **The `rename` tool**: `plugins/self-compact/hooks/register.ts`, `.claude-plugin/plugin.json` (version,
   description), `.claude-plugin/marketplace.json` (description). `rename` takes `name`: whitespace and control
   characters become single spaces, cut to 60 characters, refused when nothing visible is left, refused for a
   call with an `agentId`. The name is held and `/rename <name>` run through `$.command.run` at the main
   `turn.complete`, not awaited: queued mid-turn it would sit in the prompt queue, where Esc hands it to the
   input box. The last call in a turn wins, and an interrupted turn still renames.
2. **Live check** (no repo files but this brief; scripts in `/tmp/selfrename/`): Claude Code in a tmux server of
   its own, `CLAUDE_CONFIG_DIR` a scratch folder, the model replaced by a local stub of the Messages API with
   scripted tool calls, so no login is copied and no usage spent. Check: the title in the TUI and the
   `custom-title` row; no request sent after the turn's last one; a second turn works and what it's sent; a
   rename in the middle of a turn with steps after it; rename with compact in one turn; an interrupted turn; empty,
   multi-line and overlong names; a subagent's call; `claude -p`.
3. **The `context` fix**, in its own commit: `register.ts`, with the rule below. Check: subagents whose definitions
   set `autoCompactWindow` above and below the configured window, a nested one, a fork, one on another model, and the
   settings file changed mid-session, each calling `context`.

   The lead's rule (from the session-running worker's reading of 2.1.332's code, not yet checked with a real agent),
   which replaces what the brief says about 217k being wrong for a 350k definition:
   - An agent's window is the least of the model's context window, the session's configured window for the agent's
     model, its definition's `autoCompactWindow`, and the definition windows of every agent above it. A definition
     only lowers it. A `fork` takes its parent's window as is.
   - Configured: `CLAUDE_CODE_AUTO_COMPACT_WINDOW`, else `modelSettings.<model>.autoCompactWindow`, else the
     top-level `autoCompactWindow`, else the model's default. Read once at session start; only `/autocompact` makes
     a running session read them again. The plugin reads them live, which is the bug.
   - It compacts at the window less 33k, which is `rawMaxTokens - autoCompactThreshold` of the main loop.
   - In the plugin: for an agent on the main session's model, `rawMaxTokens` is the configured window. For other
     models, the settings as read at load, kept in `$.state` so a hot reload doesn't read them again, and read again
     when the main session's `rawMaxTokens` changes with its model unchanged.

Two steps write code and the rest is runs, so the work stays with me rather than a coder.

## Findings

Checked 01:28 to 01:32 on 2026-12-10, Claude Code 2.1.332 (patched), with the branch's plugin through `--plugin-dir`, in print
mode and in the TUI (a tmux server of its own), under a scratch `CLAUDE_CONFIG_DIR`. The model was a local stub
of the Messages API that plays scripted tool calls: the session, plugin and commands are real, but no real model
has read the tools' descriptions. Scripts in `/tmp/selfrename/` (`stub.py`, `run.sh`, `t.sh`, `mk.py`, `mk2.py`).

### `rename`

- The tool answers at once and the turn goes on; the old name stands until the turn ends. Then `/rename <name>` runs,
  shown as a line in the session. The TUI's title, the terminal's title and the transcript's `custom-title` and
  `agent-name` rows all had the new name.
- No request is sent because of it. With the next prompt the model also gets `/rename`'s own note, which says "The user
  named this session ...", though the model did.
- Two calls in one turn: only the last name is used. A prompt the user typed mid-turn went in as usual, and the rename
  came after. With `compact` in the same turn the rename ran first, then the compaction and its "Continue" prompt.
- Esc: Claude Code refuses a plugin's commands after a stop until the user sends something, and the first version
  lost the name. It is now kept and applied at the end of the next turn that isn't interrupted.
- `"polish\n  milestone"` became `polish milestone`; a 136-character name was cut to 60 characters. Blank and
  zero-width names, and a subagent's call, are refused as errors.
- `claude -p`: the rename works and the process exits, but "Session renamed to: ..." is printed after the answer.
- From the code, not run: a name another live session on the machine holds gets a suffix, and the note says so.

### `context` for agents

Claude Code's debug log prints `autocompact: ... effectiveWindow=`, which is the window less 20k, for each request of
each loop. It confirms the lead's rule, and the tool's figure was that window less 33k every time. Settings:
`autoCompactWindow` 350k, 250k for Opus; the main session on Opus.

| Agent | Window in the log | The tool's point |
| --- | --- | --- |
| Opus, definition 350k | 250k | 217k |
| Opus, definition 150k | 150k | 117k |
| general-purpose, Opus | 250k | 217k |
| Haiku, definition 350k | 350k | 317k |
| Opus, definition 350k, under the 150k agent | 150k | 117k |
| fork of the main session | 250k | 217k |

So 217k was right for our 350k agents on Opus. With the settings file changed mid-session to 500k and 400k, both the log
and the tool kept the old windows.

Not run: the settings read again after `/autocompact`, a hot reload keeping them, `CLAUDE_CODE_AUTO_COMPACT_WINDOW`,
and a fork of an agent. A definition is found by its file name (`<type>.md`), as in the hub's mod, so one whose
`name` differs from its file isn't seen. `$.state` needs the types contract the manifest now names
(`plugins/self-compact/types/index.d.ts`).

### Left for the lead

`docs/code.md` and `README.md` describe the plugin without `rename`; they weren't among this brief's files.
