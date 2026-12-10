# Brief: `usage_now` tells leads whether to spend, carry on or hold

Role: worker. Branch: the harness's own (`worktree-agent-<id>`) from `main`. Files it may touch: `crates/claude-usage/`, its lines in
`docs/code.md`, this brief. Another lead is planning a system-wide resource queue in this repo: if its work reaches
`crates/claude-usage/` while you run, say so instead of merging around it.

## Where it stands

Built, with the cost of an agent-hour at 0.24% instead of 0.35% (leads counted). Landed 12-10. The user then took all four
suggestions under "For the user to decide" in Findings, so the rule above and the replay below are the first version's. `LEAD.md` now says 0.24.

## The symptom

Several leads read the same usage figures and act differently. On the evening of 12-09 the weekly limit stood at
91% to 96% with the reset at midnight, and some held work back until the user told them to spend it.
`workflow/LEAD.md` (How many agents) now has the rule, but each lead still works it out by hand.

What has to exist at the end, in `usage_now`'s reply, for `weekly_all`:

1. **The answer**, `spend`, `normal` or `hold`, with one plain sentence giving the figures behind it:
   - `spend`: the reset is within 12 hours and the forecast (`expected_at_reset`) is under 95%.
   - `hold`: the forecast (`reaches_100_at`) reaches 100% more than 12 hours before the reset.
   - `normal`: anything else.
   With stale or missing data there is no answer, and the sentence says why.
2. **Agents active now**: how many sessions and subagents made a request in the last 10 minutes, over every project
   on this machine. If agents on other machines can't be seen, the reply says the count is this machine's.
3. **How many more fit**: the percent left, over the hours left, over the cost of an agent-hour, less those active,
   never below zero.

The tool's description says when to use it, in a sentence or two, since it is in every session's context. The user's
own instruction overrides the answer; the rule says so, the tool needn't enforce it.

## The evidence

- Weekly readings on 12-09 (`usage_history`): 82% at 15:00, 92% at 22:06, 99% at 23:39, reset at 00:00 (CET).
- Subagents active per 10 minutes, averaged by hour from the transcripts: 2.7, 6.8, 6.8, 2.5, 3.5, 5.0, 3.8 for 15:00 to
  22:00, then 12.5 and 10.3. Leads weren't counted. That gives roughly 0.35% of the week per active agent-hour, from
  one day of mixed Opus and Sonnet work. It is a rough figure.
- The forecast lagged the burst: about 96% expected at 22:39, 99% reached.
- Code: `crates/claude-usage/src/mcp.rs` (the tool), `predict.rs` (the forecast), `daemon.rs`; `docs/code.md` line 5 on.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- Unit tests for each answer, both 12-hour edges, the 95% edge, and stale data.
- The cost of an agent-hour checked against more than one day of recorded data, counting leads too, since item 2 does. If
  the 0.35 is off, use the better figure and report it, so the lead can correct `LEAD.md`.
- A replay of 12-09 from 12:00 to the reset, on a copy of the database, listing the answer over time. As the spending
  works the forecast can pass 95% and turn `spend` into `normal`, which a lead may read as "slow down". If
  that or flipping back and forth shows up, report it with a suggestion; don't change the thresholds, which are
  the user's.
- `usage_now` run for real from the built binary, against a copy of the state, with its output in Findings. The installed
  daemon and its database are the user's: read or copy them, never write or restart.
- The lint and the full tests from `AGENTS.md`. Other sessions share this machine, so no load tests.

## Steps

1. **The answer, the count and what fits** (`src/advice.rs`, `src/jsonl.rs`, `src/mcp.rs`, `src/waybar.rs`, `src/main.rs`,
   `src/lib.rs`, `tests/advice.rs`, `tests/mcp.rs`). `advice::advise(state, now)` gives the answer or why there is none,
   from `weekly_all`'s forecast in `state.json`. Stale is what waybar calls stale: the last poll wasn't ok, or the
   reading is over 15 minutes old. A reset already past gives no answer either. At 100% the limit counts as reached now:
   `hold` with over 12 hours to go, else `normal`, and the sentence says it is used up.
   `advice::active_agents(projects, now)` counts transcripts with a response in the last 10 minutes, reading only the
   ends of files written since then: a file under `subagents/` is a subagent, any other a session. The count needs
   `Response` to keep its exact time beside its minute. `usage_now` gets a top-level `advice` object, and
   `claude-usage mcp` a `--projects-dir` like the daemon's.
   Check: unit tests for each answer, both 12-hour edges, the 95% edge, stale data, the count's 10-minute edge.
2. **The replay and the cost** (`examples/advice_replay.rs`). On a copy of the database and the transcripts (read
   only): agent-hours (10-minute slots, leads and subagents) against the percent used, per day and per week; then the
   answer, count and fit every 5 minutes over a range, each forecast made from data cut at that time. The measured
   cost goes into step 1's constant.
   Check: the 12-09 table and the cost over every day with transcripts, in Findings.
3. **The real run** (`docs/code.md`, this brief). `usage_now` over stdio from the built binary on a copy of the state.
   Check: its output in Findings; lint and full tests.

Built by: this worker. Only two steps write code, and the rest is runs and reading them.

## Findings

### The cost of an agent-hour

From `advice_replay cost` on a copy of the database taken 12-10 15:33 and every transcript since the first reading.
Agent-hours are 10-minute slots with a response. Days start at 00:00 CET.

| Day | Points | Fable share | Session h | Subagent h | % per agent-hour | % per subagent-hour, sessions ignored |
|---|---|---|---|---|---|---|
| Mon 11-30 | 50 | 0.54 | 32.0 | 68.3 | 0.50 | 0.73 |
| Tue 12-01 | 18 | 0.58 | 25.3 | 27.8 | 0.34 | 0.65 |
| Wed 12-02 | 25 | 0.51 | 19.0 | 65.2 | 0.29 | 0.38 |
| Thu 12-03 | 20 | 0.52 | 18.0 | 38.7 | 0.35 | 0.52 |
| Fri 12-04 | 9 | 0 | 17.8 | 24.7 | 0.21 | 0.37 |
| Sat 12-05 | 9 | 0 | 21.3 | 22.5 | 0.21 | 0.40 |
| Sun 12-06 | 9 | 0 | 15.2 | 22.3 | 0.24 | 0.40 |
| Mon 12-07 | 8 | 0 | 17.5 | 23.2 | 0.20 | 0.35 |
| Tue 12-08 | 15 | 0.05 | 28.8 | 41.0 | 0.21 | 0.36 |
| Wed 12-09 | 29 | 0 | 45.0 | 80.2 | 0.23 | 0.36 |
| Week to 12-10 | 99 | 0.11 | 163.7 | 252.5 | 0.24 | 0.39 |

- The 0.35 came from counting subagents only, and holds for that (0.35 to 0.40 on days without Fable). With sessions
  counted too, as `usage_now` does, it is 0.20 to 0.24 on such days and 0.24 over the last whole week. `AGENT_HOUR` is
  0.24.
- By kind, from each transcript's own tokens since 12-03: a session 0.11, a subagent 0.32 (Opus 0.34, Sonnet 0.17,
  Fable 0.98 from only 11 hours; 1.29 over 48 hours since 11-29). The tokens add up to 105.5% against 105 points read.
- So 0.24 holds for a mix like last week's, about three subagents to two sessions. Adding only Opus subagents costs
  more than it says, and a Fable agent four to five times as much.
- Short Haiku and Sonnet sessions count as active and cost next to nothing: on 12-09 at 17:55 they made 16 sessions.

### The replay of 12-09

`advice_replay replay 2026-12-09T11:00:00Z 2026-12-09T22:55:00Z 5`, every half hour, at each change of answer, and the
last half hour. The forecasts are today's predictor on the data of that moment; the scale fix of 12-10 came later, so
the figures shown that evening were somewhat different.

| At (CET) | Now % | At reset % | Crosses | Answer | Sessions | Subagents | More fit |
|---|---|---|---|---|---|---|---|
| Wed 12:00 | 80.0 | 87.4 | - | Spend | 0 | 0 | 6 |
| Wed 12:30 | 80.0 | 86.9 | - | Spend | 0 | 0 | 7 |
| Wed 13:00 | 80.0 | 86.5 | - | Spend | 0 | 0 | 7 |
| Wed 13:30 | 81.1 | 87.3 | - | Spend | 2 | 4 | 1 |
| Wed 14:00 | 81.0 | 86.9 | - | Spend | 2 | 0 | 5 |
| Wed 14:30 | 81.1 | 86.6 | - | Spend | 2 | 4 | 2 |
| Wed 15:00 | 82.0 | 87.3 | - | Spend | 1 | 0 | 7 |
| Wed 15:30 | 82.1 | 87.0 | - | Spend | 2 | 2 | 4 |
| Wed 16:00 | 83.1 | 87.7 | - | Spend | 2 | 9 | 0 |
| Wed 16:30 | 84.0 | 88.4 | - | Spend | 3 | 12 | 0 |
| Wed 17:00 | 85.0 | 89.1 | - | Spend | 2 | 8 | 0 |
| Wed 17:30 | 86.0 | 89.8 | - | Spend | 3 | 6 | 0 |
| Wed 18:00 | 87.1 | 90.7 | - | Spend | 9 | 8 | 0 |
| Wed 18:30 | 87.1 | 90.4 | - | Spend | 3 | 3 | 3 |
| Wed 19:00 | 88.0 | 90.9 | - | Spend | 1 | 2 | 6 |
| Wed 19:30 | 88.0 | 90.6 | - | Spend | 4 | 5 | 2 |
| Wed 20:00 | 89.0 | 91.3 | - | Spend | 2 | 3 | 6 |
| Wed 20:30 | 90.0 | 92.0 | - | Spend | 3 | 4 | 4 |
| Wed 21:00 | 91.0 | 92.7 | - | Spend | 5 | 4 | 3 |
| Wed 21:30 | 91.0 | 92.4 | - | Spend | 6 | 4 | 4 |
| Wed 22:00 | 92.1 | 93.2 | - | Spend | 2 | 2 | 12 |
| Wed 22:25 | 94.3 | 95.2 | - | Normal | 4 | 13 | 0 |
| Wed 22:30 | 94.1 | 95.0 | - | Normal | 3 | 13 | 0 |
| Wed 23:00 | 96.1 | 96.7 | - | Normal | 4 | 12 | 0 |
| Wed 23:30 | 98.1 | 98.3 | - | Normal | 5 | 8 | 3 |
| Wed 23:35 | 98.1 | 98.3 | - | Normal | 4 | 7 | 8 |
| Wed 23:40 | 99.0 | 99.2 | - | Normal | 6 | 12 | 0 |
| Wed 23:45 | 99.0 | 99.2 | - | Normal | 6 | 11 | 0 |
| Wed 23:50 | 99.0 | 99.1 | - | Normal | 5 | 11 | 9 |
| Wed 23:55 | 99.0 | 99.1 | - | Normal | 5 | 11 | 34 |

- `spend` from 12:00 to 22:20, then `normal` from 22:25 to the reset. The answer changed once, with no flipping back.
- The change is the one the brief expected: the spending worked, with 17 agents active, and the forecast passed 95%. The
  week ended at 99%, so slowing down at 22:25 would have left more unused.
- The forecast ran low all day, 87% at noon against 99% at the end.
- Over 11-30 to 12-10, hourly: 203 `normal`, 25 `hold`, 23 `spend`, 4 without an answer (reading 39 to 50 minutes old).
  All the `hold` is one stretch, 12-03 02:00 to 12-04 02:00, the new week's first day: 6% used by 02:00 gave a forecast
  of 116%. That week ended at 99% without reaching 100%.

### For the user to decide

Nothing here is changed; the thresholds are as given.

1. **`spend` ends once it works.** Suggestion: within 12 hours of the reset, keep `spend` until the forecast reaches
   100%, or once given keep it to the reset.
2. **`hold` on a week's first day** comes from a forecast built on a few hours. Suggestion: no `hold` in the first 24
   hours of a window.
3. **`more_agents_fit` far from the reset** assumes agents that never pause, so it is 0 much of the week while the answer
   is `normal` (0 in 96 of the 255 replayed hours). The reply's note says it runs low; a lead could still read 0 as "start nothing".
   Suggestion: give it only with `spend`.
4. **`more_agents_fit` in the last minutes** divides by almost nothing: 34 at 23:55. Suggestion: count at least one hour.

At 100% used the rule has no case: the limit counts as reached now, so `hold` with more than 12 hours left, else `normal`,
and the sentence says it is used up.

### The real run

The debug binary over stdio at 15:35, on a copy of `state.json` and the database, with the live transcripts (read only); 6 ms.
The five agents are the five transcripts written in the last 10 minutes.

```json
"advice": {
  "active_agents": { "sessions": 3, "subagents": 2, "total": 5 },
  "answer": "normal",
  "limit": "weekly_all",
  "more_agents_fit": 0,
  "why": "The weekly limit is at 6.0% and forecast at 78.7% by the reset at Thu 00:00, in 152.4 hours."
}
```

`notes` has the machine-only count and what `more_agents_fit` assumes.
