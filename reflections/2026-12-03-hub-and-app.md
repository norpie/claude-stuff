# Reflection: the hub and app session, 2026-12-03 16:24 to 12-04 02:46

Lead session `66392b62-9916-4d4a-99da-a4d7858c3e48`. It covered the hub probe, `hub` stages 1–8, `app` stages
1–4, then overnight `polish` items 1, 2, 4, 6 and 8 and `notify2` stage 1 on the Note20. Times are local
(+01:00). Written 2026-12-04.

## Verdict

The workflow held. In about ten hours 22 agents landed every deliverable. No stuck sign fired for a worker,
and the overnight phone runs ended cleanly. The costs were lead turns spent on "worker is waiting" notices, one
retry loop of the lead's own, a test phone held too long by one worker, and the Opus/Sonnet split that was used
on only 3 of 17 implementation stages (below).

## Agents

| Agent | Role | Span | Result |
| --- | --- | --- | --- |
| Hub probe | worker | 16:29–16:52 | Four mod API questions answered, including the 30 s fetch cap |
| Hub s1 read side | worker + chore | 17:32–18:00 | Landed; exit met live |
| App s1 Android build | worker | 17:32–17:48 | Landed; installed on the S24 |
| Hub s2 clients | worker + chore | 18:08–18:38 | Landed; TLS, pairing and tokens checked live |
| Hub s3 questions | worker | 18:40–19:02 | Landed |
| App s2 pairing and board | worker | 18:40–19:03 | Landed; the QR camera scan left for the user |
| Hub s4 packaging | worker | 19:10–19:25 | Landed; the lead applied the deploy |
| App s3 transcripts | worker | 19:10–19:41 | Landed; a real notification tap untested |
| Hub s5 actions | worker | 19:50–20:13 | Landed |
| App s4 actions | worker | 20:14–20:32 | Landed |
| Hub s6 history | worker | 20:14–20:53 | Landed; skipped the history fallback through the mod, with its reason |
| Hub s7 start sessions | worker | 20:54–21:25 | Landed; two systemd-only bugs fixed |
| App history paging | worker | 20:55–21:18 | Landed |
| Hub s8 usage and trust | worker | 21:30–21:48 | Landed |
| App new-session screen | worker | 21:30–21:55 | Landed |
| App usage screen | worker | 21:55–22:12 | Landed |
| Polish 1, 4, 8 | worker | 00:33–01:09 | Landed; #8 covered only by a unit test |
| Polish 2, 6 | worker + chore | 00:33–01:40 | Landed; one claim taken back, corrected in `5f4f285` |
| notify2 s1 | worker | 00:33–02:44 | Landed; the hour run passed on the Note20 |

The lead: 376 turns, 204 shell calls, 19 Agent calls, 15 SendMessages, 3 compactions (the user's `/compact` at
17:31 and 22:15, its own at 02:46).

## What worked

- **Parallel pairs.** A hub stage beside its app stage, with "additions only, no new `Event` variant" in both
  prompts. Check-ins found no file overlap all evening.
- **Landing.** `nextest` ran on `main` after each landing (19 runs), and every APK the user was asked to try was
  built from `main` with its time checked (19:06, 19:43, 20:33, 21:19, 22:13, 02:45).
- **Workers corrected.** At 00:44 the `notify2` worker blamed the firewall. The lead found the phone's
  192.168.0.x network couldn't route to jupiter, and had the worker fix its Findings.
- **The night.** Pausing all three workers, moving the phone and resuming took a minute (00:43–00:44). The hour
  run had a written plan and started only after the other worker was done with the phone.

## What didn't

- **Waiting notices.** About 36 of 63 notifications got a lead turn saying only that a worker was waiting on
  its build (three at 18:50–18:58, four at 20:06–20:11). LEAD.md says not to reply to the agent. It says
  nothing about the user, so each became a line of noise for them.
- **The lead's retry loop (18:05).** Rebasing hub s1, a loop retried `cargo --offline` on a failed download
  forever. The user noticed before the lead did. Doing it one step at a time took two minutes.
- **`main` briefly red (19:04).** Hub s3 added a `questions` field that app s2's test fixtures lacked. The lead
  fast-forwarded first and then fixed it on `main` (`881ccdf`), instead of testing the rebased branch before
  landing it. Nothing had been pushed.
- **Phone hogging (00:51–01:22).** The `notify2` worker ran timed checks back to back under the lock while two
  workers waited with built APKs. The lead stepped in at 01:22. The lock rule covers taking the phone, not
  giving it back.
- **The lead's address.** The polish 2/6 worker sent "phone done" to `team-lead`, which failed. The lead is
  `main`, which the `notify2` worker used correctly.
- **The installed hub lagged.** From stage 5 on, app features were tested against temporary hubs only. The
  user's service ran an older build until push, `nix flake update` and a switch, and that step reached
  Waiting on you only at 22:09.
- **Rules against practice.** LEAD.md sends check-ins and routine to `triage` and `chore`. The lead did them
  itself (about 95 git status, diff and log calls), they were cheap, and its context held up. `triage`,
  `investigator` and `strategist` went unused, which fits a session where nothing got stuck.

## Holding work back on the usage forecast

At 01:41 `usage_now` forecast the weekly limit at about 107% by the reset on 12-10 00:00, and the lead held
polish items 3, 5 and 7 under LEAD.md's rule: "above [the pace], start nothing new". It looked at that one
figure, at that moment, and didn't consider what would happen next.

- **The forecast scales the week's profile by recent intensity.** The evening's twenty agents pushed that up, and
  the forecast assumed the burn would carry on. It didn't: the lead was finishing, the user was asleep until at
  least 08:00, and nothing else would run for six hours or more. By 10:51 the same forecast said 88% (range
  52–124%).
- **The night cost almost nothing.** The weekly limit read 20% at 23:00 and 21% from 00:46 to 10:51. Three
  workers, a coder (then a chore) and the hour run on the phone took about one point of the week, and the reset
  was more than six days away with 79 points left.
- **The idle hours were the real cost.** Items 3, 5 and 7 (resume sessions, images in prompts, slash command
  completion) would have cost a few points and been done by 08:00. Instead the user has to start them by hand
  the next day, in hours they could use for something else.

The forecast answers "where does the week end if things go on like this?". The lead's question was different:
"does this work fit in what's left, given what happens next?" Answering that takes three figures the lead had
or could get:
- the headroom: 100 minus the current percent, minus what the user's own use until the reset will likely take
  (the forecast's low end, or the daily budget times the days left);
- the planned work's cost, taken from comparable past work (this night's three workers took about one point);
- the hours ahead with no other use: a night, or the user away.

Unused hours before a reset are lost. Work that fits the headroom with a margin should run while the user is
away, not wait for them.

## Why so few stages used a Sonnet chore

Only hub s1, hub s2 and polish 2/6 used the "spec by the worker, code by a chore" split.

**The workers never decided this. The lead did, and after 18:08 it stopped deciding.** `worker.md` gives the
call to the lead ("When the lead marks the stage as large"), and the workers followed that to the letter.
Every unmarked brief's log says "Not marked large: the worker writes the code itself" (hub s3, s5–s8, app s4
actions, history, start and usage).

The lead's marking went like this:

- 17:27: from `PROPOSAL.md`, the user chose "Only large stages: stages of several steps across many files"
  over "every worker stage", and the rule landed at 17:30 (`15d93e8`).
- 17:31: "For the start, I'd treat hub stage 1 as large, since it covers the mod, the crate and the test
  client." Hub s1 and s2 got "This is a large stage" in both the brief's Role line and the spawn prompt.
- 18:40 to 21:55: twelve spawns (hub s3–s8, app s2–s4) say nothing about size either way. The transcript holds
  no reasoning about size for any of them. Leaving it out made the stage small by default.
- 00:33: all three spawns state it. Polish 2/6 is marked large; polish-quick and notify2 are "Not a large
  stage: write the code yourself".

**The marking didn't follow size.** Lines added under `crates/`, `plugins/` and `nix/` per stage:

| Stage | Files | Lines added | Chore |
| --- | --- | --- | --- |
| App s3 transcripts | 20 | ~3,490 | no |
| Hub s2 clients | 28 | ~3,870 | yes |
| Hub s1 read side | 18 | ~3,125 | yes |
| Hub s7 start | 21 | ~2,110 | no |
| Hub s6 history | 13 | ~1,830 | no |
| Hub s3 questions | 10 | ~1,630 | no |
| Hub s5 actions | 9 | ~1,550 | no |
| App s2 board | 17 | ~1,550 | no |
| App new-session | 11 | ~1,380 | no |
| App usage | 11 | ~1,370 | no |
| App s4 actions | 12 | ~1,060 | no |
| Polish 2/6 | 17 | ~780 | yes |
| Hub s8 usage | 16 | ~750 | no |
| App history | 8 | ~780 | no |

By the user's own wording, "several steps across many files", nearly every stage of the evening qualified.
The largest stage of the session, app s3, ran without a chore, and the smallest marked one, polish 2/6, ran with
one.

**What the split saved where it ran.** Wall time was about the same: hub s1 28 min and s2 30 min, against
18–39 min for unmarked hub stages. Opus use was much lower:

| | Worker output tokens | Worker cache reads |
| --- | --- | --- |
| Hub s1, s2 (with chore) | 49.5k, 46.7k | 8.5M, 5.9M |
| Hub s3, s5, s6, s7 (without) | 103k, 96k, 105k, 129k | 19.2M, 21.1M, 24.2M, 22.3M |
| App s3 (without) | 155k | 32.8M |

The chores' Sonnet output (97.5k, 133k) made up the difference at a lower price. The worker that orchestrates
a chore spends roughly half the Opus output and a third of the cache reads. That matters in a week forecast at
107% by 01:41.

**Causes, in short:**

1. The call sits with the wrong agent. A brief says what to build and how it is checked; the steps, the files
   and their number come out of the worker's reading of the code. The lead sized each stage from the brief's
   wording, before anyone had looked, and the workers had no say.
2. The rule has no test. "Several steps across many files" left the lead to judge each time, and nothing made
   it judge.
3. Silence meant "not large". The lead had to say "large" to get the split; leaving it out cost nothing and
   got no notice.
4. Unmarked workers wrote no spec at all, so nobody saw that hub s7 or app s3 had as many steps as hub s1.
5. The 17:32 compaction came straight after the rule was written. The lead applied it to the two stages it
   started right then. From 18:40 on it was writing briefs from the previous ones, where the Role line no longer
   carried the mark. This part is a guess: the transcript gives no reason.

**The chore role didn't fit either.** `chore` is for any well-specified change, so a worker using it for its
steps had to spell out the protocol in each call: rebase onto my branch, do only this step, report and wait.
The hub s1 and s2 workers did; the lead's 17:31 rule told them to.

## Proposed changes

1–3 are drafted on this branch (`coder.md`, `worker.md`, `chore.md`, LEAD.md, AGENTS.md, the brief template,
and the hook renamed to `spawn-helpers-only.sh` so workers may start a coder), in this repo and `workflow/`.
4–11 need the user's go-ahead.

1. **The worker decides, after writing the spec.** Every implementation worker writes its brief's Steps before
   any code. Three or more steps that write code go to a coder; fewer, probes, and work that is mostly runs and
   finding causes stay with the worker. The Steps' last line says which and why.
2. **The lead doesn't size stages.** It overrides the worker in the brief, with the reason, only for what the
   worker can't see: usage above pace, or a shared resource such as the test phone.
3. **A `coder` agent** (Sonnet, own worktree, no Agent tool) built for this. It knows the protocol itself: on
   each step it rebases onto the worker's branch, does only that step in its files, runs the step's check and the
   lint, commits, and reports the output without diagnosing it. It stops on a missing file, an unsettled choice,
   a check still failing after two fixes, or a spec that contradicts the code. The worker's call shrinks to the
   brief's path, its branch and a step number. `chore` loses its step paragraph and stays for one-off changes.
4. **Waiting notices:** no reply to the agent and no line to the user; the lead ends the turn.
5. **The lead's address:** `worker.md` and spawn prompts say to message the lead with `SendMessage` to `main`.
6. **Landing back-to-back branches** that touch a shared type: run the lint and tests on the rebased second
   branch before fast-forwarding `main`.
7. **No retry loops** around a failed command: the failure stops the loop and gets read.
8. **Shared device lock:** release between timed checks; a hold over about 10 minutes is cleared with the
   lead first.
9. **Check-ins:** LEAD.md says the `git diff --name-only` check stays with the lead, and keeps `triage` for
   logs and large files.
10. **Deploys:** after a landing that changes an installed service (hub, mod), the deploy steps go into
    Waiting on you at once.
11. **Usage, looking ahead.** Replace "above the pace, start nothing new" with a check of the work against the
    headroom. Before holding work back, the lead compares the work's cost, from comparable past runs, with what's
    left before the reset after the user's likely own use, and counts the idle hours ahead (night, the user
    away). If it fits with a margin, it starts. The forecast's figure alone is never the reason, since a busy
    evening inflates it. When the lead does hold work back, it writes the figures it compared into `STATUS.md`.
    A separate item for the `claude-usage` milestone: a forecast that knows when the user is away, or that damps
    short bursts, so the figure misleads less in the first place.
