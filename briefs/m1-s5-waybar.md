# Brief: milestone 1 stage 5, `claude-usage waybar`

Role: worker. Branch: `worktree-m1-waybar` from `main`. Files it may touch: new `crates/claude-usage/src/waybar.rs`,
`src/lib.rs` (to add it), `src/main.rs` (the subcommand), new `crates/claude-usage/tests/waybar*.rs`, new
fixtures under `tests/fixtures/waybar/`, and a new `contrib/waybar/` with the config snippet and CSS. Another
worker is on `src/api.rs`, `src/predict.rs` and their tests at the same time; don't touch those, nor
`src/daemon.rs` or `src/store.rs`. Don't edit anything under `~/.config`: the lead applies the snippet to
the real waybar config after merging.

## The symptom

What has to exist at the end: `claude-usage waybar` reads `state.json` (written by the daemon) and prints one
line of waybar custom-module JSON. Context: `plans/MILESTONE1.md` decisions 2 and 7, and the `state.json` v2
schema in `briefs/done/m1-wire-forecast.md` (Findings) and `briefs/done/m1-s2-daemon-store.md`.

## The evidence

- A real daemon writes `~/.local/state/claude-usage/state.json` (still v1 until the lead restarts it with the
  new build; read-only for you). A v2 example is in the wire-forecast brief's Findings and at
  `/tmp/claude-1000/-home-norpie-repos-claude/6e6639f7-401f-447b-b169-bc1918ca0410/scratchpad/live/state/state.json`.
  Right now: `weekly_all` 79%, projected 132% ± 24.5 at reset, crossing 100% on 2026-12-01; Fable blocked
  until 2026-12-02T22:59:59Z.
- The user's waybar (`~/.config/waybar/config.jsonc`, read it but don't edit) uses custom modules with
  `"return-type": "json"` and `interval`, and Catppuccin Mocha colors in `style.css`: modules share a rule
  (background `#1e1e2e`, text `#cdd6f4`, radius 8px, padding 4px 8px, margin-left 8px, 13px), and each module
  sets its own color; red is `#f38ba8`, peach `#fab387`, yellow `#f9e2af`, green `#a6e3a1`, overlay `#6c7086`.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- Text (decision 2 and 7): the current and projected percent at reset of the limit most at risk, e.g.
  `79% → 132%`. "Most at risk" is the non-blocked limit with the highest projected percent; blocked limits
  are added as a short marker after it (e.g. `· Fable blocked`), and when every limit is blocked the text is
  the block and its end (`blocked until Wed 23:59`). Pick a small glyph prefix that fits the other modules.
- Class for CSS: `ok` (projected under 90), `warning` (90–100), `critical` (over 100, or crosses before
  reset), plus `stale` when `status` isn't `ok` or `fetched_at` is older than 15 minutes, and `missing` when
  there is no state file or it doesn't parse (text `claude ?`). Also `percentage` for waybar.
- Tooltip (pango markup, escaped properly): per limit, current percent, projected with spread, when it
  crosses 100%, the daily budget to stay under, the reset time in local time; the breakdown by surface; when
  the reading is from and the status message if stale.
- Pure function from the parsed state and `now` to the output, tested on fixtures: normal, warning,
  critical, one limit blocked, all blocked, stale, missing file, v1 state without `forecasts` (show current
  percent only). `--state-dir` as in the daemon.
- `contrib/waybar/claude.jsonc` (the module: `custom/claude`, `exec: claude-usage waybar`,
  `return-type: json`, `interval: 30`) and `contrib/waybar/claude.css` with rules for the classes in the
  user's palette.
- Lint and `nix develop -c cargo nextest run --workspace` pass. Paste the output for the real state file
  (v1 now) and for the v2 example in Findings.

## Findings
