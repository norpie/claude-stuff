# Brief: `usage_now` tells leads whether to spend, carry on or hold

Role: worker. Branch: the harness's own (`worktree-agent-<id>`) from `main`. Files it may touch: `crates/claude-usage/`, its lines in
`docs/code.md`, this brief. Another lead is planning a system-wide resource queue in this repo: if its work reaches
`crates/claude-usage/` while you run, say so instead of merging around it.

## Where it stands

Spec written; step 1 in progress.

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
