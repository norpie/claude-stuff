# Brief: `desktop` stage 2, the usage window as a Tauri app

Role: worker. Branch: `worktree-desktop-s2-app` from `main`. Files it may touch: `crates/claude-usage-app/`
(new), `Cargo.toml` and `Cargo.lock` (workspace dependencies), `flake.nix` (dev shell libraries only),
`crates/claude-usage/src/view.rs` (only if the app needs more from it), `design/usage-window/` (only to move
shared frontend code into the app), `docs/code.md`, this brief. Not `nix/` (packaging is stage 3) and not
`STATUS.md` or `plans/` (the lead's).

## The symptom

What has to exist at the end: `cargo run -p claude-usage-app` opens a 560 × 700 window that looks exactly
like `design/usage-window/index.html` (the user approved it as is: `plans/desktop.md` decision 12), with live
data, updating on its own when the daemon writes `state.json`.

## The evidence

- The plan and its decisions: `plans/desktop.md` (read decisions 9–12 and stage 2).
- The approved frontend: `design/usage-window/index.html`, `style.css`, `app.js`. It reads
  `window.VIEW` from `data.js`; run `design/usage-window/export.sh` to make one. The study bar at the top
  (theme and size buttons, "Data from…") is not part of the window and goes; the window itself fills the
  webview. The `.desk`, the window's shadow and rounded frame are the study's mock of a floating window: in the
  app the window's content is the page, on the `--surface` background.
- The data: `claude_usage::view::load(state_dir, windows, now)` (`crates/claude-usage/src/view.rs`) gives
  exactly the JSON the page draws. `examples/view_export.rs` shows the call. State dir from
  `claude_usage::store::default_state_dir()`.
- The desktop is Hyprland on Wayland (mars, jupiter). The daemon rewrites `state.json` every poll (about 5
  minutes); the database is SQLite in WAL mode, opened read-only by `view::load`.
- `NOW` in `app.js` comes from `generated_at`; in the app, times like "Read 6 min ago" and "Resets in" should
  tick with the clock between data updates (re-render each minute).

## What was ruled out, and how

- Other toolkits (egui, iced, gtk4, slint): decision 9; don't revisit.
- npm or a bundler: the build stays plain `cargo` (decision 9). The frontend is static files embedded in the
  binary.

## What a good answer looks like

- `crates/claude-usage-app`: Tauri 2, binary `claude-usage-app`, `edition.workspace = true`,
  `[lints] workspace = true`, dependency versions in `[workspace.dependencies]`. Builds with plain
  `cargo build` (no tauri-cli), the frontend embedded.
- Fonts bundled (Source Serif 4 and Inter, both OFL; keep their licence files), no network at runtime.
- Data pushed from Rust to the page (an event or a command the page calls), re-sent when `state.json` changes
  (a file watch, debounced), plus a minute tick for the relative times.
- Errors shown in the window (no state file yet, daemon not running), not a blank page.
- Single instance: `claude-usage-app --toggle` opens the window, or closes the running one if it is open. No
  tray icon, no decorations beyond what Hyprland needs; window title `Claude usage` and an app id/class
  `claude-usage` so a Hyprland window rule can match it in stage 3.
- System light/dark followed (the page's `prefers-color-scheme`); check it in both.
- `flake.nix`'s dev shell gets the libraries Tauri needs (webkitgtk 4.1, gtk3, libsoup 3, pkg-config,
  etc.), so `nix develop -c cargo build --workspace` works.
- Tests on whatever logic lives in Rust (the toggle's instance handling if testable, the watch debounce).
  Lint and the full tests pass.
- Checked by running it on this machine against the real state dir, with a screenshot (e.g. `grim -g` on
  the window, or `hyprctl clients` to find it) compared with the design page, in light and dark; note in the
  findings what you saw.
- Findings below as you go; commits on the branch; `docs/code.md` gets the new crate.

## Findings

- 21:52 Started from `main` at e6745d4. Tauri 2.13 (tao 0.38, wry 0.58, webkitgtk 2.54.3 from the dev
  shell). Plain `cargo build` works: `tauri-build` in `build.rs`, `tauri.conf.json` with `frontendDist: ui`,
  the `custom-protocol` feature on so the page is always the embedded one. `build.rs` prints
  `rerun-if-changed=ui`: without it a change to the page doesn't rebuild the binary (the first build embedded
  an empty `index.html` and kept it).
- 21:59 Frontend shared, not copied: `crates/claude-usage-app/ui/` holds `style.css`, `app.js`, `fonts.css`
  and the fonts; `design/usage-window/index.html` loads those plus its own `study.css` (controls, desk, mock
  frame) and `study.js` (theme and size buttons). `app.js` builds the window's markup itself and draws from
  `receive({view} | {error})`, fed by Tauri (`view` command, then `view` events) or by `window.VIEW`. Checked
  with headless Firefox: the study page before and after the split differ by under one pixel (ImageMagick
  `compare -metric AE`: 0.64 px), with the bundled fonts in place of Google's.
- 22:00 Fonts: the Google Fonts woff2 files the design loaded (Inter and Source Serif 4, latin and latin-ext,
  variable, Source Serif with the optical-size axis), with the same `unicode-range`s, and `OFL-*.txt` from
  google/fonts. So "→" falls back to the same system font as in the design.
- 22:03 The design's window at "560 × 700" is 750 px tall in Firefox (700 is its `min-height`; the content
  is taller). The app opens at 560 × 750 so all of it shows, as on the design page.
- 22:05 **WebKitGTK on Hyprland: the page came out collapsed** (no padding, no chart, tiny hero). The page
  reported `devicePixelRatio` -0.0104 (= -1/96), `innerWidth` -53760, font sizes 9000000px. GTK's
  `gtk-xft-dpi` is -1 there (no xsettings or GNOME settings daemon), and WebKit scales by it. Under Xvfb it
  rendered fine (X gives a DPI). Fix: `fix_dpi()` in `main.rs` sets `gtk-xft-dpi` to 96 × 1024 when it is
  ≤ 0, before the webview is made. After it: dpr 1, 560 × 750, the layout as designed.
- 22:05 App id: Tauri leaves the GTK application id unset, so the Wayland app id is the program name.
  `glib::set_prgname("claude-usage")` before the event loop gives `class: claude-usage` in `hyprctl clients`.
- Hyprland here is 0.57 with a Lua config: `hyprctl dispatch` takes Lua
  (`hl.dsp.exec_cmd("[float; size 560 750; center] cmd")`); `windowrulev2` lines are the old syntax (stage 3's
  window rule is `hl.window_rule({ float = true, match = { class = "claude-usage" } })` in
  `~/.config/hypr/hyprland.lua`).
- 22:08 Checked live on mars (Hyprland 0.57.2, eDP-1 at scale 1), each run a few seconds, floating at
  560 × 750, closed by PID or `--toggle`:
  - Light and dark (dark through `GTK_THEME=Adwaita:dark`) side by side with the design page in Firefox:
    the same layout, colors, fonts and chart; WebKit's glyph spacing is a touch looser than Firefox's
    (hinting), nothing else seen.
  - Live update: with `XDG_STATE_HOME` on a copy of the state dir, rewriting `state.json` by a rename
    (weekly 92% → 40%, forecast 55%) redrew the hero within 2 s.
  - A second start without arguments leaves one window; `--toggle` with one running closes it (process
    exits, socket file removed); `--toggle` with none running opens it.
  - Empty state dir: the window shows "No state.json in … yet. Is the claude-usage daemon running?" with a
    red dot and "No data".
  - Dark from the system setting itself: the portal's `color-scheme` here is 0 (no preference), so the window
    is light; WebKit follows GTK's dark preference (checked with `GTK_THEME`), but whether GTK 3.24.52 picks
    up a portal `color-scheme` of 1 without `GTK_THEME` or `gtk-application-prefer-dark-theme` was not
    tried (it would change the user's settings).
- 22:10 The page redraws every minute (the Rust side reloads the view on a 60 s tick, so `generated_at` and
  with it "Read … ago" and "Resets in" move on) and keeps a hover readout up across redraws. The dot turns
  amber when the last reading is over 15 minutes old (the daemon may be down) while the status says ok.
- Tests: `instance` (first claim is primary, later ones hand over in order, a stale socket file is taken
  over, unknown lines ignored), `watch` (settle waits for quiet and gives up at the cap; a rename of
  `state.json` reloads and a write to another file doesn't; the tick reloads and a state dir made later is
  watched), `data` (no dir, empty dir, broken state file give errors). 10 tests; full workspace 292 passed.
