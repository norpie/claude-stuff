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

Worker, 2026-11-29 22:50. Branch `worktree-agent-af500604dc72f45e2` (the harness named it; the brief
said `worktree-m1-machines`), from `f4b2837`.

### What was built

- `src/shared.rs`: the exchange. `<dir>/<host>/buckets-<YYYY-MM>.jsonl` holds one line per bucket delta
  (`minute, model` and the five counts, filed by the minute's month); `readings-<YYYY-MM>.jsonl` holds one
  `Snapshot` JSON per line, filed by fetch month. `Shared::sync` runs every poll: the one-time history
  export, then the outbox flush, then the import.
  - **Export.** New local buckets and readings go into a `shared_outbox` table *in the same transaction*
    that stores them, so a failed write, a missing shared dir or a restart loses nothing. A flush appends
    each file's queued lines with one `write` and an `fdatasync`, then deletes them from the queue. Every
    flushed line starts with `"seq":<outbox id>` (AUTOINCREMENT). After a crash between the append and
    the delete, a file that already ends in exactly those lines is skipped, so lines are neither doubled
    nor lost. The first run with a shared dir writes the whole local history, one temp file plus rename
    per month, and then marks it done (`shared_exported`, keyed by host) and empties the queue. A crash
    before the mark just rewrites the same files.
  - **Import.** Reads the folders other than the host's own that don't start with `.` (so `.stversions`
    and `.stfolder` are skipped), and only files named exactly `buckets-YYYY-MM.jsonl` or
    `readings-YYYY-MM.jsonl` (syncthing's temp and conflict files are ignored). Each file is read from
    its stored offset (`shared_files`) up to the last newline. A file shorter than its offset is read
    again from the start. Any read from offset 0 first deletes that host's buckets in that file's month,
    so a re-read can't double count. Lines that don't parse, or whose time is outside the file's month,
    are skipped and counted. Readings within 1 s of any stored reading are dropped.
- `src/store.rs`, migration 4: `snapshots.host` (`''` for this machine), `token_buckets` rebuilt with key
  `(host, minute, model)` plus an index on `minute`, and the tables `shared_files`, `shared_outbox`,
  `shared_exported`. `buckets()` sums over hosts, so `daemon::forecasts` and the predictor are unchanged.
  `snapshots()`/`latest()` return every host's readings.
- `src/daemon.rs`: with a shared dir, each poll syncs first, takes a newer imported reading as `last`,
  and skips the endpoint when the newest reading from any host, its own included, is under 80% of the
  interval old. A reading more than one interval in the future doesn't count, which covers a host whose
  clock is far ahead. A skipped poll keeps status `ok`. Every delay gets up to +5% jitter. `state.json`
  gains `shared` (host, `snapshot_from`, `skipped` with the reason, `exported_lines`, the import counts,
  `error`) with `serde(default)`, so `STATE_VERSION` stays 2. The log line says
  `skipped the poll: live-a read the usage 16s ago`, plus the import counts. While the shared dir doesn't
  exist, each poll gives one warning, works alone and keeps queuing, and exports once the dir appears.
- `src/main.rs`: `--shared-dir` (an empty value means none) and `--host`. The host defaults to
  `/proc/sys/kernel/hostname`, then `/etc/hostname`; no libc dependency was added.
- `nix/home-manager.nix`: `services.claude-usage.sharedDir` (null by default; it must be an absolute path,
  since systemd doesn't expand `~`), passed as `--shared-dir`. I checked it with `lib.evalModules` and stub
  `home`/`systemd` options. ExecStart is `… daemon --interval 300 --shared-dir /home/norpie/persist/claude-usage`,
  and without the flag when the option is null.
- An older bug turned up in the live check and is fixed in `974a27e`. A poll's `now` is taken before the
  fetch, so the forecast's range `snapshots(from, now)` left out the reading just fetched. A fresh
  database's first poll therefore had no forecast, and later polls forecast from the previous reading.
  The forecast now runs at `max(now, latest.fetched_at)`.

### Tests

- `tests/shared.rs` (8 tests). Two hosts in temp dirs exchange files through real `Poller`s: the merged
  buckets equal the direct sum of each host's logs, with the same minute and model on both hosts. Nothing
  doubles over re-polls, a restart of both hosts, or new tokens on one host. A shrunk file (rewritten
  with fewer lines) is re-read without doubling. A partial last line completes on the next read, and
  malformed lines and lines outside the file's month are counted. The skip rule: 479 s skips and 481 s
  polls at a 600 s interval, the endpoint isn't called, a restarted host skips on its own fresh reading,
  and the delay is within [interval, +5%). Readings within a second are deduplicated. The pre-sharing
  history is exported once, and the other host gets all of it. A missing shared dir means working alone
  until it appears.
- `tests/store.rs`: `a_schema_3_database_from_the_previous_build_is_upgraded` runs on
  `tests/fixtures/schema-3.db`, written by the `f4b2837` build with a throwaway example that wasn't
  committed: the fixture snapshot plus an ingest of `tests/fixtures/jsonl`. After the upgrade the snapshot,
  the buckets and the ingester state are kept, a re-ingest adds nothing, and new tokens add up under the
  new key. The schema 1/2 upgrade tests now expect version 4.
- `tests/daemon.rs`: the first reading is forecast although it was fetched after the poll began.
- Lint clean; `nix develop -c cargo nextest run --workspace` passes all 116; `nix build .#claude-usage`
  passes.

### Live check (two daemons, temp dirs, 600 s)

`live-a` read the real `~/.claude/projects` (read-only) and the real credentials. `live-b` had an empty
projects dir, so the merged buckets should equal `a`'s. State dirs and the shared dir were under the
session scratchpad. The real service, `~/.local/state/claude-usage` and `~/persist` were not touched.

- 21:38:17Z `a`: polled ok and wrote 5308 lines out (5307 buckets and 1 reading, 834 KB for November
  so far). 21:38:34Z `b`: `skipped the poll: live-a read the usage 16s ago` and imported 5307 bucket lines
  and 1 reading.
- 21:48:42Z `a` polled (12 lines out). 21:48:45Z `b`: `skipped the poll: live-a read the usage 2s ago`,
  11 bucket lines and 1 reading in. **Two endpoint calls in two cycles for two hosts.**
- Databases afterwards: `a`'s `token_buckets` under host `''` and `b`'s under `live-a` match exactly
  (5317 rows, the same sums of all five kinds, the same first and last minute). Both hold the same two
  readings.
- `state.json`s: at 21:48 they differed (`a` 188.38% against `b` 187.14%, scale 0.02158 against 0.02140).
  `a` was the build from before `974a27e` and left out its just-fetched reading, while `b`, which loaded
  the reading from the store, included it. I restarted both on the fixed build at 21:50. Both skipped
  (102 and 105 s since `a`'s reading, so no endpoint calls) and gave the same snapshot (byte-identical
  JSON), current 84.0878, pace 2.3281%/h, scale 0.021393, Fable factor 2.30256. Expected at reset was
  187.680 against 187.668, from the 3 s between their polls. Both daemons were stopped at 21:50Z.

### Open

- A host whose database is replaced (deleted or restored) re-exports its history over its own files by
  rename. A reader holding an offset into the old version then reads from the middle of a line if the
  new file is longer: it counts a malformed line and can miss or double that month's buckets until the
  file shrinks. Rare. If it matters, a fix is to keep a per-file id (the first line's hash) and re-read
  from the start when it changes.
- Snapshots imported from another host lose nanosecond precision (the store keeps microseconds), as
  local ones already do on reload. The forecasts weren't affected.
- Readings dedup by fetch time only. Two hosts that both poll in the same second keep one reading, and
  the other host's is dropped even though it may differ slightly.
- The skip rule counts the host's own fresh reading, so a restart within 80% of the interval doesn't
  poll. That's intended, given the 429s.
- Not done here: enabling `sharedDir` in `~/repos/nix` on jupiter, venus and mars, and stage 7's exit
  with real machines.
