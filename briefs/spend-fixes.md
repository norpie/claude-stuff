# Brief: the spend figures: Fable share too low, tiny shares shown as 0, ended sessions, the default `from`

Role: worker. Branch: `worktree-spend-fixes` from `main`. Files it may touch: `crates/claude-usage/src/spend.rs`,
`crates/claude-usage/src/mcp.rs`, `crates/claude-usage/tests/spend.rs` and `tests/fixtures/spend/`,
`crates/claude-hub/src/server/spend.rs`, the app's and TUI's display of spend only if the rounding fix needs
it (`crates/claude-app/ui/`, `crates/claude-tui/src/usage_text.rs`), this brief. `protocol.rs` belongs to
`briefs/notify2-s4-ask.md`; message the lead if the wire format must change.

## The symptom

From `spend` (closed 12-06, `plans/spend.md` Left open):

1. **The Fable share reads about ten times low.** A Fable agent at 0.005 % of the all-models limit showed
   under 0.001 % of the Fable limit, where about 0.012 % was expected (Fable 5.2 made 8.4 of the all-models
   29 % while the Fable limit stood at 21 %, so a Fable token weighs about 2.5× more there).
   `briefs/done/spend-s2-app.md` lines 88–93 suspect the scoped limit's window start or scale in
   `claude_usage::spend`.
2. **Figures under 0.001 % show as 0** (`briefs/done/spend-s1-data.md`): the hub sends 0, so the app shows
   `<0.001%` for both "tiny" and "nothing yet".
3. **An ended session is read once after its end** (`briefs/done/spend-s1-data.md`); check whether a late write
   to its JSONL is missed.
4. **`usage_by_project`'s default `from` misses the window's first minute** (`src/mcp.rs`).

## The evidence

- `src/spend.rs`: `Rates::from_state`, `Tally`, `Rates::spend`; tests in `tests/spend.rs`.
- The live `state.json` and `usage.db` under `~/.local/state/claude-usage/` (read a copy; opening the store
  runs migrations).
- The hub's use: `crates/claude-hub/src/server/spend.rs`.

## What was ruled out, and how

Nothing tried yet.

## What a good answer looks like

Item 1: the cause found and fixed, with a test from a fixture where the scoped share is known, and the live
figure for a real Fable session compared before and after. Items 2–4 fixed with tests, or written up here if
one turns out not to be a bug. Lint and tests pass.

## Steps

<The worker's spec, before any code.>

## Findings
