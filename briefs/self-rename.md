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

## Findings
