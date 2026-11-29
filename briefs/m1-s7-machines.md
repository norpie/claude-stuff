# Brief: milestone 1 stage 7, forecasts from every machine's usage

Role: worker. Branch: `worktree-m1-machines` from `main`. Files it may touch: `crates/claude-usage/src/store.rs`,
`src/daemon.rs`, `src/main.rs`, a new `src/shared.rs` (and `src/lib.rs` to add it), `tests/store*.rs`,
`tests/daemon*.rs`, new `tests/shared*.rs`, `nix/home-manager.nix`, and the Cargo files for a dependency.
No other worker is running.

## The symptom

What has to exist at the end: stage 7 in `plans/MILESTONE1.md` and decision 10. Read both, and the log's last
three entries. In short: each daemon appends its own new buckets and readings to
`<shared>/<host>/buckets-<YYYY-MM>.jsonl` and `readings-<YYYY-MM>.jsonl`, imports the other hosts' files into
the store with a `host` column, skips its API poll when any host stored a reading within 80% of the interval,
and is configured by `--shared-dir` and `services.claude-usage.sharedDir`.

## The evidence

- The shared dir will be `~/persist/claude-usage`, synced by syncthing between jupiter, venus, mars and luna.
  Syncthing writes a received file to a temp name and renames it, so a reader sees whole versions of a file,
  but a version can end in a partial line if the sender was mid-append.
- The API answers 429 often even at one poll per 5 minutes from one host (journal of
  `claude-usage.service`, 20:48Z, 21:03Z, 21:13Z on 2026-11-29); Claude Code probably uses the same endpoint
  and token. So the skip-if-fresh rule matters: three hosts must not triple the rate.
- The store has numbered migrations (now 3); the ingester's state and buckets are in it; `daemon::forecasts`
  is the one call into the predictor and takes snapshots and buckets, so merged data goes in there with no
  predictor change. The predictor's "elsewhere" stream will shrink on its own once other hosts' tokens are
  in the buckets.
- A real daemon runs as a systemd user service with its database at `~/.local/state/claude-usage/usage.db`
  (schema 3). Your migration must upgrade it; test the upgrade on a schema-3 file made by the current code.
  Don't touch the real state dir or `~/persist`; use temp dirs.

## What was ruled out, and how

- Syncing the raw JSONL (see the log): too large, and two-way sync into `~/.claude/projects` breaks
  `/resume` and spreads one machine's cleanup to the others.

## What a good answer looks like

- Export after each ingest and each stored reading; the own host's existing local history is exported once
  on the first run with a shared dir (so other hosts get the past too). Appends are whole lines written
  with one `write` call and an fsync.
- Import every poll, incrementally (stored offset per file, partial last line held back, a file that
  shrank re-read from the start with the key making it idempotent), never the own host's folder.
  Buckets keyed by host, minute and model; readings deduplicated by fetch time (within a second) across
  hosts. Malformed lines skipped and counted.
- Poll skipping as in the plan, with a little jitter; the log line says when a poll was skipped and why.
- Hostname from `gethostname` (or `/etc/hostname`), overridable with `--host`.
- `nix/home-manager.nix`: `sharedDir` option (null default) passed as `--shared-dir`.
- Tests: two hosts in temp dirs exchanging files: merged buckets equal the sum, nothing doubles on
  re-import or after a restart, a partial line completes on the next read, the skip rule, the schema-3
  upgrade. Lint and `nix develop -c cargo nextest run --workspace` pass; `nix build .#claude-usage` passes.
- A live check with two daemons on this machine against temp state and shared dirs with different
  `--host`, at a long interval (600 s or more) so they don't add to the 429s, and their `state.json`s
  compared in Findings.

## Findings
