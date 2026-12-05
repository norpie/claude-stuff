# Brief: `tui` stage 1, the crate, pairing with several hubs and a live board

Role: worker. Branch: `worktree-tui-s1` from `main`. Files it may touch: `crates/claude-tui/` (new),
the root `Cargo.toml` and `Cargo.lock`, `flake.nix` and a new `nix/claude-tui.nix`, `docs/code.md` (the new
crate's entry), and in `crates/claude-hub/` only what the TUI needs made public from `client.rs` or
`protocol.rs` (no behaviour change; say what in the report). Not `plans/` or `STATUS.md`: the lead's.

## The symptom

Nothing exists yet. At the end, `crates/claude-tui` is a binary `claude-tui`, built on tuidom-ui, that:

- pairs with a hub from the payload `claude-hub pair` prints (a `pair` subcommand or a screen in the TUI, your
  call), keeps the credentials of every paired hub, and connects to all of them at start, reconnecting as
  `claude-hub watch` does;
- shows one live board of every session across the hubs: project, branch, machine, state (busy, waiting on
  the user, idle), and running agents, following the hub's events as they come. A hub that can't be reached
  shows as such on the board rather than blocking the rest.

Read `plans/tui.md` for the decisions (own view only; every paired hub; vim-style keys and a command palette;
tuidom as a git dependency pinned to a revision) and `plans/app.md` decision 4 for what the app's board
shows. Navigation on the board can be a selection that does nothing yet: transcripts are stage 2.

## The evidence

- The protocol: `crates/claude-hub/src/protocol.rs` (`ServerMsg::Snapshot`, `Event`, `SessionInfo`,
  `SessionState`, `AgentInfo`).
- A working Rust client: `crates/claude-hub/src/client.rs` (`pair`, `Credentials::load`/`save`, the
  reconnecting connection with its save callback) and its use in `crates/claude-hub/src/watch.rs`, which also
  keeps the board state from a snapshot plus events.
- The hub's integration tests start a temp hub and pair with it: `crates/claude-hub/tests/serve.rs`
  (`pairing`, `pair_device`). Reuse that pattern for the TUI's tests.
- The app's board, for what it shows and how sessions group: `crates/claude-app/ui/`.
- tuidom: `~/repos/tuidom` (GitHub `norpie/tuidom`, public). Read `docs/getting-started.md`,
  `docs/reactive-ui.md` (including testing with `Harness`), `docs/components.md`, `docs/testing.md`.
  Use its components where they fit.
- Nix: `flake.nix` and `nix/claude-hub.nix` for how a crate is packaged; a git dependency needs
  `cargoLock.outputHashes` (or the equivalent the flake uses).

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- The lint and full tests from `AGENTS.md` pass.
- Headless tests (`tuidom` `Harness`/`HeadlessRuntime`) of the board against at least one temp hub: sessions
  from the snapshot appear, an event changes a row, a session's end removes it, an unreachable hub shows as
  down. Two temp hubs if it isn't much more work.
- `nix build .#claude-tui` builds.
- A real run on mars, paired with mars's own hub (pair with a new device name such as `tui@mars`; don't
  revoke or touch existing devices), showing the live sessions. Leave pairing with jupiter to the lead and the
  user. Capture what it showed in the findings (a text dump of the screen is fine).
- A short report of anything the protocol lacks for the board.

## Steps

Written 2026-12-05 by the worker. The facts each step rests on are in "Findings" below.

1. **Crate, tuidom dependency, nix package.** `crates/claude-tui` (binary `claude-tui`, `edition.workspace`,
   `[lints] workspace = true`). Root `Cargo.toml` `[workspace.dependencies]` gains `tuidom`, `tuidom-ui` and
   `tuidom-components` as git dependencies on `https://github.com/norpie/tuidom` at rev
   `5fdc7e09b41545947da1921943188d488db18683` (origin/main as of 12:30), and `unicode-width`. `claude-tui`
   depends on `claude-hub` with `default-features = false` (client, pairing, protocol only), `clap`, `anyhow`,
   `tokio`, `serde_json`, the three tuidom crates; dev-dependencies `claude-hub` with its default (`server`)
   features, `tuidom-ui` with `features = ["testing"]`, `tempfile`, `serde_json`. `main.rs` parses `claude-tui
   [--dir <hubs dir>]` and does nothing else yet. `nix/claude-tui.nix` modelled on `nix/claude-notify.nix`
   with `cargoLock.outputHashes` for the tuidom git crates; `flake.nix` gains `claude-tui` in `packages` and
   `checks`. Files: `Cargo.toml`, `Cargo.lock`, `crates/claude-tui/**`, `nix/claude-tui.nix`, `flake.nix`.
   Check: the lint, `cargo build -p claude-tui`, `nix build .#claude-tui`.
   Corrected 12:55: the other packages vendor the same `Cargo.lock`, so they need the outputHashes too
   (`nix build .#claude-hub.cargoDeps` failed). The `cargoLock` attrset moves to `nix/cargo-lock.nix`, used
   by `nix/claude-{tui,hub,notify,usage}.nix`; check `nix build` of all four.
2. **The board model.** `src/board.rs`, pure (no tuidom, no tokio): `Board` holds every hub by hub id
   (`machine`, `status`: connecting / connected(address) / down { since_ms, error } / refused(reason), its
   sessions). `Board::apply(hub_id, &Update, now_ms)` folds `claude_hub::client::Update`s in: `Snapshot`
   replaces that hub's sessions (info, agents, open question ids); `Event::SessionUpdated`,
   `SessionRemoved`, `AgentUpdated`, `Turn` (agent busy), `QuestionOpened`, `QuestionClosed`; other events and
   messages change nothing. `Disconnected` and `Refused` mark the hub down/refused (keeping `since_ms` from the
   first failure) and keep its sessions, flagged stale. `Board::rows()` gives the display rows: one per
   session not ended, sorted by project, then machine, then first seen; each with project (as
   `claude-app`'s `board::project_name`: repo folder, a `.claude/worktrees/` path counts as its repo),
   branch, machine, name, state, and its running agents (no `ended_ms`), each with type, description and
   busy. State: `stale` when the hub isn't connected, else `ended`, else `away` (not connected), else
   `waiting` (open questions), else `busy` (main or any agent busy), else `idle`. `Board::ended_count()`.
   `Board::hubs()` for the hubs strip. Files: `crates/claude-tui/src/board.rs`, `src/main.rs` (mod line).
   Check: unit tests for each event kind, a snapshot replacing old sessions, a down hub keeping stale rows,
   a reconnect clearing `down`, the state order, and the project name; the lint.
3. **Pairing and connections.** `src/hubs.rs`: credentials as one file per hub, `<dir>/<hub_id>.json`
   (`Credentials::save`/`load`, hub id checked as `claude-app`'s `Hubs::path_of` does); the default dir is
   `$XDG_DATA_HOME/claude-tui/hubs` (else `~/.local/share/claude-tui/hubs`). `pair(dir, payload, name)`:
   `Pairing::parse`, `client::pair`, save, return the `Client` built `with_connection`. `load_all(dir)`:
   a `Client::new` per readable file with a save callback to its own path, plus the files it couldn't read.
   `connect(board: Signal<Board>, client)` spawns a task that loops on `client.next()` and writes
   `board.update(|b| b.apply(..))`, ending after `Refused`. `main.rs`: subcommand `claude-tui pair
   '<payload>' [--name <device name>]` (default `tui@<hostname>`, hostname from
   `/proc/sys/kernel/hostname`) pairs, saves and prints `paired as <name> with <machine>`; `claude-tui
   hubs` lists the saved hubs (machine, hub id, addresses). Files: `src/hubs.rs`, `src/main.rs`. Check: a
   test in `tests/` that starts a temp hub (as `crates/claude-hub/tests/serve.rs` does: `serve_with_projects`,
   `/admin/pair` over the unix socket), pairs through `hubs::pair` into a temp dir, then `load_all` finds
   one hub and its client logs in; the lint.
4. **The TUI.** `src/ui.rs`, tuidom-ui with `tuidom-components` (theme installed): a title line
   (`claude-tui`, `N sessions`, ended count), a hubs strip (each hub: machine and `connected`, `connecting`,
   `unreachable since HH:MM (error)` or `refused (reason): pair again`), a column header and the board
   rows: one line per session (project, branch, machine, state, name, cut to fit with `unicode-width`), one
   indented line per running agent (type, description, `busy`/`idle`); stale rows dimmed
   (`--muted-foreground`). Selection over all session and agent lines on a `virtual_list` (List has no vim
   keys): `j`/`k`/Down/Up, `g`/`G`/Home/End, Ctrl-d/Ctrl-u half a page, kept in view with
   `virtual_list_ref().scroll_into_view`; Enter does nothing yet. A `StatusBar` with key hints.
   `CommandPalette` on `:` and Ctrl-P with `Quit` and `Reconnect all`; `q` quits; `?` opens `KeyHelp`. An
   empty board says `No hub paired: run claude-tui pair '<payload from claude-hub pair>'` or `Nothing
   running`. `main.rs` with no subcommand: load the hubs, start `App`, connect each. Files: `src/ui.rs`,
   `src/main.rs`, `tests/board.rs`. Check: headless tests (`Harness`, multi-thread tokio test, waiting on the
   screen with a deadline) against temp hubs: a session posted through `/mod/hello` before the TUI starts
   shows from the snapshot; a `/mod/events` batch with an agent shows the agent line; an `end` event takes
   the row off; two hubs with different machine names both show; stopping one hub shows it unreachable
   while the other's sessions stay live; `j`/`k` move the selection; the lint and full tests.
5. **Docs and the real run.** `docs/code.md` gets the crate's entry. The worker (not the coder) pairs with
   jupiter's own hub as `tui@jupiter` (mars is offline; the lead agreed 12:38) and runs `claude-tui` in a
   detached tmux session, captures the screen with `tmux capture-pane -p`, and records it in Findings.
   Check: the capture shows the live sessions; `nix build .#claude-tui`.

Builder: steps 1-4 write code, so a `coder` builds them, step by step, in one worktree; step 5's doc entry
and the run stay with the worker.

## Findings

- 12:38 This session runs on jupiter; mars is offline (tailscale last seen 13h ago, ssh times out). The lead
  agreed: the real run is on jupiter, paired with jupiter's hub as `tui@jupiter`; pairing with mars is left
  to the lead and the user.
- The client side needs nothing new from `claude-hub`: `client` (`pair`, `Credentials`, `Client`, `Update`)
  and `protocol` and `pairing` are public and build without the `server` feature.
- Ended sessions: the hub removes a session (`SessionRemoved`) only an hour after it goes quiet
  (`REMOVE_AFTER_MS`), so the board leaves out ended ones itself and counts them; the test for a session's
  end uses the `end` event, and `SessionRemoved` is unit-tested in the model.
- tuidom `List` has no vim keys and its selection-scroll is internal, so the board uses `virtual_list`
  directly. tuidom at `5fdc7e0` is origin/main.

- Steps 1-4 built by a `coder` (commits 4c66fa7, d8a32b8, fdb2095, 67bc285, fc1ab5d). Step 1 first broke
  the other nix packages (they vendor the same lock; fixed by `nix/cargo-lock.nix`); `nix build .#claude-tui`
  then failed linking the tests (`-lsqlite3`: the test hub pulls in claude-usage), fixed in 4d2c7de.
- What `claude-hub` needed made public: nothing. `claude-tui` uses it with `default-features = false`; the
  tests use the `server` feature as a dev-dependency.
- 12:41 Real run on jupiter: `claude-tui pair '<payload>' --name tui@jupiter` printed `paired as
  tui@jupiter with jupiter`; credentials in `~/.local/share/claude-tui/hubs/cc17acf093b37fdd.json`. Run in
  a private tmux server (`tmux -L tui-s1`, 140x30), `capture-pane`:

  ```
   claude-tui  4 sessions  1 ended
   jupiter  connected
   PROJECT         BRANCH            MACHINE   STATE    NAME
  > claude          main              jupiter   busy     TUI planning
        worker         TUI stage 1: board                                 busy
    claude          main              jupiter   idle
    ky-asset-manage…main              jupiter   idle     TSE service and paper trading
    tandem          main              jupiter   idle     tandem-lead
  ```

  `j` moved the selection, `:` opened the palette (Quit, Reconnect all), Escape closed it. Live: 20 s after
  resuming the coder, its line (`coder  Coder for tui step 1  busy`) appeared under the lead's session with
  no restart. Faults seen: a cut cell runs into the next column (`ky-asset-manage…main`) and the header sits
  one column left of the rows; sent to the coder as a fix to step 4.
- The selection is an index into the lines, so a line added above it moves it to another session (seen
  live: the coder's line took the selection). Stage 2, when Enter opens something, should key the
  selection by session and agent id.
- 13:00 Layout fix c79e02f. Rerun on jupiter (same tmux setup, after `nix build`):

  ```
   claude-tui  4 sessions  1 ended
   jupiter  connected
    PROJECT         BRANCH            MACHINE   STATE    NAME
  > claude          main              jupiter   busy     TUI planning
        worker        TUI stage 1: board                                busy
    claude          main              jupiter   idle
    ky-asset-manag… main              jupiter   idle     TSE service and paper trading
    tandem          main              jupiter   idle     tandem-lead
  ```

- Final checks: the lint is clean; `cargo nextest run --workspace` passed 783 of 783 (30 in claude-tui);
  `nix build .#claude-tui .#claude-hub .#claude-usage .#claude-notify` succeeded (tests included).
- What the protocol lacks for the board: nothing found in stage 1. The hub keeps an ended session for an
  hour before `SessionRemoved`, so the board hides ended ones itself and counts them.
- Open: the selection is by index (above); Ctrl-d/Ctrl-u, "Reconnect all" and scrolling a board longer than
  the screen are untested; pairing with mars is left to the lead and the user (`claude-tui pair` with the
  payload from mars's `claude-hub pair`).

### Fix: flaky `two_hubs_both_show` (branch `worktree-tui-s1-fix`, from 83f45a7)

- Lead's report: 3 of 7 workspace runs on main failed; twice `claude-tui::board two_hubs_both_show` (once
  jupiter's session never appeared though both hubs showed `connected`; once a fast assert failure), twice
  `claude-app::hubs an_unreachable_hub_is_marked_and_its_sessions_go_stale`.
- Cause of the first: tuidom's `Signal::update` (tuidom-ui `runtime/signal.rs` 191) takes the value out of
  the signal, leaving a `()` placeholder, runs the closure with the lock released, and puts the value back.
  A second `update` from another thread inside that window finds the placeholder, logs "update on a
  disposed signal; ignored" and drops its write. Each hub task wrote the board with `update`, so two hubs
  answering at once lost one's snapshot or status. Probe: 4 threads x 2000 `update(push)` on one signal kept
  1823 of 8000 writes. That is a tuidom fault to report there; the fix here doesn't depend on it.
- Fix: one `Mutex<Board>` beside the signal; every write changes the board under the mutex and `set`s a
  clone into the signal (`set` swaps under the runtime lock, so it is atomic), so no `update` touches the
  board signal.
- Fix 9ebf7ed: the board writes go through `hubs::SharedBoard` (mutex plus `set`); the hubs strip has a
  4-cell gap between hubs (`two_hubs_both_show` checks it); regression test
  `writes_from_many_threads_all_reach_the_board` (4 threads x 500 writes, all 2000 kept).
- Counts (jupiter, nothing else of mine running):
  - `cargo nextest run -p claude-tui --test board`, 40 runs each: main before the fix (83f45a7) 30 passed,
    10 failed (`two_hubs_both_show` 4, `a_stopped_hub_shows_unreachable_while_the_other_stays_live` 7, each
    a 10 s wait timing out); the fix 40 passed, 0 failed.
  - Full workspace with `--no-fail-fast` on the fix: 12 runs, 784 of 784 passed each time.
- `claude-app::hubs an_unreachable_hub_is_marked_and_its_sessions_go_stale` at ee0e6bc (before tui; claude-app
  and claude-hub are unchanged from ee0e6bc to main): its test file 30 runs, 0 failed; the full workspace 15
  runs, 753 of 753 each. It never failed in my 12 full runs on the fix either, so I couldn't reproduce it.
  Line 243 is the check that hub b is still connected and live right after hub a comes back. The test kicks
  every hub three times (`hubs.reconnect()`), hub b included, so hub b logs in again each time. A likely
  cause: under load one of those logins runs past the client's 5 s attempt timeout or the 10 s wait for the
  first reply, which reports `Disconnected` and sets b's `down_since_ms`; the lead's runs may have shared the
  machine with other builds. Not fixed here.
