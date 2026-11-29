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

20:45–20:59, worker. Commits `8b57afe` (module, subcommand, tests, fixtures) and `82f25df` (contrib). Lint
clean; `nix develop -c cargo nextest run --workspace`: 78 passed, 0 skipped (15 new in `tests/waybar.rs`).
Only the files this brief lists were touched.

### What exists

- `src/waybar.rs`: `read(path) -> Result<State, String>` and `render(Result<&State, &str>, now, &TimeZone)
  -> Output {text, tooltip, class: [..], percentage}`, pure. `read` inserts an empty `forecasts` when the key
  is absent, because `daemon::State` has no serde default for it and a v1 file wouldn't parse otherwise.
- `claude-usage waybar [--state-dir DIR]` (default as for `daemon`) prints one line and always exits 0.
- Text: glyph `󰧑` (U+F09D1, Nerd Fonts' brain), then `79% → 133%` for the open limit with the highest
  projection, ` · Fable blocked` per blocked limit (model name, or a short kind name), and a trailing ``
  (U+F071) when stale. With no forecast (v1, or `null`) the limit shows its API percent only (`79%`), and
  its "projection" for picking the top limit is that percent. A limit at 100% with no forecast counts as
  blocked until its `resets_at`. All blocked: `blocked until Wed 23:59`, which is the latest end among
  unscoped blocked limits (they block every model), else the earliest scoped one.
- A limit whose reset (or block end) has passed shows as `reset`, with "reset …, no reading since" in the
  tooltip. With an expired token a stale file can outlive the window, and it would otherwise show Fable
  blocked forever.
- Classes: one of `ok` (<90), `warning` (90–100), `critical` (>100 or `crosses_at` set, and all-blocked);
  `blocked` when every limit is blocked, `partly-blocked` when some are; `stale` when `status` isn't `ok`
  or `fetched_at` is null or over 15 min old; `missing` alone when the file can't be read or parsed (text
  `claude ?`, the reason in the tooltip). `percentage` is the shown projection rounded and clamped to 0–100.
- Tooltip (Pango, `& < > " '` escaped): per limit `<b>label</b>: 79% now, 133% ± 25 at reset`, then when it
  reaches 100%, the daily budget (while under 100%), and the reset in local time; blocked limits as
  "blocked until"; the breakdown rows as percent of the weekly limit; "Reading from … (n min ago)"; the
  status message in italics when stale; and "The daemon hasn't polled since …" once `next_poll_at` is more
  than 15 min past.
- `contrib/waybar/claude.jsonc` (`custom/claude`, `exec: claude-usage waybar`, `return-type: json`,
  `interval: 30`) and `contrib/waybar/claude.css`: the shared module rule, then green/yellow/red for
  ok/warning/critical, red background with dark text for `blocked`, `opacity: 0.6` for `stale` (keeps the
  risk color), overlay gray for `missing`. Not tried in a running waybar (the brief keeps that to the lead).
  `custom/claude` also has to go into `modules-right`; the snippet's comment says so.

### Tests (`tests/waybar.rs`, fixtures in `tests/fixtures/waybar/`)

normal (top limit picked, full tooltip compared exactly, including escaping of a breakdown name), times in a
fixed +01:00 zone, warning, critical (with both crossing times), one blocked (`one-blocked.json` is the v2
example with status set to `ok`), all blocked (weekly_all's later end wins over Fable's earlier one), stale
status with an escaped message, ok but 15 min 1 s old, daemon not polling, v1 (`v1.json` is a copy of the
real v1 file taken at 20:56), past the reset, missing file, malformed file, one-line JSON with the four
keys.

### Output on the real files

Real `~/.local/state/claude-usage/state.json` at 20:56, still v1 (status stale from a 429):

```
{"text":"󰧑 79% · Fable blocked ","tooltip":"<b>Weekly, all models</b>: 79% now, no forecast\n  resets Wed 2 Dec 23:59\n<b>Weekly, Fable</b>: blocked until Wed 2 Dec 23:59\n\nBy surface:\n  Claude Code: 79% of the weekly limit\n  Chats: 0% of the weekly limit\n  Cowork: 0% of the weekly limit\n  Other: 0% of the weekly limit\n\nReading from Sun 29 Nov 20:51 (5 min ago)\n<i>Stale: rate limited, retry after 0s</i>","class":["ok","blocked","stale"],"percentage":79}
```

(That run was before the class split; it now gives `["ok","partly-blocked","stale"]`, as the v1 test
checks.) By 20:58 the real daemon had been restarted and writes v2:

```
{"text":"󰧑 80% → 109% · Fable blocked ","tooltip":"<b>Weekly, all models</b>: 80% now, 109% ± 13 at reset\n  reaches 100% Wed 2 Dec 03:43\n  budget 6.5% a day to stay under 100%\n  resets Thu 3 Dec 00:00\n<b>Weekly, Fable</b>: blocked until Thu 3 Dec 00:00\n\nBy surface:\n  Claude Code: 79% of the weekly limit\n  Chats: 0% of the weekly limit\n  Cowork: 0% of the weekly limit\n  Other: 0% of the weekly limit\n\nReading from Sun 29 Nov 20:51 (7 min ago)\n<i>Stale: rate limited, retry after 0s</i>","class":["critical","partly-blocked","stale"],"percentage":100}
```

The v2 example in the scratchpad (`…/scratchpad/live/state/state.json`), at 20:58:

```
{"text":"󰧑 80% → 133% · Fable blocked ","tooltip":"<b>Weekly, all models</b>: 80% now, 133% ± 25 at reset\n  reaches 100% Tue 1 Dec 02:10\n  budget 6.5% a day to stay under 100%\n  resets Wed 2 Dec 23:59\n<b>Weekly, Fable</b>: blocked until Wed 2 Dec 23:59\n\nBy surface:\n  Claude Code: 79% of the weekly limit\n  Chats: 0% of the weekly limit\n  Cowork: 0% of the weekly limit\n  Other: 0% of the weekly limit\n\nReading from Sun 29 Nov 20:51 (6 min ago)\n<i>Stale: rate limited, retry after 0s</i>","class":["critical","partly-blocked","stale"],"percentage":100}
```

### Open

- The real file's forecast now has `resets_at` `23:00:00Z` where the snapshot has `22:59:59.75Z`, so the
  tooltip says "Thu 3 Dec 00:00" local. That is the predictor's rounding, harmless, but the day name flips
  at midnight local. The bar could round reset times down to the minute if that reads oddly.
- The bar's current percent comes from the forecast's `current` (API reading plus calibrated usage since),
  so it can show 80% while the API says 79%. Using the snapshot's percent instead is a one-line change if
  the user prefers the API number there.
- If `LimitForecast` gains a required field, older state files would fail to parse and show `claude ?`;
  new fields should be `Option` or `#[serde(default)]` in `daemon.rs`.
