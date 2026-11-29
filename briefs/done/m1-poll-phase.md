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

Stopped before implementing: the rule as the brief states it doesn't settle two hosts, so it needs a decision.

I simulated two hosts (interval 300 s, jitter 0-5%, skip rule at 80%, peer readings visible after a sync
latency of 20, 40 and 60 s, host b starting 2 s after host a) with the "shift next poll to half an interval
after the peer's latest reading" rule. Both hosts see the other's previous reading, so in lock-step both
compute nearly the same target and move together; jitter decides whether they end up apart. Over 12 seeds
the number of API calls less than 120 s after another host's call among the last 20 calls was 0 to 10 per
seed: 8 of 12 seeds still double-poll at 40 s latency. Allowing the shift to be earlier or later doesn't
change this, since the move is symmetric.

What did settle: only one host shifts. With a tie-break where the host whose name sorts later is the only one
that moves (and only later, never earlier, when the peer's reading is 0 to half an interval before its poll:
extra wait = half - phase, where phase = (now - peer reading) mod interval), all 12 seeds at all three
latencies reached 0 double polls, one API call per interval between the two hosts. The peer reading counts
only if it is under 2 intervals old and not in the future, so a stopped peer is ignored and the lone host
resumes its own cadence.

Question for the lead: is the tie-break by host name (`Shared::host()`, already known to the poller)
acceptable? Without it the symmetric rule can't meet "separate within a couple of polls". It needs a small
`Store::latest_peer_fetch` (newest snapshot with `host != ''`) in `store.rs`, outside the files the brief
allows, because `latest_fetch` returns the newest of all hosts, which after this host's own poll is its own.
No code was changed; the sketch of the pure function is `stagger(delay, now, peer, interval)` returning
`delay + (interval/2 - phase)` when `phase < interval/2`, else `delay`.

## Result (approved: tie-break by host name)

The lead approved the name tie-break and the generalisation to more hosts. Implemented as
`daemon::stagger(delay, now, me, peers, interval)` (pure) and `Store::peer_fetches()` (newest reading per
other host). `Poller::poll` applies it after an `Ok` or `Skipped` outcome only, before the jitter; backoff,
`Retry-After` and the expired-token delay are untouched. Hosts with a reading under 2 intervals old, plus this
host, are ranked by name; rank r of n aims for r * interval / n after the first host's latest reading and
waits longer (never shorter) when it would come earlier in the cycle; rank 0 never moves.

Tests: unit tests for `stagger` (lone host, rank 0, two hosts, stale and future readings, three and four
hosts), a store test for `peer_fetches`, a real-`Poller` test in `tests/shared.rs`, and a simulation in
`tests/daemon.rs` (clock in milliseconds, readings visible to other hosts after a sync latency, the 80% skip
rule, 0-5% jitter, 12 seeds each at 20, 40 and 60 s). Two hosts started 2 s apart, and three hosts started
2 s apart, end with one API call per interval and no two calls under 120 s (two hosts) or 100 s (three)
apart. Convergence is slower than "a couple of polls": the worst case (latency 60 s, seed 2) still showed
paired calls until about 4500 s (15 intervals); the tests check from 6000 s on. The cause is the blind spot
where the later host sees the first host's previous reading at a phase near 0 or the full interval and
doesn't move until jitter pushes it across. Left as is.
