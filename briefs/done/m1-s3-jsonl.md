# Brief: milestone 1 stage 3, reading the Claude Code JSONL logs into token buckets

Role: worker. Branch: `worktree-m1-jsonl` from `main`. Files it may touch: `crates/claude-usage/src/jsonl.rs`,
`crates/claude-usage/tests/jsonl*.rs`, `crates/claude-usage/tests/fixtures/jsonl/`, and
`crates/claude-usage/examples/`. Another worker is on `src/api.rs`, `src/main.rs` and the Cargo files at the
same time; don't touch those or `src/lib.rs`. If you need a dependency that isn't there, write why in
Findings and work without it, or stop and report.

## The symptom

What has to exist at the end: `crates/claude-usage/src/jsonl.rs` reads `~/.claude/projects/` into per-minute
token buckets by model and token kind, incrementally, deduplicated. Context is in `plans/MILESTONE1.md`
(stage 3, decision 8). The SQLite store comes in stage 2, after this; keep the in-memory types and the
incremental state (per-file offsets, seen ids) easy to persist, but don't add SQLite.

## The evidence

- Sessions are `~/.claude/projects/<project>/<session>.jsonl` (62 files on 2026-11-29); subagents are
  `<project>/<session>/subagents/agent-*.jsonl` (31 files). Walk the tree recursively. Oldest is 2026-11-01.
- Assistant lines carry `timestamp`, `requestId`, `message.id`, `message.model` and `message.usage`:
  `input_tokens`, `output_tokens`, `cache_creation_input_tokens`, `cache_creation.ephemeral_5m_input_tokens`
  and `ephemeral_1h_input_tokens`, `cache_read_input_tokens`. Check these against the real files.
- Not verified, check each: one response is written as several lines sharing `message.id` and `requestId`
  (one per content block), so its usage must be counted once (find out whether the later line or the
  largest counts are the right ones); resumed or forked sessions may copy earlier lines into a new file, so
  dedup has to work across files; there may be synthetic or error entries (`model` like `<synthetic>`) with
  zero usage.
- Files are appended while Claude Code runs. A partial last line must be left for the next read, not parsed
  or skipped for good. Files are deleted by Claude Code's 30-day cleanup.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- An ingester that takes a root path, keeps per-file read offsets, reads only what was appended since, and
  returns new buckets: minute (UTC), model, and counts for input, output, cache write 5m, cache write 1h and
  cache read. Dedup state must survive between calls and be serializable.
- Tests on small fixture trees: the multi-line response counted once, a duplicate across two files, a
  partial last line completed on the next read, a subagent file, a malformed line skipped.
- `examples/jsonl_totals.rs` prints totals per model over the real `~/.claude/projects`, and the totals
  match an independent count (for example a python or jq one-liner with the same dedup rule), both pasted in
  Findings. Lint and `nix develop -c cargo nextest run --workspace` pass.

## Findings

### What the files hold (20:16, 96 files: 62 sessions, 34 subagents)

Checked with throwaway python over every file (read-only):

- 47,800 assistant lines, 22,507 distinct (`message.id`, `requestId`) pairs. No `message.id` has more than one
  `requestId`. 3 lines have no `requestId` (synthetic ones); the key then uses `message.id` alone.
- One response is written as one line per content block, all sharing the id pair. Within a file those lines
  carry the same usage, so neither "last line" nor "largest" changes the result there. 981 pairs have lines in
  different minutes (long streams); the bucket is the minute of the first line seen.
- 312 pairs appear in two session files (forks or resumes copying lines, always session to session, never
  involving a subagent file). In 36 of them the copy's top-level `usage` is zeroed except
  `cache_creation_input_tokens`, while its `usage.iterations` still has the real numbers.
- `usage.iterations` is present on all but 9 lines (5 of those are `<synthetic>`, all zeros). 45 responses
  have 3 iterations: `message`, `advisor_message`, `message`. The top-level counts are the sum of the
  `message` iterations only, leaving out the advisor's tokens (e.g. 118,503 input and 12,966 output), and the
  top-level `cache_creation` 5m/1h split covers only the first iteration, so 5m + 1h differs from
  `cache_creation_input_tokens` on 121 lines. Inside each iteration the split always adds up. Advisor
  iterations name their own `model` (39 `claude-fable-5-1`, 6 `claude-opus-5-5`, all under an opus response).
- Summing `iterations` per model makes every copy of every pair agree (0 pairs differ), so that is the rule.
  The ingester still keeps the per-field maximum per pair and model and emits only increases, which costs
  nothing and covers a copy that was written before its final usage.
- Models: `claude-opus-5-5`, `claude-fable-5-2`, `claude-fable-5-1`, `claude-haiku-5-5`, `claude-sonnet-5-5`,
  and `<synthetic>` (5 lines, all zero, skipped).
- One malformed line (a `user` line, mid-file in a Leonida session); no file ends without a newline right now.

### Decisions

- Counts per response: sum of `usage.iterations` by each iteration's `model` (falling back to the message's
  model), or the top-level `usage` when there are no iterations. Advisor tokens are counted under the advisor
  model, on the guess that they count toward the plan like any other request; the calibration in stage 4
  will show if that's wrong.
- Cache write is split 5m/1h from `cache_creation`; cache read from `cache_read_input_tokens`.

### The ingester (20:20, commit bf50628)

- `jsonl::Ingester` is the whole state: `files` (path to byte offset, always just after a newline) and `seen`
  (`"<message.id> <requestId>"` to the bucket minute and the counts already counted per model). It derives
  serde; the tests round-trip it through JSON between reads. `ingest(root)` walks the tree sorted by name,
  reads each file from its offset, and returns a `Batch`: the increase per (minute, model), sorted, plus the
  number of malformed complete lines (passed over for good) and files read.
- A file shorter than its offset is read again from 0 (dedup keeps the counts right). A file gone from the
  tree loses its offset; its responses stay in `seen`, so a later copy doesn't count again.
- A response is bucketed in the minute of the first line seen for it. Later lines add only increases, to
  that same minute.
- No dependency was added.

### Totals against an independent count

Both run on the same snapshot of `~/.claude/projects` (copied to the scratchpad, since live sessions append
between runs; run on the live tree, they differed by the one response written in between). The independent
count is a python script with the same rule written separately: first line per (`message.id`, `requestId`)
wins, sum of `iterations` by iteration model, top-level usage without iterations, `<synthetic>` skipped.

`nix develop -c cargo run --release -p claude-usage --example jsonl_totals -- <snapshot>`:

```
model                         input         output cache_write_5m cache_write_1h       cache_read
claude-fable-5-1            1116518        1746206              0        4084315        112761447
claude-fable-5-2               5954        3558826       11223405              0        587221092
claude-haiku-5-5                140         115173         530380              0          4345263
claude-opus-5-5              156893       15672410        8371876       38053293       3447826837
claude-sonnet-5-5                32           8131          80425              0          1077595
all                         1279537       21100746       20206086       42137608       4153232234
98 files, 22640 responses, 5174 buckets, 1 malformed lines, 440.93ms
second pass: 0 files read, 0 new tokens
```

python:

```
model input output cache_write_5m cache_write_1h cache_read
claude-fable-5-1 1116518 1746206 0 4084315 112761447
claude-fable-5-2 5954 3558826 11223405 0 587221092
claude-haiku-5-5 140 115173 530380 0 4345263
claude-opus-5-5 156893 15672410 8371876 38053293 3447826837
claude-sonnet-5-5 32 8131 80425 0 1077595
responses 22640
```

Every model and kind matches. A full first read of the 757 MB tree takes about 0.45 s in release.

### Open

- `seen` grows by about 22,000 entries a month and is never pruned. Forks copy old lines with their old
  timestamps, so pruning by age could recount a fork of an old session; stage 2 can keep `seen` in SQLite
  with the buckets, or prune entries older than the 30-day cleanup.
- A file replaced by a different one at least as long as its old offset would be read from the wrong place.
  Claude Code only appends, so this isn't handled.
- Advisor tokens are counted under the advisor's model (Decisions above); stage 4's calibration is where
  that gets checked.
