# Plan: milestone 1, usage monitor and waybar module (2026-11-29)

PLAN.md's milestone 1: a daemon that records Claude plan usage over time and predicts when each limit runs
out, shown in waybar.

## Where it starts

- No crates yet.
- `GET https://api.anthropic.com/api/oauth/usage` answers with the Claude Code OAuth token from
  `~/.claude/.credentials.json` (`Authorization: Bearer`, `anthropic-beta: oauth-2025-04-20`). On 2026-11-29
  it returned `five_hour: null` (Max 20x, no session window), `seven_day.utilization: 76.0` resetting
  2026-12-02T23:00Z, and a `limits` array: `weekly_all` at 76 and `weekly_scoped` (model Fable) at 100.
  Percentages are whole numbers. Most other top-level fields are null codenames.
- `~/.claude/projects/*/*.jsonl` has every request with `timestamp`, `message.model` and `message.usage`
  (input, output, cache creation 5m/1h, cache read). The oldest file is from 2026-11-01.
- Waybar config is a plain file at `~/.config/waybar/config.jsonc` (not managed by nix); other custom modules
  are scripts in `~/.local/bin` with `return-type: json`.
- The system config is `~/repos/nix` (flake, home-manager). Its AGENTS.md forbids agents building or
  switching: the user runs `./switch.sh`.

## What the existing tools do

- Claude-Usage-Tracker (macOS): same endpoint or a claude.ai cookie; pace is `percent * window / elapsed`.
- claude-monitor.com (browser extension): official percentages with a pace marker, no published formula.
- Claude-Code-Usage-Monitor (Python): JSONL tokens against fixed per-plan token limits or P90 of past
  sessions; burn rate from the last hour; no weekly model.

## Decisions

1. **Token handling (user, 2026-11-29).** Read-only: never refresh the OAuth token. An expired token means
   the last reading is shown as stale.
2. **Bar text (user, 2026-11-29).** Current percent and projected percent at reset, e.g. `76% → 94%`, colored
   by risk. Everything else in the tooltip.
3. **Install (user, 2026-11-29).** Through nix: this repo's flake exports the package and a home-manager
   module with the systemd user service; `~/repos/nix` takes it as an input. Until there is a remote, the
   input is `git+file:///home/norpie/repos/claude` (default; the user may change it).
4. **Data (user, 2026-11-29).** Both sources: API percent is the truth, JSONL tokens fill in between 1% steps
   and give history from before the daemon ran.
5. **Crate name (default).** `claude-usage`, one binary with subcommands (`daemon`, `snapshot`, `waybar`).
6. **The exit (default).** The waybar module shows live numbers from the nix-installed daemon, and the
   predictor's backtest on the JSONL history beats the linear pace on the same data.

## Prediction design

Per limit, from the samples and the token history:

1. Calibrate percent per weighted token: fit the ratio between JSONL token totals (weighted per model and
   token kind) and the API's percent increments, refit as samples come in. Gives a sub-percent estimate
   between API steps and turns past JSONL history into percent.
2. Usage profile: expected usage per hour of the week from past weeks, recent weeks weighted more.
3. Intensity: how the current window compares with the profile so far, weighted toward recent days, so a
   quiet start followed by heavy use raises the forecast instead of averaging it away.
4. Project to the reset: expected percent at reset, and the time it crosses 100% if it does, with a spread
   from the past weeks' residuals. Also a budget: percent per remaining day that lands at 100%.

## Stages

1. **Crate and API client.** `crates/claude-usage`: read the token, call the endpoint, parse `limits` (and
   `five_hour`/`seven_day` as fallback) into typed limits; `claude-usage snapshot` prints them. Tests on a
   saved fixture. Exit: snapshot prints the live limits; tests pass.
2. **Daemon and store.** SQLite under `$XDG_STATE_HOME/claude-usage/`; poll every 5 minutes with backoff on
   errors and 429; stale state on an expired token; write a current-state JSON for readers. Exit: the daemon
   runs for an hour and records samples; tests on the store and poll logic.
3. **JSONL ingestion.** Incremental reads of the project logs into per-minute token buckets by model and
   kind, deduplicated by message and request id. Exit: totals match a direct count over the files.
4. **Predictor.** The design above, plus a backtest that replays past windows from JSONL and compares with
   the linear pace. Exit: backtest numbers in the log, better than linear.
5. **Waybar module.** `claude-usage waybar` prints the module JSON from the state file; add `custom/claude`
   to `~/.config/waybar/config.jsonc` and its styles. Exit: the module shows in the bar with the tooltip.
6. **Nix packaging.** Flake package and home-manager module here; the input and module enabled in
   `~/repos/nix`. The user switches. Exit: the service runs from the nix build.

Milestone 2 is the desktop app, planned once this one is done.

## Log

- 20:05 Researched the existing tools and the data sources (above). User answered the four questions
  (decisions 1–4).
