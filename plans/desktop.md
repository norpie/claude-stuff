# Plan: `desktop`, usage window (2026-12-02)

PLAN.md's `desktop`: a small floating window with the usage figures and their history, opened from the waybar
module. An expanded view of `claude-usage`, nothing else.

## Where it starts

- `claude-usage` is deployed and in daily use. The daemon writes `state.json` (limits, forecasts, factors,
  resets, ingest and sharing state; `version` 2) and `usage.db` under `~/.local/state/claude-usage/`. The MCP
  server reads only these two, with `Store::open_read_only`; the app does the same.
- The history the charts need is in the store: API readings per limit over time, token buckets per minute by
  model, kind, host and project, and the "elsewhere" stream.
- The crate is a library plus one binary (`src/lib.rs`, `src/main.rs`), so a second crate can use its store and
  state types.
- The desktop is Hyprland on Wayland. The waybar entry is `custom/claude` (`exec: claude-usage waybar`) in
  `~/.config/waybar/config.jsonc`, with no `on-click` yet; its CSS is Catppuccin Mocha
  (`contrib/waybar/`).

## Decisions

1. **Scope (user, 2026-12-02).** Usage only: an expanded monitor. Nothing from `claude-notify` or the session hub
   (`investigations/APP_HUB.md`).
2. **Content (user, 2026-12-02).** Mostly graphs. The main one is a stacked line chart of usage per model over
   time. Also the current limits and the forecast, as in the tooltip, but given more room.
3. **Form (user, 2026-12-02).** A small floating window opened by clicking the waybar module, bigger than the
   tooltip and far from full screen. It can stay floating beside the work. Clicking the module again closes it
   (default).
4. **Look (user, 2026-12-02).** It must look really good and feel like a Claude/Anthropic thing. The user leaves
   the toolkit to the lead and judges by eye.
5. **Read-only, live (user, 2026-12-02).** No actions. It updates as the daemon writes, without being reopened.
6. **Packaging (user, 2026-12-02).** It comes as part of `claude-usage`: the same nix package and home-manager
   module, a new feature rather than a separate tool.
7. **Needs (user, 2026-12-02).** `usage` stage 3 (the data exists); stage 4's backtest is not waited on.
8. **The exit (user, 2026-12-02).** The window shows the history and the rest of decision 2 with live figures,
   runs from the nix build, and the user likes how it looks and feels.
9. **Toolkit (lead, default).** Tauri 2: a Rust shell around a webview, with the UI in HTML, CSS and SVG.
   Decision 4 put the look first, and a web UI gives the most control over it: type, spacing, soft shadows,
   animated transitions, and charts with hover readouts. It also lets the design be tried in a plain browser
   before any packaging. Against: webkitgtk is a heavy dependency, and Tauri has to be packaged with nix. To
   keep the build plain `cargo`, the frontend is static files with no npm or bundler, embedded in the binary, and
   the charts are hand-drawn SVG or a vendored small library (uPlot) rather than a node toolchain. The other
   toolkits considered (egui, iced, gtk4/relm4, slint) need far more work for the same polish, and gtk4 looks
   GNOME, not Claude.
10. **Shape in the code (lead, default).** A new crate `crates/claude-usage-app` with its own binary
    `claude-usage-app`, using `claude-usage` as a library. The daemon's binary stays free of webkitgtk. The nix
    package builds both binaries into one output, and the waybar entry gets
    `on-click: claude-usage-app --toggle`.
11. **Visual language (lead, default, for the user to judge at stage 1).** Claude's palette: warm ivory
    background and slate text in light mode, warm near-black (claude.ai's dark) in dark mode, the clay orange
    as the one accent. Per-model colors follow the model in a fixed order (Opus clay, Fable 5.2 blue, older
    Fable amber, Haiku violet, Sonnet green), checked for color blindness and contrast in both modes. Serif headings and a clean sans for figures, from free fonts close to Anthropic's (their own
    are proprietary), bundled with the app. No Anthropic logo or wordmark; a small generic mark if any. It
    follows the system's light or dark setting.
12. **The design (user, 2026-12-02).** `design/usage-window/` at 560 × 700 is the window (750 tall in practice: 700 was its minimum height): "looks perfect".
    The measured line is a smooth monotone curve through the points where the readings step, not a step line.

## Stages

1. **Design study** (done). The window's HTML, CSS and charts alone, opened in a browser on a JSON export of
   real data (current `state.json` plus a history query from a copy of `usage.db`), at the intended window size.
   Two or three variants of layout and palette if the first doesn't land. The look is settled here, before
   anything is wired, since decision 8 is judged by eye. Exit: the user picks a variant and says what to change.
   - [x] The data the views need, as one JSON shape: `claude_usage::view` (`src/view.rs`)
   - [x] An export of that shape from real data (`design/usage-window/export.sh`)
   - [x] The page, light and dark, at window size (`design/usage-window/index.html`)
   - [x] The user's verdict: the page as it is at 560 × 700, with the measured line smoothed
2. **The app** (done, `briefs/done/desktop-s2-app.md`). `crates/claude-usage-app`: the Tauri shell with the stage 1 frontend embedded, reading
   `state.json` and the store read-only into the stage 1 shape, pushing updates when `state.json` changes (file
   watch). Single instance: `--toggle` opens the window, or closes it if open. The dev shell gets webkitgtk and
   the other libraries. Tests on the data queries. Exit: `cargo run -p claude-usage-app` shows the window with
   live data, updating when the daemon polls.
   - [x] Crate, window, embedded frontend
   - [x] Data from `state.json` and the store, in the stage 1 shape
   - [x] Live updates on file change
   - [x] `--toggle`, single instance
3. **Packaging and the bar** (done: deployed on both machines, the click set on both; `briefs/done/desktop-s3-packaging.md`). Both binaries in the `claude-usage` nix package (webkitgtk, GTK wrapping), the
   module unchanged or with an option if one is needed, the waybar `on-click` in `contrib/waybar/` and in the
   user's config, a Hyprland window rule (float, size, position near the bar) documented and applied. The user
   updates the input and switches. Exit: a click on the module opens the window from the nix build.
4. **Polish.** What the user wants changed after using it for a while. Exit: decision 8.
   - [x] 1. **Elsewhere on the chart (user, 12-08).** The model stack falls short of the measured line by the
     usage the local logs don't explain (claude.ai chats, other machines; 7 of 67 points on 12-08), shown today
     only as a figure. Draw it as its own band on top of the stack, so the stack meets the measured line
     (`briefs/done/desktop-elsewhere-band.md`).

## Left open

- Stage 4 (polish from use): moved to `polish`.

## Log

- 21:31 Brainstorm with the user: decisions 1–8. The lead chose Tauri with a static web frontend (decision 9)
  and set the crate shape and visual language as defaults (10, 11).
- 21:42 Stage 1 built. `claude_usage::view` gives the window's data: hourly usage per model as percent of
  `weekly_all` through the fitted scale, weekly windows (split at an early reset, so the window that reset on
  11-29 23:52Z is its own), shares per project and model per window, each limit's readings. On mars's data the
  logs give 84.8% for the current window against 91% read, with 7.8% "elsewhere"; the window before the early
  reset sums to 86.6% against its last reading of 87%. Model colors were checked with the dataviz skill's
  validator (CVD and contrast) in both modes; color follows the model in a fixed order (Opus clay, Fable 5.2
  blue, older Fable amber, Haiku violet, Sonnet green). The page uses Google Fonts (Source Serif 4, Inter);
  the app will bundle them. Waiting on the user's verdict.
- 21:51 User: the design at the default size is right; only the measured line's steps were off, now a monotone
  curve through each step's first reading. Stage 1 done.
- 21:51 Stage 2 to a worker (`briefs/desktop-s2-app.md`).
- 22:20 Stage 2 landed (`b0c8f1f`, `0c85f15`); 292 tests pass on `main`. `crates/claude-usage-app` (Tauri 2.13, plain
  `cargo`), the page shared with the design study from `crates/claude-usage-app/ui/`, fonts bundled. Opens at
  560 × 750. Found: WebKitGTK on Hyprland collapsed the page because GTK reports a font DPI of -1 there
  (`fix_dpi` sets 96); the Wayland app id needs `set_prgname` to be `claude-usage`; Hyprland 0.57 takes a Lua
  config (`hl.window_rule`). Open: dark from the system setting alone is untested (the portal says no
  preference here). Details in `briefs/done/desktop-s2-app.md`.
- 22:20 Stage 3's repo part to a worker (`briefs/desktop-s3-packaging.md`); the lead applies the waybar and
  `~/repos/nix` changes after it lands.
- 22:32 Stage 3's repo part landed (`3b42082`..`a865d5c`): both binaries in the `claude-usage` package, only the
  app GTK-wrapped; `nix flake check` passes; the built app opened floating bottom right on mars and toggled.
  The closure grows from 62.5 to 871 MiB (webkitgtk, GTK), the daemon's service included, since it is one
  output (decision 6). Applied: the window rule in `~/repos/nix` (`1006a0a`,
  `hosts/common/home/norpie/wm/hyprland/window-rules.nix`) and the waybar `on-click` on mars. Waits on the
  user: push this repo, update the input, switch.
- 22:36 User saw a scrollbar in the app (WebKit's wider text made the page a few px taller than 750). The page
  now is exactly the viewport and never scrolls; the chart takes the height left over (at least 120 px), redrawn
  on resize. Checked in the real window on mars at 560 × 750: no scrollbar; the study page unchanged.
- 22:49 Dark mode. WebKitGTK ignores GTK's `gtk-application-prefer-dark-theme` for `prefers-color-scheme` (checked: the
  app with only that `settings.ini` stayed light). The app now reads the settings portal's
  `org.freedesktop.appearance color-scheme` (xdg-desktop-portal-gtk, from dconf) at start and on
  `SettingChanged`, and sets the page's `data-theme` (`src/theme.rs`). Checked on mars: opens dark with
  `prefer-dark`, follows a switch to light and back within 2 s. `~/repos/nix` `09c4ce5` sets the dark
  preference for every host (shared home config: dconf colour scheme and GTK 3's preference). The lead set
  the dconf key on mars ahead of the switch, without asking first.
- 22:55 User: a white webview showed at startup. The window now starts hidden with the theme's surface as its
  background, and the page calls `ready` once its content and fonts are in (animation frames don't run in a
  hidden window, so it can't wait for one); a 2 s fallback shows it anyway. Checked on mars: mapped after
  about 0.5 s, already drawn, nothing white. Also fixed a GLib-CRITICAL from unwrapping a non-variant in
  `theme::uint`.
- 18:26 (12-08) Elsewhere band landed (a5ec027..a920a98): the daemon writes `weekly_all`'s fitted elsewhere
  rises to `state.json` (8 weeks), the view spreads each rise evenly back to the reading before it, and the
  chart draws it as a hatched grey band on top of the stack, with legend total, hourly-strip segment and hover
  rows. On a refitted copy of 12-08: band 7.07 (= the forecast's elsewhere), models 60.42 + band = 67.50 vs
  67.01 read; previous window 7.5. Shows once the daemon runs this build. Open nit: the light grey is close to
  the unknown-model grey in the hourly strip, where neither is hatched.
- 2026-12-09 01:50 Closed: the user calls it done; stage 4's polish from use goes to `polish`.
