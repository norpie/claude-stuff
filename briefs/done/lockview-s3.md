# Brief: the locks view in the TUI (`lockview` stage 3)

Role: worker. Branch: `worktree-lockview-s3` from `main`. Files it may touch: `crates/claude-tui/` (the side pane's
Locks line in `src/side_ui.rs`, `LocksView` in `src/help_ui.rs` or a new `src/locks_ui.rs`, the client state that
keeps the hubs' messages, `src/style.rs` for any new colour, tests), `docs/code.md`'s TUI entry, this brief. Not
`crates/claude-hub` (stage 2 landed it) or `crates/claude-app` (stage 4 runs beside you).

## Where it stands

Done (20:19): steps 1-4 built and committed; renders in `briefs/done/lockview-s3-renders/`. See Findings.

## The symptom

What has to exist: the TUI shows each machine's locks and landings from the hub's `ServerMsg::Locks` (stage 2,
`crates/claude-hub/src/protocol.rs`: `LocksInfo`, `LockResource`, `LockRun`, `LandingRun`; reader in
`crates/claude-hub/src/server/locks.rs`; findings in `briefs/done/lockview-s2.md`). Read `plans/lockview.md`
(Decisions, Design) first. The placeholders are the side pane's `Locks  not tracked yet  K` line and `LocksView` on
`K`; the redesign's sketch is `briefs/redesign-study-renders/21-locks-80.txt`. Follow the redesign's look
(`style.rs`, the full-view header and footer, `plans/redesign.md`).

## What a good answer looks like

- **The view (`K`)**: per machine (hubs merged, one block per machine with the `locks` feature), each resource with
  holders, then waiters marked as queued in no fixed order, each with repo, session (a link that opens the session
  when `session_id` is set), command, mode for the machine, and how long, updating as messages come; then the
  landings with repo, branch, step and how long. Holds past 10 minutes (30 for a `build`) stand out (decision 5).
  Resources with nothing held or waiting fold into one line; with nothing anywhere, an empty state.
- **The side line**: a short summary in place of `not tracked yet` (e.g. what holds the machine and how many wait,
  landings running), with the long-hold mark there too. A hub without the `locks` feature: `not tracked` for it.
- Durations tick without a new message.
- Tests with the test hub (tests/common): a holder, a waiter that becomes the holder, a long hold marked, a landing's
  step, the session link, the empty state; text renders at 80 and 160 columns committed under
  `briefs/done/lockview-s3-renders/`. Lint and tests pass (`AGENTS.md`'s commands).

## Steps

Spec (20:02). Paths under `crates/claude-tui/` unless said otherwise. Protocol types are `claude_hub::protocol::{LocksInfo,
LockResource, LockRun, LandingRun}`.

1. **State and pure text** (`src/sessions.rs`, new `src/locks_ui.rs`, `src/lib.rs`).
   - `HubSessions.locks: Option<LocksInfo>`; `ServerMsg::Locks(info)` sets it (returns true). `Sessions::locks_view()
     -> Vec<MachineLocks>`: one per machine, by machine name. `MachineLocks { hub_id, machine, tracked: bool /* the hub's
     features have "locks" */, connected: bool, info: Option<LocksInfo> }`. Two hubs naming the same machine merge into
     one: tracked/connected if either is, the `info` with the larger `updated_ms`, the hub id of that one (else the first).
   - `locks_ui.rs`, pure part, with unit tests:
     - `limit_ms(run) -> u64`: 30 min when the command's first word is `--build`, else 10 min (`workflow-checkin`'s rule).
       `long(run, now_ms)`: holders only, `now - since > limit`.
     - `command_text(cmd)`: the command without its leading lock options (`--build`, `--quiet`, `--load`, `--first`,
       `--need <x>`, `--`). `resource_label(name)`: `machine` stays, `need-x` -> `x`.
     - `held_text(since_ms, now_ms)`: `12s`, `12m`, `1h 05m`, past 48 h `3d`.
     - `Line` enum, what the view lists, from `lines(machines, now_ms) -> Vec<Line>`: per machine, a `Machine { name,
       note }` heading (note: `not tracked` for an untracked hub, `offline` when not connected, `waiting for the hub`
       tracked with no info yet, else empty); for each resource with holders or waiters a `Resource { label }` line,
       then a `Run { state, repo, session, link: Option<(hub_id, session_id)>, command, held, long }` per holder
       (`state` its mode on `machine`, else `held`), then per waiter (`state` `queued`; never `long`); one
       `Free { labels }` line for the resources with neither (omitted when none); then, when the machine has landings,
       a `Landings` heading and a `Landing { repo, branch, step, session, link, held }` each; a `Blank` between
       machines. `Line::link()` gives the link of a Run or Landing.
     - `summary(machines, now_ms, room) -> (String, bool /* a long hold */)` for the side line: no tracked machine:
       `not tracked`; else parts joined by ` · `, dropped from the end until it fits `room` cells: the holder of
       `machine` (its mode or `held`, then `held_text`; with holders on several machines, `N machines`; none: `N held`
       counting every resource's holders, or `none held` when there are none), `N wait` when waiters, `N landing(s)`
       when landings. The flag: any holder is long.
     - `facts(machines, now_ms) -> Vec<Fact>` for the header: `N held`, `N queued` (when any), `N landing(s)` (when
       any), `N long` (warning tone, when any); `none held` alone when nothing.
     - Column cells for a width: `run_cells(line, width) -> Vec<String>` and `landing_cells` cut and padded
       (`footer.rs`/`ui::cell` measure in cells): run: state 7, repo ~30% of the rest, session ~25%, command the rest,
       held right-aligned 7 with `!` before it when long; landing: repo, branch, step 16, session, held 7.
   Check: `cargo nextest run -p claude-tui locks` (unit tests for each function above, incl. the merge in
   `sessions.rs`), lint.
2. **The view, the side line, the clock** (`src/locks_ui.rs`, `src/help_ui.rs` (drop `LocksView`), `src/ui.rs`,
   `src/overlay.rs`, `src/side_ui.rs`, `src/keys.rs` only if needed, `src/style.rs` only for a needed helper).
   - A `clock: Signal<u64>` (now in ms) made in `ui::root_paged`, set by the existing 1 s ticker; given to `Side` and
     to the locks screen; only what reads it re-renders each second.
   - `LocksScreen` (Clone; sessions, the `Session` handle, the `Layers.locks` signal or a way to close the view, the
     clock), `view()`: `full_header("Locks and landings", facts)`; a tuidom `List` of `lines` (each line a row:
     machine bold with its note muted; resource label bold indented 2; run/landing rows indented 4 with the cells; the
     session cell in accent when linked; `long` rows' state and held in `--warning`; `Free` muted `free  a, b`;
     `Landings` bold indented 2), focused on mount; Enter or a click on a linked row: `session.show(hub, sid, None)`
     and the locks view closes (home). Empty states (`style::empty`): no tracked hub: `No paired hub reports its
     locks`; nothing held, queued or landing anywhere: `No locks held and no landings running`. Footer
     `full_footer(&[("enter", "open session")], true)`. Width from the view's size (as `ui.rs`'s `screen_width`).
   - The side line: `Locks` bold, then `summary(.., room)` muted, or in `--warning` with the long flag, `K` at the
     right; room from `INNER`.
   Check: build, lint, `cargo nextest run -p claude-tui` (existing look/keys tests still pass or are updated where they
   assert the placeholder).
3. **Tests on a test hub** (`tests/common/mod.rs`, new `tests/locks.rs`). `common::start_with_locks(machine) ->
   (TempHub, locks_dir, sessions_dir)` with `LocksConfig` (tick 200 ms, quiet 50 ms, max_wait 300 ms); a record writer
   and `Sleepers` as in `crates/claude-hub/tests/serve.rs` (3605-3660), the 7th line a local time the test picks
   (`%Y-%m-%d %H:%M:%S`). Tests: a holder shows in the view and on the side line; a waiter shows as `queued`, then
   becomes the holder; a hold 12 min old without `--build` is marked (`!`) and one with `--build` isn't; a landing's
   step changes `rebasing` -> `checking`; a linked session (sessions-dir file for the test's pid, record for a child,
   hello for that session id) opens with Enter on its row; the empty state; a hub without locks shows `not tracked`
   on the side line; the held time ticks with no new record (a held `0s`..`2s` changes within 3 s). Renders: one
   test with a holder, two waiters, a long hold, a free resource and a landing writes the view's screen at 80x30 and
   160x45 to `$LOCKS_RENDERS/locks-<width>.txt` when set (as `tests/look.rs` 742 does). Check: `cargo nextest run -p
   claude-tui locks`, lint.
4. **Renders and notes** (`briefs/done/lockview-s3-renders/`, `docs/code.md`'s TUI entry, this brief): by me.

Who builds: steps 1-3 go to one `coder`, resumed step by step (they write code across several files); step 4 and the
review of each step stay with me.

## Findings

- **Step 1 (20:09, c0825ff)**: 22 `locks` tests pass, lint clean. Choices the spec left open: a hub with no machine name
  yet (no Welcome) is skipped; an untracked machine gets its heading only; a tracked offline one keeps its last info
  with the note `offline`; `summary` and `facts` count tracked machines only; cells are separated by one space and
  fill the width exactly (landing: repo 30%, branch 35%, step 16, session the rest, held 7).
- **Step 2 (20:15, edfcfe1)**: `LocksScreen` in `locks_ui.rs` (as `UsageScreen`), `Layers.locks` is now it; a
  `clock: Signal<u64>` set by `ui::root_paged`'s 1 s ticker, read by the side line's and the view's derived values only.
  Every row is selectable; Enter on one without a link does nothing. Header `not tracked` with no tracked hub.
  587/587 TUI tests, lint clean; `tests/queue.rs` and `tests/look.rs` updated for the placeholder's new text.
- **Step 3 (20:19, dc3e39c)**: `tests/locks.rs`, 9 tests on a test hub (`common::start_with_locks`,
  `write_lock_record`, `Sleepers`, `local_ago`): holder in view and side line, waiter `queued` then holder, `!12m`
  on a 12 min `--need` hold and none on a 12 min `--build`, landing `rebasing` -> `checking`, Enter on a linked row
  opens the session, the empty state, a plain hub `not tracked`, the held time ticking with no new record, and the
  renders. The spec's check `nextest ... locks` filters by name; the file runs with `-E 'binary(locks)'`.
- **Mine (8466e59)**: a resource with two or more waiters says `N queued, served in no fixed order` (decision 2), which
  nothing showed before.
- **Renders**: `briefs/done/lockview-s3-renders/locks-{80,160}.txt` from `LOCKS_RENDERS=... cargo nextest run -p claude-tui
  -E 'binary(locks)'`. At 160 the repo and session columns take more room than they need; left as is.
- **Open**: no long-hold mark on landings (decision 5 names holds only); waiters are never marked long. Not checked by
  eye in a real terminal, only in the harness's text.
- **Check (20:22)**: `workflow-land --check` run 1: 1462/1463, the failure the same as stage 2's
  (`claude-tui::starts the_start_modal_is_the_screen_less_four_when_that_is_narrower_than_76`, 31.2 s under the full
  run, 0.5 s alone); log `~/.local/state/workflow-land/claude-0e01cf3f/logs/20261214-202005-worktree-lockview-s3-18e02c2ce.log`.
  Twice now in a full run, with no change near the start modal.
- **Check run 2 (20:25)**: 1462/1463 again, now `claude-tui::queue a_seen_action_waits_under_open_until_it_is_done`
  (30.5 s waiting for `Earlier`; log `.../20261214-202441-worktree-lockview-s3-21e02a77d.log`). Load average was 62 at
  the time. Alone, `queue` and `starts` pass (48/48, 1.6 s), and `cargo nextest run -p claude-tui` passes 596/596 in
  40 s (20:26). Each failure is a TUI harness test hitting its 30 s wait in the full workspace run, a different one
  each time; the start-modal one happened before this branch (stage 2). Not rerun a third time: to the lead.
