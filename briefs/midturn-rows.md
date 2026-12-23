# Brief: the two row faults left from `midturn` (a typed mid-turn prompt shown twice; folded prompts missing from history)

Role: worker. Branch: `worktree-midturn-rows` from `main`. Files it may touch: `crates/claude-hub/` (history and state),
`crates/claude-transcript/` if the row reading lives there, `plugins/hub/**` (the mod, if the double row starts there;
bump its version), `docs/code.md` (their lines), this brief. Not `crates/claude-app/`, `crates/claude-usage-app/`: the
`polish` worker is there.

## Where it stands

Not started (06:24).

## What has to exist

Read `briefs/done/midturn-prompts.md` ("Where it stands", lines 125-145), then `crates/claude-hub/src/history.rs`
(`row_from_line`) and the mod's `queue` door in `plugins/hub/hooks/register.ts`.

1. **A prompt typed in the terminal during a turn shows once in the hub**, live and after a reload. Find which of the two
   `queue`-door rows (enqueue, dequeue) is the duplicate and drop it where it starts, keeping the row's id stable
   between live and history.
2. **A folded prompt (a `queued_command` attachment line) is in the history pages** read back from the transcript, as
   the same row the live view showed, at the same place.
3. Tests for both, from recorded transcript lines; a live check with a real session in a test hub of its own (own
   socket and state directory, `workflow-tmux -L <name>`), typing a prompt mid-turn and sending one from the TUI.

Write your Steps before code; coders build them. `workflow-land --check` before reporting.

## Steps

## Findings
