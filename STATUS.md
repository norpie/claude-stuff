# Status (2026-12-02 13:42)

## Finished

- 12-02 13:35 Milestones by id, with needs and optional needs instead of an order; this file reshaped.
- 12-02 12:57 Workflow notes synced from tandem: `LEAD.md` split, strategist role, 45-minute waits.
- 12-02 13:42 Global `settings.json`, `CLAUDE.md` and output styles kept in `claude-config/`, linked from `~/.claude`.
- 12-01 15:28 Investigation written up: a phone app hub over the mod API (`investigations/`).
- 11-30 17:02 `claude-notify` sends no automatic notifications by default.
- 11-30 16:51 The self-compact plugin replaces the old `claude-compact` scripts; installed on jupiter.
- 11-30 16:40 `notify` closed: questions on the phone, answers back into working and idle sessions.

## In progress

- Lead: nothing running; `usage` stage 4's backtest waits for a week of readings (about 12-06).
- Workers: none.

## Problems

- None since 11-30.

## Next

- `usage` stage 4: the backtest, once the readings are in (about 12-06).
- `desktop`, once `usage` closes.

## Waiting on you

- Update the claude-stuff input in `~/repos/nix`, switch jupiter and mars, then run `claude-notify install` on
  each (it adds only the new waiting Stop hook).
- On mars: `claude mcp add -s user claude-usage -- claude-usage mcp` if not done, and the self-compact plugin
  (push, `claude plugin marketplace add`, `claude plugin install self-compact@claude-stuff`).
- The waybar tooltip, for you to check. Decision 9 in `plans/usage.md` is a default you may change.

## Milestones

- `usage` usage monitor and waybar: active; stage 4 waits on readings, stage 8 on the deploy (`plans/usage.md`)
- `desktop` desktop app: draft, needs `usage`
- `notify` notifications to the phone: closed 11-30 (`plans/notify.md`)
- `setup` workflow and workspace: closed 11-29
