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
