# Usage over the week of 12-03 to 12-10

Written 12-09 02:26, three quarters into the weekly window (12-02 23:00Z to 12-09 23:00Z), at 74% of the
weekly all-models limit. Of that 74%, 66.6% is in the Claude Code logs of this machine; the other 7.4% came from
claude.ai or other apps and can't be broken down. All figures below are percent of the weekly limit, weighted
like the usage daemon (list price per token kind, Fable at its fitted factor of 1.95); the scripts reproduce the
daemon's total for the window to within 0.3%.

The scripts are in `2026-12-09-usage-week/`: `scan.py` then `an.py` and `an2.py` for the split by mode,
`scan2.py` then `an3.py` for the rest. They write to `/tmp/usage-week/`; `START` in `scan.py` sets the window.

## Where the week went

| Kind of task | % of week |
| --- | --- |
| Building (worker, coder, chore) | 30.5 |
| Investigating (investigator, -opus, on Fable or Opus) | 20.7 |
| Lead conversations | 10.5 |
| Planning (strategist, surveyor) | 4.4 |

By when, with "present" meaning a prompt typed or a phone answer in any session in the last 30 minutes:

| Mode | % of week | Active hours | % per hour | Mostly |
| --- | --- | --- | --- | --- |
| User present | 39.5 | 90 | 0.44 | building 54%, the lead 20%, investigating 20% |
| Tandem, left running (nights, one day) | 20.3 | 36 | 0.56 | investigating 64%; a third on Fable |
| Other work after the user left | 6.7 | 27 | 0.25 | `claude` workers finishing |

The tandem nights:

| Night | How it was started | Spend | Per hour |
| --- | --- | --- | --- |
| 12-02 → 03 | planned in conversation, no `/goal` | 10.4% in 7.5 h | 1.38%, Fable investigators 6.7% |
| 12-06 → 07 and the next day | planned, no `/goal` | about 4.0% | about 0.3% |
| 12-07 → 08 | `/goal` | 4.3% from 00:30 to 08:33 | about 0.5% |
| 12-08 → 09 | `/goal` | 0.6% by 02:00 (still running) | |

A `/goal` night costs about what a working day does per hour. The night's lead takes 7% of it; its agents take
the rest.

## Findings

- **The conversation is cheap; what it starts is not.** 501 prompts cost 8.1% in the lead's own tokens: a median
  of 0.007% a prompt, mean 0.016%. A prompt sent when the lead's context is past 150k costs 0.042% on average,
  against 0.009% under 60k.
- **A few runs carry the week.** 270 agent runs, median 0.09% each, but the top 10 cost 16.9% and the top 20
  23.1%. The top runs nearly all reached about 315k context, so they ran into compaction. The two Fable
  investigators of 12-02 (ROUTE-GLITCH finish 6.7%, MESH-VRAM 2.6%) cost 9.2% between them.
- **Per run by type:** Opus worker median 0.14% (138 runs, 26% of the week in total), Opus investigator 0.56%,
  Fable investigator 4.6%, Sonnet coder 0.06%, surveyor 0.35%, Fable strategist 0.73%.
- **Cost per call follows context size.** Per call, in thousandths of a percent: 0.96 under 50k, 1.7 at
  100–150k, 3.4 at 200–300k, 4.2 past 300k. Calls past 200k are 26% of the week.
- **Re-reading the cache is most of the cost.** Cache reads are about two thirds of the spend in every mode
  (86% of a night lead's), output 15–18%, cache writes most of the rest.
- **Many calls do little.** 26% of calls write under 200 output tokens and cost 13.9%, 8.7% of it on Bash steps.
  Each such step still re-reads the whole context.
- **Cache expiry during waits.** Cache writes are 11.6%; 3.5% of that is an agent rewriting its context after
  more than 5 minutes idle (the 5-minute cache has lapsed), mostly gaps of 5–15 minutes on tandem builds and
  runs.
- **Command output fills the contexts.** Bash returned 89% of all tool-result text (56M characters, about 2k a
  call). Agents also read 918 images, mostly tandem screenshots. All of it stays in context for every later call.

## To investigate, largest first

1. **A cost limit for investigators.** After about 1% or 2 hours, an investigator writes its state to the brief
   and stops for the lead to decide whether to go on. The top 20 runs are 23% of the week, and the "when work is
   stuck" signs don't catch a long run that still makes progress.
2. **Hand off to a fresh agent at about 150k instead of running to compaction.** Calls past 200k are 26% of the
   week at up to 4× the per-call cost of a fresh agent. The brief already carries the state; check what a
   handoff loses compared with a compaction.
3. **Fable investigators only on escalation, and checked against their result.** Two runs cost 9.2% on one
   night. Did ROUTE-GLITCH and MESH-VRAM produce fixes that held? That answer decides whether this is waste or
   the price of a hard problem.
4. **Measure cost per result.** Match agent runs to briefs and git history: spend per brief closed, per commit
   landed, and on work later reverted or parked. Without this, points 1–3 are judged on cost alone. A `triage`
   job.
5. **Shorter command output.** A rule or hook for `tail`, quiet flags and `grep` over whole logs, and a look at
   which commands return the most text (likely build and test logs on tandem). Screenshots: downscale them, or
   compare them by script before an agent reads them.
6. **Fewer one-step calls.** Batch checks into one command or a state script; find the agents with the most
   calls under 200 output tokens and see what they were doing.
7. **Cache during waits.** Either keep waits under 5 minutes or give subagents the 1-hour cache (2× input price
   to write against 1.25×, so it pays only for agents that idle 5–60 minutes, as the tandem ones do). Check
   whether Claude Code allows the 1-hour cache for subagents.
8. **Opus workers against Sonnet coders.** Workers are the largest category at 26%. See which worker runs were
   mostly spec'd steps that a Sonnet coder could have done at about half the per-run cost.
9. **Lead context.** Compact the leads earlier, or start fresh leads more often; prompts past 150k cost 4.5× as
   much. The lead is only 10.5% of the week, so this matters less than it feels.
10. **The 7.4% outside Claude Code.** claude.ai, the desktop app or another machine; find out which before the
    next window.

## Follow-up, 12-09 16:33 (items 1, 3, 4 and 7, 10 above)

Read-only jobs; their scratch output is in `/tmp/usage-result/` and `/tmp/usage-elsewhere/`.

- **Cost per result (4).** Logs at 15:27Z: 75.8% of the week over 402 runs. Of the 62.2% matched to briefs, 72%
  went to briefs whose work landed, 22% to briefs still open (29 of them, mostly tandem investigations), 4% to
  a finding only (MESH-VRAM) and 1% reverted (FRAMEGEN-PACE). Leads 12.0%, unmatched 1.7%. Per closed brief:
  worker 0.18%, coder 0.085%, chore 0.055%, Opus investigator 0.42%, Fable investigator 2.55%. About 0.07% per
  landed code commit. Runs that hit compaction: 58 of 402, carrying 40.5% of the spend; 18 of the top 20.
  Parked work is undercounted (184 deleted branch names), and investigators' "landed" means their shared
  branch landed, not that they wrote the code.
- **The Fable runs (3).** ROUTE-GLITCH found the mechanism two Opus runs hadn't and left `busy` in use (2
  glitch frames in 10 runs against 11–14), but not zero, and SCRAMBLE (12-08) is likely the same race. Four
  compactions, ran to 07:01. MESH-VRAM landed nothing: the page-mapping finding ended the approach, and most
  of its cost came after it; `briefs/done/KIND-C.md` had warned of the same. Both argue for a stop to check in
  with the lead more than against Fable.
- **The 7.4% (10).** Not claude.ai, cowork or the desktop app: the API's breakdown puts 100% on Claude Code in
  every reading. Mars 0.2 points. About 3 points are the all-models scale fitting low (0.02356 against the
  share data's 0.0247, 5%). About 4 points are unexplained, a steady 10% of jupiter's spend; venus was off all
  week (user), which left a token-weight error as the likely cause. (12-10: it is the daemon's
  scale fit, about 10% low; the logs account for all but about 1.5 points. `briefs/done/usage-scale-low.md`.) Mars's shared buckets stop at 12-08 14:45Z.
- **1-hour cache (7).** `experimental: cacheTtl: 1h` in an agent's frontmatter, or
  `CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL=1h` for all (https://code.claude.com/docs/en/prompt-caching.md).
  Leads already get 1 h on the plan; subagents wrote 86.6M tokens at 5 m and none at 1 h in three days. Writes
  at 1 h cost 2× input against 1.25×, so all subagents at 1 h would add about 6% of a week to save 3.5%; only
  agents that idle 5–60 minutes gain.

### How fast agents reach 150k (16:43; `ctx.py`, `fill.py`, `out.py`)

167 of 321 subagent runs reached 150k context, at a median of 9 minutes and about 50 calls (31% of their run
time), starting from 15–20k. Investigators: 7 minutes, 40 calls; 20.1 of their 22.7% came after 150k, and 81 of
645 edits and 14 of 297 commits before it. Workers: 10 minutes; 16.3 of 29.1% after, 248 of 780 commits
before. Coders: 11 minutes; 104 of 206 commits before. So a handoff at 150k would stop most runs before their
first result. The climb is steady, about 2.5k a call: up to 150k, a run's context is roughly its own output
(35–53k tokens) and tool output (35–49k), and Bash output is 64–86% of the tool output (log and file reads
through grep, cat, tail and sed). Investigators also read briefs: tandem's `FRAMEGEN-GHOST-2.md` is 191k
characters (about 48k tokens), `SCRAMBLE.md` 67k, `ROUTE-GLITCH.md` 62k.

### Workers against coders (17:09; `deleg.py`)

59 worker runs handed steps to a Sonnet coder: 12.9% of the week in the workers and 4.8% in their coders,
for 966 code edits (183 by the workers). 110 workers built alone: 16.5% for 940 code edits. Per code edit
(any Edit or Write outside `.md`, `.txt` and `.json`) that is 0.0184% against 0.0176%: no saving. A delegating
worker still costs a median 0.147% while making 2 edits itself; the spec, the review of each step and the
fast-forwards take what Sonnet saves. The 0.085% per brief for coders counts only the coder, not the
worker behind it. Edits are a rough measure of work, and the delegated briefs may be larger.

### What the command output is (17:24; `bashout.py`, `reread.py`)

32,003 Bash results, 66.4M characters, every project, leading `cd` ignored. Reading files makes up most of
it: `sed -n` 29.6%, `cat` 17.8%, `grep` 13.0%, `ls` 3.2%. Tests and builds are 2.7% and 2.6%, at about 800
characters a call, so they are already quiet. git 10%, python scripts 5.6%. 12% of calls return over 5k
characters and carry 58% of the text; almost none reach the 30k cap. Re-reading a file already read in the same
session is 18% of single-file reads, about 4% of all output. So most of the output is deliberate reading of
code and notes, and quiet flags or a cap on output would save little; the long tandem briefs read in large
`sed -n` ranges are the clearest excess.

### The small calls (17:27; `small.py`, `notool.py`)

Logs at about 17:30: 38,646 calls, 10,060 of them under 200 output tokens (thinking included), costing 16.3% of
the 77.5% logged. Each one's cost is the context it re-reads. What they did: a turn that ends with no tool
3.5% (mostly a subagent waiting on a background task or its coder's message, or the lead on a notice);
reading files and searching (`sed`, `Read`, `cat`, `grep`, `tail`, `ls`) 7.5%; waits and locks 0.6%; builds
and tests 0.5%; the rest in small amounts (git, `date`, `ps`, ToolSearch). Only 211 small calls used more than
one tool at once. 48% stand alone between larger calls, 25% come in pairs and 27% in runs of three or more.
Waiting can't be batched, but consecutive small reads can go out as parallel tool calls in one turn.

### Waits and the cache (17:31; `gaps.py`, `ttl.py`)

The 45-minute Bash limit (12-02 12:52) did no measurable harm. In subagents, a command still goes to the
background after 3 minutes, and since 11-29 only 8 of 447 gaps over 5 minutes were a tool call running
in the foreground. The rest were turns that ended to wait: woken by a background task's notice (mean gap 12
minutes) or by a message, mostly a coder's step report (24 minutes). In the lead, a foreground command of up
to 45 minutes stays inside the lead's 1-hour cache. The rewrite after a gap was 3.4% of this week, 5–9% of
subagent spend a day. A 1-hour cache for subagents writes at 2× instead of 1.25×: over this week workers
would break even (5.79% of writes at 5 minutes against 5.75% at 1 hour), and investigators (3.16 against 3.74),
coders and the rest would pay more. Not worth setting for any agent type.

### The leads' context (17:33; `lead.py`)

Leads were 12.4% of the week. Per call, in thousandths of the week: 1.2 under 100k, 1.6 at 100–150k, 2.1 at
150–200k, 2.7 at 200–300k, 3.6 at 300–400k, 4.6 past 400k. Calls past 150k: 2,006 of 7,348, costing 5.2%.
Compactions: 58 of 64 were the lead's own (2 automatic, 4 untagged) (`compact` or `/compact`); all of them triggered at a median 116k, leaving a median 34k.
The tandem lead's 13 compactions were 12 of its own over several nights; its cost is its length, not
the compactions. The auto-compaction window is 350k, and 500k for Opus (`modelSettings` in
`~/.claude/settings.json`), so a lead on Opus that doesn't compact itself reaches 400k+ (the tuidom lead,
465k, once). Holding every lead under about 150k would have cost about 2.5% instead of 5.2%, less the
compactions themselves.
