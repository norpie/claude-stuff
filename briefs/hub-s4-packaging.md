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
