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

## Findings
