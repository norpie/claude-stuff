# Brief: the hub sends the locks and landings (`lockview` stage 2)

Role: worker. Branch: `worktree-lockview-s2` from `main`. Files it may touch: `crates/claude-hub/` (a new
`src/server/locks.rs`, `protocol.rs`, `server/mod.rs` and its config, tests), `docs/code.md`'s hub entry, this brief.
Not the clients: stages 3 and 4 add their arms after this lands; if a client fails to compile on a new enum
variant, add the minimal no-op arm there and say so.

## Where it stands

Done (19:55): steps 1-5 built and committed on `worktree-lockview-s2`; see Findings. Open: one flaky TUI test seen
once in the workspace run (Findings).

## The symptom

What has to exist: the hub reads `workflow-lock`'s and `workflow-land`'s records on its machine and sends them to
every client. Read `plans/lockview.md` (Where it starts, Decisions, Design) and `briefs/lockview-s1.md`'s "The format"
first: stage 1 writes the new records at the same time as you build this, so test with records your tests write
into a temp directory.

## The evidence

- `crates/claude-hub/src/server/usage.rs`: a directory watched with `notify`, debounced, sent as `ServerMsg::Usage`.
  Follow its shape.
- `workflow/tools/checkin.sh` around line 67 and `show_holders` in `workflow/tools/lock.sh`: how a record is read and
  how a stale one is recognised (the pid's start ticks from `/proc/<pid>/stat` don't match line 2).
- Today's records have 6 lines; holders get a 7th from stage 1. Accept both (a missing 7th: use line 5).

## What a good answer looks like

- `ServerMsg::Locks` with: the machine; per resource (`machine`, each `need-<name>`) its holders (with the mode for
  the machine: build, quiet or load, from the command line's options) and its waiters sorted by when they started
  waiting; landings with repo, branch, step and start. Each entry has repo, session, command, pid and since, and a
  session id where the hub can match the record's session to one of its own. Holders of gates aren't shown as
  holders: a gate holder is a waiter for the lock behind it (with stage 1 it also has a `.waiter` file; don't list
  it twice).
- Sent after the login (with the snapshot or like `Usage`, your call, written in Findings) and to every client within
  a second of a change; nothing sent when nothing changed. Records with a dead or reused pid dropped. A missing
  directory is not an error.
- Tests on a test hub with a temp directory: a holder appears, a waiter appears and then becomes the holder, a stale
  record is dropped, a landing changes step, a session link. Lint and tests pass (`AGENTS.md`'s commands).
- The protocol stays readable by older clients (check how `Usage` was added; unknown messages must not break the
  app or TUI).

## Steps

Spec (19:42). Paths under `crates/claude-hub/` unless said otherwise.

1. **Protocol** (`src/protocol.rs`; arms in `src/client.rs`, `src/watch.rs`, `tests/serve.rs`; any client crate only if
   it fails to compile, with a no-op arm). Add `ServerMsg::Locks(LocksInfo)` (doc: after the login's catch-up and
   to every client when it changes; only from a hub with feature `locks`) and:
   - `LocksInfo { machine: String, resources: Vec<LockResource>, landings: Vec<LandingRun>, updated_ms: u64 }`
   - `LockResource { name: String /* "machine" or "need-<name>" */, holders: Vec<LockRun>, waiters: Vec<LockRun> }`
     (waiters in the order they started waiting, which isn't the order `flock` serves them)
   - `LockRun { pid: u32, repo: String, session: String, session_id: Option<String>, command: String, since_ms: u64,
     mode: Option<String> }` (`mode`: `build`, `quiet` or `load`, only on the machine's entries; `session_id`,
     `mode` `#[serde(default, skip_serializing_if = "Option::is_none")]`)
   - `LandingRun { pid, repo, session, session_id, command, since_ms, branch: String, step: String }`
   `client.rs` `note`: no-op arm. `watch.rs`: `locks_lines` (one line per resource with holders and waiters, one per
   landing). `tests/serve.rs` `next_msg`: skip `Locks` like `Usage`. Add `Locks` to the protocol's round-trip test
   (around line 2167). Check: `cargo build --workspace` and the protocol tests pass.
2. **Reading the records** (new `src/server/locks.rs`, `pub mod locks;` in `src/server/mod.rs`). Pure reading, no
   wiring yet:
   - `LocksConfig { dir: Option<PathBuf> /* none: off */, sessions_dir: Option<PathBuf>, tick: Duration /* 2 s */,
     quiet: Duration /* 100 ms */, max_wait: Duration /* 500 ms */ }`, `Default` off.
   - `default_dir()`: `$XDG_RUNTIME_DIR/workflow-locks`, else `/run/user/<uid>/workflow-locks` (uid from
     `std::fs::metadata("/proc/self")`'s `uid()`). `default_sessions_dir()`: `$CLAUDE_CONFIG_DIR/sessions`, else
     `$HOME/.claude/sessions`.
   - `start_ticks(pid)` and `parent(pid)` from `/proc/<pid>/stat`: split after the last `") "`, whitespace fields;
     ticks is field index 19, ppid index 1 (as `lock.sh`'s `start_ticks`: `${20}` with the state as `$1`).
   - A record: file of at least 6 lines (pid, ticks, repo, session, start `YYYY-MM-DD HH:MM:SS` local, command);
     dropped when the pid's ticks don't match line 2 (or it's gone). Never delete files. Skip names starting with
     `.` (temp files) and any other name. Times: parse local with jiff (`civil::DateTime::strptime` then
     `TimeZone::system()`), to ms; unparsable: the file's mtime.
   - Names: `<lock>.<pid>.holder` with `<lock>` `machine.lock` or `need-<x>.lock`: holder of `machine` /
     `need-<x>`, since line 7 else the file's mtime. `machine.gate`, `need-<x>.gate`, `need-<x>.first` `.holder`: a waiter of
     that resource, since line 7 else the file's mtime. `<lock>.<pid>.waiter` (`<lock>` as for holders): a waiter, since line 7
     else 5; wins over a gate record of the same pid. A pid that holds a resource isn't also its waiter (lock.sh
     writes the lock's record before removing the gate's). `land.<pid>.run`: a landing, since line 7 else the file's mtime, branch
     line 8, step line 9 (missing: empty).
   - `command`: line 6 with trailing whitespace trimmed and leading `''` words dropped (an old `--need`-only run
     writes an empty first word). `mode` for machine entries: the first of `--build`,
     `--quiet`, `--load` among the command's leading `--` words.
   - Resources: `machine` always first, then every `need-<x>` with a `.lock` file in the dir or a record, by name.
     Holders and waiters sorted by `(since_ms, pid)`; landings likewise. A missing dir: `machine` with no entries.
   - Session link, given `Known { ids: HashSet<String>, names: HashMap<String, Vec<String>> /* live sessions' info.name -> ids */ }`:
     (a) walk the record pid's ancestors (at most 64 steps, stop at pid <= 1): the first with
     `<sessions_dir>/<pid>.json` gives `sessionId`; linked if in `ids`; the walk stops at the first such file either
     way. (b) else line 4 itself in `ids`. (c) else line 4 equals the name of exactly one live session.
   - `pub fn load(dir: &Path, machine: &str, sessions_dir: Option<&Path>, known: &Known) -> LocksInfo` (blocking)
     and `pub fn same(a, b) -> bool` ignoring `updated_ms`.
   (19:50, from stage 1: running copies of the old `lock.sh` write 6-line records, whose line 5 is the process
   start, so the mtime is nearer the take; the next in line has both the gate's `.holder` and a `.waiter`.)
   Unit tests with a temp dir, live pids from spawned `sleep 60` children (killed at the end) and the test's own
   pid, records written by rename: 6- and 7-line holders and their `since`; mode; a gate holder as waiter, with a
   `.waiter` for the same pid listed once, and a pid holding the lock not listed as its waiter; waiters sorted; a
   stale record (wrong ticks; a killed child) dropped; a dotfile ignored; a missing dir; a landing; links by
   ancestry, by id, by a unique name and none for a shared name. Check: `cargo nextest run -p claude-hub locks`.
3. **Wiring** (`src/server/locks.rs`, `src/server/mod.rs`, `src/server/clients.rs`, `src/server/config.rs`,
   `src/main.rs`, `tests/serve.rs` and `crates/claude-app/tests/hubs.rs` only for the new `Options` field).
   - `pub(super) async fn run(cfg, shared: Arc<Shared>)`: like `usage::run`: watch the dir non-recursively (any
     non-access event under it); while it's missing, its parent for the dir being made, and switch to the dir once
     it exists; debounce with `usage::settle` (make it `pub(super)`); read again every `tick` too (dead pids and
     new sessions change nothing in the dir). Each read: `Known` from `shared.state()` (`live_sessions`,
     `session_info`), then `load` in `spawn_blocking`, then `send_if_modified` with `same`.
   - `Shared.locks: watch::Sender<Option<LocksInfo>>` (`None` when off); a first reading before clients are taken
     (empty `Known`). `Options.locks: LocksConfig`; `serve_with_projects` leaves it off. Feature `locks` in
     `HubInfo.features` when on. Spawn `run` when on.
   - `clients.rs`: after the login's `Usage`, send `Locks` when `Some`; in the loop, on `changed()`, send it.
   - `config.rs`: `locks_dir` (absolute or `~/`, as `usage_dir`) and `locks_config(home, default_dir)`, with a test;
     `main.rs` passes `locks::default_dir()` and `default_sessions_dir()`.
   Check: `cargo build --workspace`; the config test.
4. **Test on a test hub** (`tests/serve.rs`): a hub with `LocksConfig` on temp dirs (quiet 50 ms, max_wait 300 ms,
   tick 200 ms). Login gets `Locks` with an empty `machine`; a holder record appears within 1 s of its rename
   (assert with a 1 s timeout); a waiter appears, then becomes the holder (waiter removed, holder written, the old
   holder removed); a record whose child is killed is dropped; a landing's step changes `rebasing` -> `checking`; a
   record linked to a session the test said hello for (sessions dir file for the test's own pid with that
   `sessionId`, record for a child); and no `Locks` within 1 s when nothing changed. Check: the lint and the
   workspace tests (`AGENTS.md`).
5. **Notes** (`docs/code.md`'s hub entry, this brief's Findings): by me.

Who builds: steps 1-4 go to one `coder`, resumed step by step (they write code); step 5 and the review of each step
stay with me.

## Findings

- **Sent like `Usage`**, not in the snapshot: after the login's `Usage` and on every change, through a
  `watch::Sender<Option<LocksInfo>>` (`None`: off, nothing sent). Feature `locks` in `HubInfo.features` when on.
  `claude-hub serve` reads `$XDG_RUNTIME_DIR/workflow-locks` by default (`locks_dir` in `config.toml` overrides);
  test hubs (`serve_with_projects`, `Options.locks` default) read none, so existing tests see no `Locks`.
- **Older clients**: `claude_hub::client` parses each frame with `if let Ok(..)` (`client.rs` 311, 607), so an
  app or TUI built before this drops `{"type":"locks"}` silently. No client crate needed a new arm (the TUI's match
  falls to `other =>`, the app's uses `if let`).
- **Records, as stage 1's worker asked (19:50)**: `since` is line 7, else the file's mtime (an old `lock.sh`'s line 5
  is the process start); `.waiter` wins over the gate's `.holder` for the same pid; a pid holding the lock isn't
  also its waiter (lock.sh writes the lock's record before removing the gate's); leading `''` words dropped from the
  command. `machine.first` doesn't exist and is ignored. A record whose line 1 differs from the file name's pid is
  dropped. Files are never deleted by the hub.
- **Session link**: the nearest ancestor of the record's pid (itself first) with `~/.claude/sessions/<pid>.json`
  gives `sessionId`, linked when the hub knows it; else line 4 as an id; else line 4 as the name of exactly one
  live session. Links follow new sessions within the 2 s tick.
- **Timing**: debounce 100 ms quiet / 500 ms max, so a record change reaches clients in about 0.1-0.5 s; a killed
  pid (no change in the dir) is dropped at the next 2 s tick.
- **Tests**: 7 unit tests in `server/locks.rs`, `the_locks_dir_defaults_and_expands_home` in `config.rs`, and
  `locks_reach_clients_on_login_and_on_each_change_of_the_records` in `tests/serve.rs` (login, holder under 1 s,
  waiter then holder, killed holder dropped with its file left, landing `rebasing` -> `checking`, a session link,
  1 s with no `Locks` when nothing changed). Lint clean. Workspace tests: run 1, 1433 passed, 1 failed:
  `claude-tui::starts the_start_modal_is_the_screen_less_four_when_that_is_narrower_than_76` took 30.3 s (alone:
  0.5 s); run 2, all 1434 passed, with the TUI look tests slow (over 30 s). The only TUI change here is
  `locks: Default::default()` in `tests/common/mod.rs`, so it looks like load, but nobody has looked into it.

