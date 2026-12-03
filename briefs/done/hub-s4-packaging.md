# Brief: `hub` stage 4, packaging, plus fresh addresses and a keepalive

Role: worker. Branch: `worktree-hub-s4-packaging` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`, `nix/` (new files, and `nix/module-checks.nix`), `flake.nix`, and in the root `Cargo.toml` only
new entries under `[workspace.dependencies]`, plus `Cargo.lock`. Not `crates/claude-app/` (the `app` stage 3
worker's), not `~/repos/nix` or `claude-config/settings.json` (the lead applies those after landing: write
the exact lines into Findings), not `docs/code.md`, `STATUS.md` or `plans/`.

## The symptom

What has to exist at the end: stage 4 of `plans/hub.md`, and two client-library fixes found in stage 2.

- **The package.** `claude-hub` built by the flake (`nix/claude-hub.nix`, as `nix/claude-usage.nix` and
  `nix/claude-notify.nix` do), only the hub; the app is not part of it.
- **The home-manager module.** `services.claude-hub` (imported by `homeManagerModules.default` like the
  others): a systemd user service running `claude-hub serve`, options for the listen address, the
  addresses list and the machine name (all optional, the hub's defaults otherwise), `claude-hub` on `PATH`
  for `pair` and `clients`. Add it to `module-checks.nix`.
- **The mod enabled in every session.** The mod is in the `claude-stuff` marketplace already
  (`.claude-plugin/marketplace.json`). Work out what enabling it on mars and jupiter takes (the
  `enabledPlugins` entry in `claude-config/settings.json`, as `self-compact@claude-stuff` is, and how the
  installed marketplace copy gets updated) and write the steps into Findings for the lead.
- **The firewall.** TCP 47810 must be reachable on the LAN and the tailnet on both machines. That is NixOS
  config in `~/repos/nix`; write the lines for the lead, checking how that repo opens other ports.
- **Fresh addresses on login.** Today a client keeps the address list from its pairing forever. The hub sends
  its current addresses in the login reply (`Welcome`, an added field), and `claude_hub::client` saves them
  into the credentials when they differ, so a changed LAN IP doesn't need a new pairing. Keep the client's
  order rules (decision 2). Additions only to the protocol: the app worker is reading it.
- **Keepalive.** A connection that dies silently while the app is open isn't noticed until the next resume.
  Add a periodic ping in `claude_hub::client::Client` (and the hub's answer, if WebSocket pings aren't
  already answered), so a dead link is noticed within about 30 s and the client reconnects. Mind Android's
  battery: nothing runs when the app isn't connected.
- `Handle::stop` should also close open client connections (stage 2's app worker found it doesn't; tests only).

## The evidence

- The hub: `crates/claude-hub/` (`docs/code.md`), and the findings of stages 1–3 in `briefs/done/hub-s1-*`,
  `hub-s2-*`, `hub-s3-*`. The config file and state dir: `src/server/config.rs`.
- Packaging and modules done before: `briefs/done/m3-s4-packaging.md` (`claude-notify`, which also needed
  `~/repos/nix` lines from the lead), `briefs/done/desktop-s3-packaging.md`, and `nix/`.
- `~/repos/nix` imports `homeManagerModules.default` from this flake (input `claude-stuff`). Read it; don't
  change it.

## What was ruled out, and how

- Shipping the hub as a system service: it runs per user, beside the user's sessions and tmux.

## What a good answer looks like

`nix build .#claude-hub` builds; `nix flake check` passes with the module checked; the service, run from the
nix build with the module's options (try it on this machine with a test home-manager config or by running the
built unit's command), serves the mod socket and the client port. A test covers the fresh addresses (the
client's saved list follows the hub's) and the keepalive (a silent peer is dropped and reconnected) without a
real network where possible. Lint and tests pass. Findings has the exact lines for `~/repos/nix` (the module's
settings for mars and jupiter, the firewall port) and for `claude-config/settings.json`, and the order to
apply them in.

## Findings

19:10–19:22, worker, branch `worktree-hub-s4-packaging` (from `main` at a4925f3).

**Client library (commits 651e9a6, cc2063b, 8769689).**

- `Handle::stop` closes client connections: a `watch` channel set on stop; a connection still in its TLS or
  WebSocket handshake or before its first message is dropped, a logged-in one gets a close frame (1 s cap);
  `stop` waits up to 2 s for them all (`Sender::closed`). The receiver isn't kept in `Shared`, so held mod
  polls don't hold `stop` up. A hub dropped without `stop` leaves its connections as before. Test
  `stopping_the_hub_closes_open_client_connections` (fails without the fix, checked).
- Fresh addresses: `ServerMsg::Welcome` has an added `addresses: Vec<String>` (`serde(default)`, left out
  when empty, so old and new peers read each other). The hub keeps the list from `addresses::detect` in
  `Shared`: computed at start, every 60 s, and on each `/admin/pair`; an empty detection keeps the last list.
  `client::updated_addresses(saved, from_hub, used)`: the hub's list in its order, plus the address this
  connection used, last, when the hub didn't name it (so a list that shrank transiently can't strand the
  client); an empty list from the hub changes nothing. `Client::connect` saves it together with the new token,
  before passing `Welcome` on. `pair` keeps the payload's list (it is fresh). The app's `hubs.rs` only
  matches `Welcome { hub, .. }`, so it builds unchanged.
- Keepalive in `Client::next`: after `PING_AFTER` (10 s) with no frame from the hub it sends a WebSocket
  ping; if nothing at all arrives within `PONG_WAIT` (15 s) after it, `Disconnected { error: "the hub
  stopped answering" }` and the usual reconnect. So a dead link is noticed 25 s after the last frame. Any
  frame counts, not only the pong. The timer lives only inside `next` on an open connection: nothing runs
  between calls or while disconnected, and a client that resumes after a long pause pings first rather than
  counting the pause as silence (frames read first, `biased`). The hub needed no change: tungstenite answers
  pings while the session loop reads. `Client::set_keepalive` changes both for tests.
- Tests: `the_saved_addresses_follow_the_hub`, `the_client_saves_the_hubs_addresses_on_login`,
  `a_silent_hub_is_dropped_and_reconnected_and_a_live_one_kept` (fake hub that stops reading: dropped after
  ~300 ms with 100/200 ms settings, reconnects, the second, reading, connection survives 1 s),
  `a_welcome_without_addresses_parses_as_an_empty_list`, and in `tests/serve.rs` against the real hub
  `the_welcome_carries_the_addresses_and_the_client_saves_them` (a saved stale address is dropped),
  `the_hub_answers_pings_so_a_quiet_client_stays_connected`. Workspace: 416 passed; lint clean;
  `cargo check -p claude-hub --no-default-features` builds.

**The mod in sessions (checked with `CLAUDE_CONFIG_DIR` on scratch dirs under `/tmp/hubs4`, Claude Code
2.1.332; the real `~/.claude` untouched).**

- `plugins/hub/.claude-plugin/plugin.json` added (name, version 0.1.0), as `self-compact` has.
- A directory marketplace's plugin is read live from its folder: `claude plugin list` says `Read from:
  <marketplace>/plugins/hub`, and `claude plugin update` says "nothing to update. Edits there take effect at
  the next session start or /reload-plugins". So the copy in use is the main checkout's `plugins/hub` on each
  machine (`extraKnownMarketplaces.claude-stuff` is `/home/norpie/repos/claude`); updating the mod is
  `git pull` there, then new sessions (or `/reload-plugins`, which only reloads a changed mod).
- A config whose `settings.json` already has the marketplace and `"hub@claude-stuff": true` installs the
  plugin by itself on the next `claude` start (or `claude plugin list`): no `claude plugin install` needed.
  So the one line in `claude-config/settings.json` (shared through the repo, linked from
  `~/.claude/settings.json`) enables it on both machines.

**Package and module (commit 64ec219).**

- `nix/claude-hub.nix` (`-p claude-hub` for build and tests; no system libraries needed),
  `packages.claude-hub`. All 113 hub tests run in the nix sandbox and pass (90 unit, 23 in `serve`).
  `nix build .#claude-hub`: `/nix/store/1avnavz1jfmx4xc3zx1v90jhv2imlgyp-claude-hub-0.1.0`.
- `nix/home-manager-hub.nix`: `services.claude-hub` with `enable`, `package`, `listen` (null), `addresses`
  (`[]`), `machine` (null). Only the options set go into `xdg.configFile."claude-hub/config.toml"`, and with
  none set no file is written (so a hand-written one isn't clobbered). The package goes on `home.packages`
  for `pair` and `clients`. `systemd.user.services.claude-hub`: `ExecStart = <pkg>/bin/claude-hub serve`,
  `Restart=on-failure`, `RestartSec=5`, `WantedBy=default.target`, and `X-Restart-Triggers` on the config
  file so a changed option restarts it. `homeManagerModules.claude-hub`, imported by `default`.
- `nix/module-checks.nix`: `full` enables the hub with all three options, `minimal` with none. Asserts: three
  packages on PATH, nothing at all (services included) when disabled, no hub config file and no restart
  trigger in `minimal`, the trigger names the config in `full`. Check `claude-hub-module` parses the
  generated TOML (`tomllib`) against the options and checks `ExecStart` is an executable
  `.../bin/claude-hub` with the single argument `serve` and `WantedBy` is `default.target`.
  `nix flake check`: all checks passed (x86_64-linux).

**Live run from the nix build (19:23–19:25, jupiter).** The unit's command run under the user manager
(`systemd-run --user --unit=claude-hub-s4test` with `XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_RUNTIME_DIR` under
`/tmp/hubs4/live`, config `listen = "0.0.0.0:47819"`, `machine = "jupiter-s4test"`), so the real default
socket and port weren't touched:

- It bound the mod socket and `0.0.0.0:47819`. A `/mod/hello` over the socket (curl) gave `known: true` and
  the session showed in `watch`.
- Detection inside the user manager found `192.168.1.94`, `jupiter.tail9cc75d.ts.net` and `100.125.116.5`:
  `tailscale` is on the user manager's `PATH` (`/run/current-system/sw/bin`).
- Fresh addresses: `watch` paired (3 addresses saved). With the saved list edited to a dead LAN IP and the
  tailnet name, the next login connected over the name and the file then held the hub's three again.
- Keepalive: with `watch` connected, the hub frozen (`kill -STOP`, so TCP stays up) at 19:24:14, last frame
  ~19:24:10: `disconnected: the hub stopped answering` at ~19:24:35. After `kill -CONT` it reconnected within
  a second and resumed from seq 1.
- `systemctl --user stop`: stopped in 70 ms, the socket file removed, and `watch` got `the hub closed the
  connection` at once.
- Stopped afterwards: the unit, and the two `watch` processes by PID. The app worker's hub (port 47820) and
  watch were left alone.

**For the lead, in this order.**

1. Land this branch. `~/repos/nix` takes this flake as `github:norpie/claude-stuff`, so `main` has to be on
   GitHub before step 3 (a push, the user's call), or try it first with
   `--override-input claude-stuff path:/home/norpie/repos/claude`.
2. Stop any hub run by hand on the machine (`$XDG_RUNTIME_DIR/claude-hub/mod.sock`): the service refuses to
   start while another hub answers there and would restart every 5 s.
3. In `~/repos/nix`, a new `hosts/common/optional/claude-hub.nix`:

   ```nix
   {...}: {
     # Clients (the app) reach the hub over TLS on the LAN and the tailnet. The firewall is off in
     # core/network.nix today; this keeps the port open if it is turned on.
     networking.firewall.allowedTCPPorts = [47810];
     # The addresses (LAN, then Tailscale name and IP) are detected; `claude-hub pair` shows the QR code.
     home-manager.users.norpie.services.claude-hub.enable = true;
   }
   ```

   and in both `hosts/mars/configuration.nix` and `hosts/jupiter/configuration.nix`, after the
   `claude-notify.nix` import:

   ```nix
       (configLib.relativeToRoot "hosts/common/optional/claude-hub.nix")
   ```

   The option comes from `homeManagerModules.default`, which `claude-usage.nix` already imports on both.
   Then `nix flake update claude-stuff` and `nixos-rebuild switch` on each machine.
4. `claude-config/settings.json`, in `enabledPlugins`:

   ```json
       "hub@claude-stuff": true,
   ```

   (beside `"self-compact@claude-stuff": true`). It is shared, so one commit covers both machines once
   `/home/norpie/repos/claude` on mars is pulled. The next `claude` start installs the plugin by itself and
   reads it from `/home/norpie/repos/claude/plugins/hub`; new sessions get the mod, running ones at
   `/reload-plugins`. Later mod changes arrive with a `git pull` of that checkout, nothing else. With no hub
   running the mod only backs off (stage 1), so the order of 3 and 4 doesn't matter much; hub first is cleaner.
5. Check on each machine: `systemctl --user status claude-hub`, a new session shows in
   `claude-hub watch` (pair it with `claude-hub pair`), and from the other machine `watch` pairs over the
   tailnet name, which is the port check.

**Open.**

- Steps 1–5 above (the stage's exit: both machines run it from the nix build).
- Not checked against the real home-manager: the module checks use stand-in options, as before.
- The keepalive only runs while the app awaits `Client::next`. If the app keeps a client task running while
  backgrounded on Android, the 10 s pings keep the radio waking: the app worker may want to drop the
  connection when the app is backgrounded (it already reconnects on resume).
- The installed copy of `self-compact` records a `gitCommitSha`, but the CLI reads directory-marketplace
  plugins live from their folder either way; not looked into further.
