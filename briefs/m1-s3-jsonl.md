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
