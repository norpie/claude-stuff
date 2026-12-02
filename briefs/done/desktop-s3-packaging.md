# Brief: `desktop` stage 3, the usage window in the nix package, opened from the bar

Role: worker. Branch: `worktree-desktop-s3-packaging` from `main`. Files it may touch: `nix/claude-usage.nix`,
`nix/home-manager.nix` (only if something must change there), `nix/module-checks.nix`, `flake.nix` (package
outputs and checks; the dev shell is already done), `contrib/waybar/`, a new `contrib/hyprland/`,
`crates/claude-usage-app/` (only for what packaging needs), `README.md` (the tool's line), `docs/code.md`, this
brief. Not `~/repos/nix`, not `~/.config/waybar` (the lead applies those after landing), not `STATUS.md` or
`plans/`.

## The symptom

What has to exist at the end: `nix build .#claude-usage` gives one package with both binaries,
`claude-usage` and `claude-usage-app`, and the app from that build opens and draws the window (fonts, data,
live updates) like the dev build. Then the waybar module and Hyprland rule can use it.

## The evidence

- The plan: `plans/desktop.md` (decisions 6, 10; stage 3). Stage 2's findings: `briefs/done/desktop-s2-app.md`
  (the DPI fix, the app id `claude-usage`, Hyprland 0.57's Lua config).
- `nix/claude-usage.nix` builds only `-p claude-usage` today; `rustPlatform.buildRustPackage` with `sqlite`.
  The home-manager module (`nix/home-manager.nix`) puts `cfg.package` in `home.packages`, so a second binary
  in the package lands on PATH with no module change.
- The dev shell's Tauri libraries are in `flake.nix` (webkitgtk_4_1, gtk3, libsoup_3, …, and the gsettings
  schemas in `XDG_DATA_DIRS`). The package needs the same at build time, and at run time a GTK wrap
  (`wrapGAppsHook3`) so the schemas, GIO modules and the GDK pixbuf loaders are found; check that the wrap is
  only on the app, or that wrapping the daemon's binary too is harmless (it runs as a systemd user service).
- `claude-usage-app --toggle` opens the window or closes the open one. Window class `claude-usage`, title
  `Claude usage`, no decorations, 560 × 750.
- The waybar module is `custom/claude` in the user's `~/.config/waybar/config.jsonc` (a plain file, not nix);
  `contrib/waybar/` is the repo's copy of its entry and CSS.
- Hyprland's config lives in `~/repos/nix` (`hosts/common/home/norpie/wm/hyprland/window-rules.nix`, read it for
  the syntax in use; don't edit it). Hyprland 0.57, Lua config.

## What was ruled out, and how

- tauri-cli or a bundler in the nix build: the build is plain `cargo` (decision 9); stage 2 made it work.

## What a good answer looks like

- `nix build .#claude-usage` succeeds; `result/bin/` has both binaries; `nix flake check` passes.
- The built app checked on this machine (a few seconds, then closed; it opens on the user's desktop): it draws
  the full window with the bundled fonts, and `result/bin/claude-usage-app --toggle` closes it. A screenshot
  path in the findings. Also run `result/bin/claude-usage snapshot` or `waybar` to see the daemon's binary
  still works after any wrapping.
- `contrib/waybar/`: the `custom/claude` entry with `"on-click": "claude-usage-app --toggle"`.
- `contrib/hyprland/`: the window rule(s) in the syntax `~/repos/nix` uses: float, size 560 × 750, and a
  position near the bar where the module is (read `~/.config/waybar/config.jsonc` for the bar's position and
  which side the module sits on); `pin` only if it helps. Say in the findings what the lead should put in
  `window-rules.nix`.
- The closure size of the package before and after, in the findings.
- Lint and the full tests pass if Rust or build files change. Findings below as you go; commits on the branch.

## Findings

- 22:21 Started from `main` at 8b737ee. `nix/claude-usage.nix` builds `-p claude-usage -p claude-usage-app`
  (and tests both) on Linux; elsewhere only the daemon, so the darwin outputs still evaluate (checked with
  `nix derivation show .#packages.aarch64-darwin.claude-usage`: `-p claude-usage`, no GTK inputs). Build
  inputs are the dev shell's list plus `gsettings-desktop-schemas`; `pkg-config` and `wrapGAppsHook3` native.
  `dontWrapGApps = true` and `wrapGApp $out/bin/claude-usage-app` in `postFixup`, so only the app is wrapped
  (`bin/claude-usage-app` is the wrapper script, `.claude-usage-app-wrapped` the binary); `bin/claude-usage` is
  the plain ELF, linking sqlite, libgcc, libc, libm, zlib only (`ldd`). No Rust change was needed.
- 22:25 `nix build .#claude-usage` passes (built on jupiter through the remote builder, about 4 min); the
  check phase ran the tests of both crates, none failed. `result/bin/claude-usage waybar` prints the module
  JSON as before.
- Closure size (`nix path-info -Sh`): before, the installed `claude-usage-0.1.0` (daemon only) 62.5 MiB;
  after, 871.4 MiB (21.7 MiB the package itself). The rest is webkitgtk 4.1 and GTK. Since the daemon is in the
  same output (decision 6), the home-manager module and its systemd service now pull that closure in too. A
  split output (`app`) would keep the daemon small but is not what decision 6 asked for; left as is.
- 22:28 Checked live on mars (Hyprland 0.57.2, eDP-1 1920 × 1080, bar at the bottom with 31 px reserved,
  gaps_out 8). The rule in `contrib/hyprland/claude-usage.lua` was added for the test with `hyprctl eval` (a
  global handle) and disabled after with `:set_enabled(false)`; no config file changed. The built app
  (`/nix/store/8cd3fymh…-claude-usage-0.1.0/bin/claude-usage-app`) opened floating at `[1352, 291]`, size
  `[560, 750]`: 8 px from the right edge and 8 px above the bar. It drew the whole window with the bundled
  fonts (Source Serif headings, Inter figures), live data ("Read 8 min ago by jupiter", 92% → 93%), chart,
  projects and pace. Screenshot:
  `/tmp/claude-1000/-home-norpie-repos-claude/7d25d39b-9ab0-4dfd-bd9a-0e35bd1025d6/scratchpad/s3-nixbuild.png`.
  `--toggle` from the build closed it (process exited, rc 0); `--toggle` with none running opened it and a
  second `--toggle` closed it. Only stderr: GTK's "gtk_window_set_titlebar() called on a realized window"
  warning.
- The module is the first of `modules-right` on a bottom bar, so it sits right of centre; the bottom-right
  placement puts the window above the right group, the module just left of the window's left edge at 1920 px.
  A cursor-anchored `move` was not tried.
- `nix flake check` passes, with a new check `claude-usage-app-on-path` (`nix/module-checks.nix`): the
  module's package has `bin/claude-usage` and, on Linux, `bin/claude-usage-app`.

### For the lead to apply

- `~/repos/nix/hosts/common/home/norpie/wm/hyprland/window-rules.nix`, in `window_rule`:
  `{ match.class = "^claude-usage$"; float = true; size = "560 750"; move = "monitor_w-window_w-8 monitor_h-window_h-39"; }`
  (39 = the 31 px bar + the 8 px gap; for a bar on top, `move = "monitor_w-window_w-8 39"`). No `pin`: the
  window stays on the workspace it opened on, and `--toggle` closes it from anywhere anyway.
- `~/.config/waybar/config.jsonc`, in `"custom/claude"`: `"on-click": "claude-usage-app --toggle"` (as in
  `contrib/waybar/claude.jsonc`). It needs the new package on PATH: the flake input updated and switched.
