# Brief: two hosts poll the API seconds apart instead of one skipping

Role: chore. Branch: `worktree-m1-phase` from `main`. Files it may touch: `crates/claude-usage/src/daemon.rs`,
`tests/daemon.rs`, `tests/shared.rs`. No other agent is running.

## The symptom

Stage 7's skip rule (skip the API when any host's reading is under 80% of the interval old) doesn't fire
between jupiter and mars: on 2026-11-29 both polled every 5 minutes about 2 s apart (`~/persist/claude-usage/
{jupiter,mars}/readings-2026-11.jsonl`: mars 22:19:35Z and 22:24:41Z, jupiter 22:19:37Z and 22:24:43Z), and
`journalctl --user -u claude-usage` on jupiter shows no skipped poll since 22:30. Syncthing takes longer than
2 s to deliver the other host's reading, so each sees no fresh reading and polls; the 5% jitter isn't enough
to break the lock-step.

## What a good answer looks like

After each poll (and each skip), if another host's latest reading is less than half an interval from this
host's own last poll, move this host's next poll so it lands about half an interval after the other
host's latest reading (plus the existing jitter); otherwise keep the normal delay. Two hosts then settle half
an interval apart: one polls, the other finds that reading 2.5 minutes old (synced by then), under the
80% threshold, and skips. If the polling host stops, the other's readings go stale and it polls again.
Never shorten a delay below a minimum (say 30 s), and leave backoff and `Retry-After` delays alone.
Write the delay decision as a pure function and test it: two hosts starting in lock-step separate within a
couple of polls and then make one API call per interval between them (simulate with a clock and a sync
latency of tens of seconds); a lone host keeps its interval; a host whose peer stops resumes polling.
Lint and `nix develop -c cargo nextest run --workspace` pass. Stop any process you start; never call the
API. Write findings under Findings.

## Findings
