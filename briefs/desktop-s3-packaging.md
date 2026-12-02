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
