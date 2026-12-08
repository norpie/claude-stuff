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

1. **Item 1, the Fable share (a test only; the cause is the daemon's old scale, see Findings).**
   `crates/claude-usage/tests/spend.rs`: a test with a state shaped like the live one of 12-08 (all-models
   scale 0.0233, Fable scale 0.0482, Fable factor 1.98, the fixture's windows): one Fable-only file's scoped
   share divided by its all-models share equals the ratio of the two scales (2.07), and the scoped share is
   its weighted dollars times the Fable scale. Build the `State` from the fixture's `state.json` with those
   fields replaced (as the existing tests do), no new fixture file unless needed. Check: the test passes.
2. **Item 2, tiny figures.** `crates/claude-hub/src/server/spend.rs`: `round` keeps three significant
   figures instead of three decimals (0 and non-finite values unchanged), so a share under 0.001 % is sent
   as itself; its doc comment says so. A unit test: 0.000432 → 0.000432, 6.5432 → 6.54, 0.0 → 0.0, and a
   spend whose all-models figure is under 0.001 % comes out above 0 from `convert`. Display:
   `crates/claude-app/ui/agents.js` `fmtShare` and `crates/claude-tui/src/usage_text.rs` `share_text`: 0 (or
   less) shows `0%`, above 0 and under 0.001 `<0.001%`, the rest as now; fix the comment in `agents.js` that
   says the hub sends 0; the TUI test `share_text(0.0)` becomes `0%`. Check: hub and TUI tests pass,
   `node --check crates/claude-app/ui/agents.js`.
3. **Item 3, ended sessions.** `crates/claude-hub/src/server/spend.rs`: an ended session is read on every
   tick until `SETTLE` (60 s) after the first tick that saw it ended, then settled; a session that is live
   again (resumed under the same id) is read again (today `settled` never clears). `tick` keeps its
   signature and calls a `tick_at(now: Instant, ...)` the tests drive. Tests: (a) ended target read, a line
   appended, a tick 10 s later counts it; (b) a tick past `SETTLE` settles it, a line appended after that is
   not counted; (c) the same target live again counts it. Write (a) first and see it fail on the current
   code (record that in Findings). Check: hub tests pass.
4. **Item 4, `usage_by_project`'s default `from`.** `crates/claude-usage/src/mcp.rs`: `window_start` rounds
   to the minute as `spend.rs` `minute` does (`round(Unit::Minute)`), so a reset at `23:00:00.155` gives
   `from` `23:00:00`. A unit test in `mcp.rs` (`#[cfg(test)]`): a `Limit` with `resets_at`
   `2026-12-09T23:00:00.155Z` gives `2026-12-02T23:00:00Z`, and one at `22:59:59.747Z` the same. Check:
   usage tests pass (the `tests/mcp.rs` figures unchanged).
5. **Lint and the full tests** (me), then the findings and code map line if anything moved.

Built by a `coder`: four steps write code (the rule for three or more), each small and specified above; I
review each diff and do the runs.

## Findings

- 16:14 **Item 1, the cause: the daemon's Fable scale on 12-04, not `spend.rs`.** The temp hub of stage 2
  read `/tmp/spend-s2/usage/state.json` (copied 12-04 19:29Z): `weekly_all` scale 0.01883,
  `weekly_scoped:Fable` scale 0.000378 with `elsewhere` 20.8 of its 21 %, i.e. the calibration had put
  nearly all of the Fable limit down to usage elsewhere and walked the scale to about a fiftieth. With that
  state, `Rates::spend` gives the agent (`watch.log` line 171) 0.005 % all and about 0.0001 % Fable, which
  is what was seen. `forecast_db` on a copy of that day's `usage.db` (`/tmp/spend-s2/usage/usage.db`) at
  2026-12-04T19:29:36Z: the code before `f312d88` (`fix(usage): fit later elsewhere stretches with their own
  offset`, landed 12-04 20:54, ten minutes after the stage-2 check) gives Fable 1 % = $2638 (scale 0.000379,
  elsewhere 20.8, `/tmp/spend-fixes/old-code.log`); this branch's code on the same copy and time gives
  1 % = $21.30, elsewhere 1.4. So the fault was the daemon's calibration, fixed in `f312d88`; `spend.rs` took
  the scale it was given. At that $21.30 the agent's Fable share is about 0.0125 %, the expected 0.012.
- **Today's state** (`~/.local/state/claude-usage/state.json` copied 16:10): all 0.02332, Fable 0.04818
  (2.07×), factor 1.98, Fable `elsewhere` 1.4; scale × local usage from `usage.db` gives 57.5 % + 6.6
  elsewhere = 64 % all and 20.9 % Fable, the readings. Window start for both 2026-12-02T23:00Z, no resets.
- **Live before and after**, a real Fable agent (`~/.claude/projects/-home-norpie-repos-Leonida-tandem/
  5de599e2-.../subagents/agent-a3b9462b1a28c4dda.jsonl`, 647 responses, `claude-fable-5-2`), recounted
  with the daemon's rules in Python (`/tmp/spend-fixes-scripts/agent.py`): with the 12-04 state 5.56 % all,
  0.112 % Fable; with today's 6.70 % all, 13.85 % Fable (2.07×, the scale ratio). No code change for item 1;
  step 1 adds the test.
- Step 1 (`78d5b5d`, coder; tightened by me): `fable_only_buckets_scale_by_the_ratio_of_the_two_scales`
  in `tests/spend.rs`, the main file's Fable buckets under the live scales: scoped = dollars × 0.0482,
  scoped / all = 2.07. 9 of 9 spend tests pass.
- Step 2 (`73cbb0e` hub, `538f067` displays; coder): the hub sends three significant figures, so 0 means
  no tokens; the app's `fmtShare` and the TUI's `share_text` show `0%` for 0 and `<0.001%` for a tiny
  share. The hub test that appended 1M Opus tokens now allows 100 on 20,000 (three figures). 641 hub and
  TUI tests pass. One full run had `claude-tui::starts a_folder_is_made_and_a_session_started_there_opens_
  when_ready` fail after 32 s under parallel load; it passed alone and on the next full run (not this
  brief's code). The app change is one formatter and is not yet seen on the Note20.
- Step 3 (`54edbca`, coder): item 3 was a real fault. With `tick_at` passing through and the old logic, a
  line appended to an ended session after its one read was missed (test (a): 161 before, 161 after), and a
  session live again under the same id was never read again (test (c), the same). Now an ended session is
  read on each tick until `SETTLE` (60 s) after the first tick that saw it ended, and live again clears it.
  318 hub tests pass.
- Step 4 (`61ea8aa`, coder): `window_start` in `mcp.rs` rounds to the minute; a reset at `23:00:00.155Z`
  and one at `22:59:59.747Z` both give `from` 23:00:00 a week earlier (unit test in `mcp.rs`). It also
  applies to `usage_history`'s default `from`. 174 usage tests pass, `tests/mcp.rs` figures unchanged.
- Step 5: lint clean on the whole workspace. A first full run: 782 of 783 passed before nextest stopped,
  the failure `claude-notify::wait nothing_open_ends_at_once` (`tests/wait.rs:167`, an under-5 s timing
  assert; claude-notify is untouched here) while the machine was loaded; then the disk filled (0 MB free
  in /tmp) and stopped the rerun. After the lead freed space, the full rerun (`--no-fail-fast`) passed
  1099 of 1099, 0 skipped, in 222 s.
- **For `docs/code.md`**: `server/spend.rs` figures go out to three significant figures (0 means no
  tokens), and an ended session's files are read until `SETTLE` (60 s) after the end, again if it is live
  again; `mcp.rs` `window_start` is to the minute.
- **Open**: the app's `fmtShare` change (`0%` for 0) is not yet seen on the Note20.
