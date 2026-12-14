# Brief: the locks view in the app (`lockview` stage 4)

Role: worker. Branch: `worktree-lockview-s4` from `main`. Files it may touch: `crates/claude-app/` (Rust side in
`src/hubs.rs` or a new `src/locks.rs`, the UI in `ui/`: `index.html`, a new `ui/locks.js`, `app.js`, `style.css`;
tests), `docs/code.md`'s app entry, this brief. Not `crates/claude-hub` or `crates/claude-tui` (stage 3 runs beside you).

## Where it stands

Done (20:19): steps 1-4 built, checked on the Note20 and noted; see Findings. Open: the home line's ages move only on the 30 s tick ("0 s" right after a change). Branch `worktree-lockview-s4`.

## The symptom

What has to exist: the phone app shows each machine's locks and landings from the hub's `ServerMsg::Locks` (stage
2, `crates/claude-hub/src/protocol.rs`: `LocksInfo`, `LockResource`, `LockRun`, `LandingRun`; findings in
`briefs/done/lockview-s2.md`). Read `plans/lockview.md` (Decisions, Design) first. Decision 6: on the home screen,
a section that opens the full view, like the `usage-line` button that opens the usage screen. Usage's path through
`hubs.rs` (`ServerMsg::Usage`, `UsageView`) is the shape to follow.

## What a good answer looks like

- **Home**: a line or small card under the usage line: what holds each machine, how many wait, landings running;
  hidden when no paired hub has the `locks` feature. A hold past 10 minutes (30 for a `build`) is marked there
  (decision 5).
- **The full view**: per machine, each resource with holders, then waiters shown as queued in no fixed order, each
  with repo, session (tapping it opens the session when `session_id` is set), command, mode and how long; then the
  landings with repo, branch, step and how long. Long holds marked. Durations tick without a new message. Live
  updates while it's open. Back returns home.
- Tests: the Rust side's merge across hubs and its view model (`tests/hubs.rs` has a test hub). Lint and tests pass
  (`AGENTS.md`'s commands).
- Checked on the Note20 through `workflow-lock --need note20` (`AGENTS.md`, Shared resources) against a test hub
  with records in a temp locks directory: home line, full view, a change arriving, a long hold, a session link;
  screenshots under `briefs/done/lockview-s4-shots/`. Give the phone back between runs. Never the user's S24 or tablet.

## Steps

Spec (20:01). Paths under `crates/claude-app/`.

1. **Rust side** (new `src/locks.rs`, `src/hubs.rs`, `src/lib.rs` (`pub mod locks;`, the `locks` command and
   event), `tests/hubs.rs`).
   - `Hub.locks: Option<LocksInfo>`: the last `ServerMsg::Locks`, set in `apply` next to the `Usage` arm (touch
     only when it differs, ignoring `updated_ms`), kept while the hub is away.
   - `locks.rs`, pure: `pub const LONG_MS: u64 = 10 min; pub const LONG_BUILD_MS: u64 = 30 min` (decision 5,
     `workflow-checkin`'s thresholds). View types, `Serialize`:
     `LocksView { machines: Vec<MachineLocks> }`;
     `MachineLocks { hub_id, machine, reachable: bool, updated_ms: Option<u64>, resources: Vec<ResourceView>,
     landings: Vec<RunView> }` (`updated_ms` None and no resources until the hub's first `Locks`);
     `ResourceView { name /* as sent */, label /* "machine" stays, "need-note20" -> "note20" */, holders:
     Vec<RunView>, waiters: Vec<RunView> }`;
     `RunView { pid, repo, session, session_id: Option<String>, command, since_ms, mode: Option<String>,
     branch: Option<String>, step: Option<String>, long_at_ms: Option<u64> }`: `long_at_ms` only on holders,
     `since_ms + LONG_BUILD_MS` when `mode == Some("build")`, else `since_ms + LONG_MS`; `branch`/`step` only on
     landings. `pub struct HubLocks<'a> { hub_id, machine, reachable, features: &[String], info: Option<&LocksInfo> }`
     and `pub fn view(list: &[HubLocks]) -> LocksView`: only hubs whose features include `locks` (a hub not yet
     connected has none, so it isn't listed until its hello); sorted by machine then hub id; resources in the
     hub's order. Unit tests: the thresholds (build 30, quiet/load/none and a `need-` holder 10, waiters and
     landings none), the label, the feature filter and the order, a hub with the feature and no reading yet.
   - `hubs.rs`: `locks_dirty` like `usage_dirty` (`touch_locks`, `take_locks_change`), touched where
     `touch_usage` is and on every status change (connected, disconnected, refused) and on a new `HubInfo`
     (features); `pub fn locks(&self) -> LocksView` (reachable: `Status::Connected`).
   - `lib.rs`: `#[tauri::command] fn locks` and `handle.emit("locks", hubs.locks())` in the loop after usage.
   - `tests/hubs.rs`: `locks_from_two_hubs_reach_the_view`: hub `alpha` without locks, hub `beta` with
     `LocksConfig` on a temp dir and a temp sessions dir (tick 200 ms, quiet 50 ms, max_wait 300 ms); both paired.
     The view lists only `beta`, reachable, `machine` with no holders. A `--build` holder (a `sleep 60` child,
     records as `crates/claude-hub/tests/serve.rs`'s `write_lock_record`) shows with `long_at_ms = since + 30
     min`; a `need-note20.lock.<pid>.waiter` shows as `note20`'s waiter; a `land.<pid>.run` (the test's own pid,
     lines 7-9) with branch and step; a hello posted on `beta`'s mod socket for session `s-link` and a record whose
     line 4 is `s-link` gets `session_id` `s-link`; `take_locks_change` true after each. `beta` stopped: kept,
     `reachable` false; removed: `machines` empty. Wait loops with a 10 s limit, as `wait_usage`.
   Check: lint; `cargo nextest run -p claude-app`.
2. **The page** (new `ui/locks.js`, `ui/index.html`, `ui/app.js`, `ui/style.css`, new `tests/locks.test.mjs`).
   - `index.html`: `<button class="card locks-line" id="locks-line" hidden>` right after `#usage-line`; a sheet
     `<main class="screen sheet" id="locks" hidden>` (titlebar with back, `<h1>Locks</h1>`, `<div id="lk-body">`);
     `<script src="locks.js" defer>` before `app.js`.
   - `locks.js`, module `Locks` like `Usage`: `receive(view)`, `routed(hash)` (`#locks` shows the sheet), `tick()`,
     and for tests the pure `dur(ms)` (`45 s`, `12 min`, `1 h 05 min`), `isLong(run, now)` (`long_at_ms != null
     && now >= long_at_ms`), `summary(m, now)`. Home: hidden when `machines` is empty; one row per machine:
     the machine's name (only with more than one machine, or always: your call, consistent), then what holds
     each resource with a holder (`machine: claude build 12 min`, `note20: tandem 3 min`), `idle` when nothing
     is held, then `N waiting` (all resources' waiters) and `N landing(s)` when nonzero; a long hold has class
     `long` (the warn colour) and a `!`-free word `long`; an unreachable machine's row says `offline`. A tap on
     the line opens `#locks`.
   - The sheet: one card per machine (name, `offline` when unreachable); per resource its label, holders (repo,
     session, command, mode tag, duration, `long` mark), then `Waiting (no set order)` and its waiters, or
     `free` when neither; then `Landings` with repo, branch, step, duration. A session with `session_id` is a
     button to `Transcript.route({hub_id, session_id})` (pushed, so back returns to the sheet). Durations from
     `Date.now() - since_ms`; while `#locks` is visible a 1 s interval re-renders the durations, stopped when it
     isn't; the home line re-renders on the app's 30 s tick. Live: `receive` re-renders whichever is shown.
   - `app.js`: `Locks.routed(hash)` in `route()`; `listen("locks", ...)` and the first `invoke("locks")` like
     usage's (`locksHeard`); `Locks.tick()` in the 30 s interval.
   - `style.css`: the line like `.usage-line`'s card, rows compact; `.long` in the palette's warn/amber.
   - `tests/locks.test.mjs` (like `agents.test.mjs`): `dur`, `isLong` at the edge, the home row for idle,
     held with waiters and a landing, a long build, two machines, offline; the sheet lists a waiter under its
     resource and a link button only with `session_id`.
   Check: lint; `cargo nextest run -p claude-app`; `node --test crates/claude-app/tests/`; `node --check` on the
   changed scripts; the APK builds (`nix develop .#android -c claude-app-apk`).
3. **On the Note20 (me)**: temp hub (own socket, port, state dir, config with `locks_dir` a temp dir),
   `adb reverse`, app paired by typed payload, through `workflow-lock --need note20` per check. Records written
   by hand for `sleep` children: home line, the sheet, a change arriving while open, a long hold (a 7th line 31
   min back), a session link (hello posted for a session, record line 4 its id). Screenshots in
   `briefs/done/lockview-s4-shots/`. Clean up: unpair, `adb reverse` removed, hub and sleepers stopped by PID.
4. **Notes (me)**: `docs/code.md`'s app entry, Findings.

Who builds: steps 1 and 2 go to one `coder`, resumed for step 2 (they write code); steps 3 and 4 and the review
of each step stay with me.

## Findings

- **Step 1 (coder, reviewed).** `src/locks.rs` the view (`long_at_ms` on holders only), `Hub.locks` kept while
  away, `touch_locks` on status changes, `Welcome`/`Snapshot`, pair and remove; `locks` command and event.
  `tests/hubs.rs` `locks_from_two_hubs_reach_the_view`. A disconnect sets the dirty flag itself, so the test
  checks the flag after waiting for `reachable == false` (clearing it first raced once).
- **Step 2 (coder, reviewed).** 3782817: `ui/locks.js`, the home line and the `#locks` sheet, `tests/locks.test.mjs`
  (8 tests). Node 22 refuses `node --test <dir>`; the glob `crates/claude-app/tests/*.test.mjs` works (60 pass).
- **Step 3, the Note20 (20:14-20:19, APK of 3782817).** On USB as `R5CN807MWEY` (the Wi-Fi address
  `192.168.1.19:5555` refused). Settings read and left alone: `screen_off_timeout` 600000, `zen_mode` 1, night mode
  yes. Temp hub `lkbox` (`/tmp/lockview-s4`, `127.0.0.1:47991` through `adb reverse`, `locks_dir` and `usage_dir`
  temp), paired by typing the payload (the part after `?` first, then a tap at the field's start and the prefix).
  Records written by hand for `sleep` children. Shots in `briefs/done/lockview-s4-shots/`:
  - `04-home`: `lkbox  machine: claude build 35 min · long · note20: tandem 0 s · 1 waiting · 1 landing`, the
    long hold (a 7th line 35 min back) in amber.
  - `05-sheet`: machine's holder with its `build` tag and `35 min · long`, the waiter under "Waiting (no set
    order)", note20's holder, the landing with branch and step; session `lk-session-1` (a hello posted on the mod
    socket, record line 4 that id) as a link.
  - `07-after`: the waiter took the lock (its holder written, waiter and old holder removed) and the sheet showed
    it within 1.5 s; ages ticked (7 s to 20 s).
  - `08-link`, `09-session`, `10-back`: a linked waiter on note20; the tap opened the `proj` transcript, back
    returned to the sheet, back again to home.
  - `12-dead-dropped`: note20's holder killed; gone from the home line within 3 s (its file left).
  - `13-offline`: hub stopped: `lkbox  offline`. `15-unpaired`: removed in the app; the line is hidden.
  Clean-up: `lkbox` removed in the app, `adb reverse` removed, hub and sleepers stopped by PID. An unreachable
  hub `narr` was already paired on the phone and was left alone.
- **Open, small:** the home line re-renders on the app's 30 s tick, so right after a change a new hold reads `0 s`
  until then; the sheet ticks every second. Offline machines show only `offline`, not their last holds.
