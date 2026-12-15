# Brief: stray tmux processes keep their directory in a worktree and block its removal

Role: worker. Branch: `worktree-agent-a6b3fec78e4676578` from `main`. Files it may touch: this brief,
`workflow/tools/`, `nix/claude-workflow.nix`, `workflow/RULES.md`, `briefs/TEMPLATE.md`, `docs/code.md`.

## Where it stands

Done, 11:20, not landed. Source (Findings, 11:15): the user's tmux-autoreload plugin, loaded by a private test
server that had its own socket but not `-f /dev/null`, outlives `kill-server` with the worktree as cwd. Fix:
`workflow-tmux` (b9548cc, 93e9c0b) and the rule in `workflow/RULES.md`. The lead deploys the package (a
home-manager switch) so `workflow-tmux` is on PATH; until then the rule names a command that isn't installed.

## The symptom

`workflow-land` refused to remove worktrees because processes still had their cwd inside them: 12-13 15:22,
18:53, 20:37 and 12-14 20:52. The lead stopped them by PID each time; at 20:52 it was "a tmux plugin process".

## The evidence

- No test starts a real tmux. `crates/claude-tui/tests/common/mod.rs`, `crates/claude-hub/tests/serve.rs` and
  `crates/claude-app/tests/hubs.rs` give the hub a fake `tmux` (a shell script logging its calls); the hub's
  `Tmux::run_in` (`crates/claude-hub/src/server/start.rs`) already drops `TMUX`. Nothing in `scripts/`,
  `workflow/tools/` or `claude-config/` runs tmux.
- Real tmux comes from workers' live runs: "the TUI against the same hub in a private tmux server"
  (`briefs/polish-43.md` step 3, run 20:44 to 20:47 on 12-14, just before the 20:52 refusal), and the redesign
  stages (`plans/redesign.md` 12-13 entries: "an orphaned `tmux-autoreload` from the worker's tmux test").
- The process is the user's `b0o/tmux-autoreload` plugin (`~/.config/tmux/tmux.conf` line 137, loaded by tpm).
  A private server started with `-L`/`-S` but no `-f` still reads `~/.config/tmux/tmux.conf`, so tpm runs every
  plugin. `tmux-autoreload.tmux` re-runs itself with `&>/dev/null & disown` and waits on `entr` for a config
  change; nothing ends it when its server goes, so `kill-server` leaves it (and its `entr`) running. tmux keeps
  the directory it was started from (`daemon(1, 0)`), and the plugin inherits it: the worktree.
  `briefs/done/hub-s7-start.md` line 180 saw the same for servers the hub starts.
- The same config also loads tmux-continuum with `@continuum-restore 'on'` and a 1-minute save; its own guard
  (`another_tmux_server_running`) skips saving while the user's server runs, but a private server has no business
  loading it.
- Earlier briefs told workers to use `-f /dev/null` (`briefs/done/redesign-look.md` line 47); `workflow/RULES.md`
  asks only for an own socket and `env -u TMUX`, so the shared rule misses the config.

## What was ruled out, and how

- Tests starting tmux: grep of `crates/*/tests` and `crates/*/src` for `tmux`; every test hub uses the fake.

## What a good answer looks like

The source shown by a run: a private server started as workers start it leaves a process whose
`/proc/<pid>/cwd` is the worktree after `kill-server`; started the fixed way it leaves none. A fix that makes the
right way the easy way for every repo, and the rule updated.

## Steps

1. **`workflow-tmux`** (`workflow/tools/tmux.sh`, `workflow/tools/tmux-test.sh`, `nix/claude-workflow.nix`).
   A tmux for test servers: runs `tmux -f /dev/null "$@"` with `TMUX` and `TMUX_PANE` unset, and refuses (exit 2,
   a line on stderr, tmux not run) unless the arguments before the command name a socket of their own (`-L <name>`,
   `-L<name>`, `-S <path>`, `-S<path>`); a `-f` of the caller's own is refused too. Takes the real tmux from
   `PATH` (`tools` as the other scripts do, with `tmux` added to the package's inputs). Fits as a temp hub's
   `tmux` setting, since the hub passes `-S`. `tmux-test.sh <bin>` runs in the package's `postBuild`: with `HOME`
   a temp dir holding `.config/tmux/tmux.conf` and `.tmux.conf` that set `@loaded yes`, `TMUX` set to a bogus
   socket, it checks the refusals (no `-L`/`-S`; `-f x`), then starts a server on a temp `-S` socket, checks
   `show -gv @loaded` is empty and that the server runs, kills it with `kill-server` through the wrapper, and
   checks the socket's server is gone; a trap kills the test server on any exit.
   Check: `nix build .#claude-workflow` passes (runs the test).
2. **Use it for real** (mine; this brief). With the built `workflow-tmux`, start a server on an own socket from
   a directory in this worktree, a session running `sleep`, `kill-server`, and list `/proc/*/cwd` under that
   directory: nothing left. Check: the listing is empty.
3. **The rule and the map** (mine; `workflow/RULES.md`, `docs/code.md`, `briefs/TEMPLATE.md` if it names tmux).
   RULES.md's "Before a delete, kill or stop" line: a test tmux goes through `workflow-tmux` (own socket, no user
   config, so no plugin outlives it in the worktree), killed by PID-checked `kill-server` when done; the 12-13/14
   incident tagged. Within the 180-line budget (rewrite in place). Code map: the new script.
   Check: `wc -l workflow/RULES.md` at most 180.
4. `workflow-land --check`.

Who builds: step 1 is a new script, its test and the package entry, so a `coder` builds it; steps 2 to 4 are a
run and notes, mine.

## Findings

- 11:15 Reproduced. From `repro-tmux/` in this worktree, `env -u TMUX tmux -S repro-tmux/a.sock -f
  autoreload.conf new-session -d 'sleep 600'`, where `autoreload.conf` only runs the user's
  `tmux-autoreload.tmux` (the full config was not loaded, to keep continuum and resurrect off the user's saves).
  Before `kill-server`: the server, `sleep`, `bash tmux-autoreload.tmux -f` (parent 1235, not the server: it
  disowned itself) and `entr`, all with cwd `repro-tmux/`. After `kill-server`: the `bash` and `entr` still
  there, cwd `repro-tmux/`. Stopped by PID (3708841, 3708902). The same with `-f /dev/null` (`b.sock`): server and
  `sleep` before, nothing after `kill-server`.
- 11:20 Step 1 by a coder: b9548cc (`workflow-tmux`, its test in the package's `postBuild`), 93e9c0b (also
  refuses `-L default` and a `-S` path equal to the default socket, after `realpath -m`). `nix build
  .#claude-workflow` passes with all test lines ok.
- 11:20 Step 2, the built `/nix/store/a2grx1jp...-claude-workflow/bin/workflow-tmux` with the user's full config
  in place: no socket and `-L default` refused (exit 2); `-S repro-tmux/c.sock new-session -d 'sleep 600'`
  started, `show -gv @plugin` says invalid option (no config read); before `kill-server` the server and `sleep`
  in `repro-tmux/`, after it nothing in the worktree but my own shell. `repro-tmux/` removed.
- Step 3: RULES.md's delete/kill line rewritten in place (still 180 lines); code map entry for `workflow-tmux`.
- Not changed: the hub's real `tmux` calls. A server the user's hub starts loads the user's config on purpose; for
  a temp hub in a live run, set its `tmux` setting to `workflow-tmux` and give it a `tmux_socket`.
