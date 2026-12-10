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
- `context` gives an agent the point where it really compacts. The worker on `briefs/session-running.md` is finding the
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
3. **The `context` fix**: `register.ts`, with the rule the lead passes on. Check: a subagent whose definition sets
   `autoCompactWindow` calls `context`.

Two steps write code and the rest is runs, so the work stays with me rather than a coder.

## Findings
