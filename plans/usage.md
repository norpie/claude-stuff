# Plan: `usage`, usage monitor and waybar module (2026-11-29)

PLAN.md's `usage`: a daemon that records Claude plan usage over time and predicts when each limit runs
out, shown in waybar.

## Where it starts

- No crates yet.
- `GET https://api.anthropic.com/api/oauth/usage` answers with the Claude Code OAuth token from
  `~/.claude/.credentials.json` (`Authorization: Bearer`, `anthropic-beta: oauth-2025-04-20`). On 2026-11-29
  it returned `five_hour: null` (Max 20x, no session window), `seven_day.utilization: 76.0` resetting
  2026-12-02T23:00Z, and a `limits` array: `weekly_all` at 76 and `weekly_scoped` (model Fable) at 100.
  Percentages are whole numbers. Most other top-level fields are null codenames.
- `~/.claude/projects/` has every request with `timestamp`, `message.model` and `message.usage` (input,
  output, cache creation 5m/1h, cache read): sessions at `<project>/<session>.jsonl` (62 files) and their
  subagents at `<project>/<session>/subagents/agent-*.jsonl` (31 files). The oldest file is from 2026-11-01;
  `cleanupPeriodDays` isn't set, so Claude Code's default cleanup keeps about 30 days.
- The JSONL covers Claude Code on this machine only. Usage from claude.ai, the desktop app or other machines
  counts toward the limits but isn't in it.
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
   module with the systemd user service; `~/repos/nix` takes it as an input. The input is the published repo,
   not a local path: the user publishes it at stage 6, and the lead stops and asks for that before wiring the
   input (user, 2026-11-29).
4. **Data (user, 2026-11-29).** Both sources: API percent is the truth, JSONL tokens fill in between 1% steps
   and give history from before the daemon ran.
5. **Crate name (default).** `claude-usage`, one binary with subcommands (`daemon`, `snapshot`, `waybar`).
6. **The exit (default).** The waybar module shows live numbers from the nix-installed daemon, and the
   predictor's backtest beats the linear pace when scored against recorded API samples (at least a week of
   them). The JSONL replay of older windows is a sanity check, not the measure: its percentages come from
   the predictor's own calibration.
7. **Several limits in the bar (2026-11-29).** The bar shows the limit most at risk. A limit at 100% shows
   as blocked until its reset instead of a projection. A stale reading (expired token, which will be common
   since the daemon never refreshes it) is marked in the bar and dated in the tooltip.
8. **History kept (2026-11-29).** Ingested token buckets stay in SQLite, so history outlasts Claude Code's
   30-day cleanup of the JSONL files.

## Prediction design

Per limit, from the samples and the token history:

1. Calibrate percent per weighted token: weight JSONL tokens per model and token kind with fixed relative
   weights (API price ratios to start), and fit one scale per limit against the API's percent increments,
   refit as samples come in. Fitting every weight from whole-percent steps is underdetermined. API increments
   the JSONL can't account for are recorded as unattributed usage (claude.ai, other machines) and kept out
   of the scale fit, so the ratio doesn't drift. Gives a sub-percent estimate between API steps and turns
   past JSONL history into percent.
2. Usage profile: expected usage per hour of the week from past weeks, recent weeks weighted more.
3. Intensity: how the current window compares with the profile so far, weighted toward recent days, so a
   quiet start followed by heavy use raises the forecast instead of averaging it away.
4. Project to the reset: expected percent at reset, and the time it crosses 100% if it does, with a spread
   that grows with the square root of the time left (fitted on the recorded windows). Also a
   budget: percent per remaining day that lands at 100%.

9. **A blocked scoped limit (default, 2026-11-29).** While a scoped limit (Fable) is at 100%, the
   projection of the limits that contain it (`weekly_all`) leaves that model's usage out of the forecast
   until its reset, since it can't be used. The user may change this.
10. **Several machines (user, 2026-11-29).** Every machine running Claude Code (jupiter, venus, mars) runs
    the daemon and forecasts from all machines' usage. Machines share the daemon's summary, not the JSONL:
    each daemon appends its own token buckets and API readings to `~/persist/claude-usage/<host>/` (already
    synced by syncthing between jupiter, venus, mars and luna) and reads the other hosts' folders. Nothing is
    synced into `~/.claude`. A daemon skips its API poll when another host stored a reading within the
    interval, so the account isn't polled three times as often. Usage none of them sees (claude.ai, the
    desktop app) stays the "elsewhere" stream.
11. **Cache reads (user, 2026-12-10).** Percent of a limit counts cache reads at a third of list price (0.033 of
    the input price), which fits both recorded weeks better. Dollar figures at list price keep 0.1.
12. **One usage answer for every lead (user, 2026-12-10).** `usage_now` says `spend`, `normal` or `hold`, so leads
   that read the same figures act the same way. The thresholds are in `workflow/LEAD.md`, How many agents; the
   12 hours in `hold` is a default. After the replay (user, same day): `spend` lasts until the forecast reaches 100%,
   there is no `hold` in the week's first 24 hours, and how many more fit is given only with `spend`, over at least
   an hour.

## Stages

1. **Crate and API client** (done). `crates/claude-usage`: read the token, call the endpoint, parse `limits` (and
   `five_hour`/`seven_day` as fallback) into typed limits; `claude-usage snapshot` prints them. Tests on a
   saved fixture. Exit: snapshot prints the live limits; tests pass.
2. **Daemon and store** (done). SQLite under `$XDG_STATE_HOME/claude-usage/`; poll every 5 minutes with backoff on
   errors and 429; stale state on an expired token; write a current-state JSON for readers. Exit: the daemon
   runs for an hour and records samples; tests on the store and poll logic.
   - [x] The service has recorded every 5 minutes since 2026-11-29 21:08
3. **JSONL ingestion** (done). Incremental reads of the project logs, walking the tree recursively so subagent
   transcripts are included, into per-minute token buckets by model and kind in SQLite, deduplicated by
   message and request id. Buckets are kept after the files are cleaned up. Exit: totals match a direct
   count over all the files, subagents included.
   - [x] Ingester state and buckets in SQLite, ingested by the daemon, forecasts in `state.json`
4. **Predictor** (in progress). The design above, plus a backtest against the linear pace: scored on recorded API samples
   once a week of them exists, with a JSONL replay of older windows as a sanity check. Exit: backtest
   numbers in the log, better than linear on the API samples.
   - [x] Fit a Fable weight from `weekly_scoped_shares`
   - [x] Leave a blocked model out of `weekly_all`'s forecast (decision 9)
   - [x] Session limit fallback by `group`
   - [x] Shares stored, and the daemon forecasting through `forecast_limits`
   - [x] Forecast after a block follows the switch to other models; current-pace run-out in the tooltip
   - [x] Usage the local logs can't explain as an "elsewhere" stream
   - [x] Limit resets used mid-window (weekly and Fable) handled, and deployed
   - [x] Checked on a real reset (weekly, 2026-11-29 23:52Z: detected, both limits zeroed)
   - [x] A scoped limit without past windows forecasts from the weekly profile (deployed on jupiter)
   - [ ] The backtest beats the linear pace on the recorded API samples (all models: at +6 h and +24 h in
     every window, at reset in one of three; Fable: behind in the last two windows. The 12 h prior didn't win)
   - [x] A spread that covers the outcome as often as it claims (68% / 96% within 1 / 2 over windows A to C, which it
     was fitted on; to check on window D after 12-23 23:00Z)
   - [x] The scale fit no longer runs low and calls local usage "elsewhere" (`briefs/done/usage-scale-low.md`)
   - [x] (not needed: window B's forecasts ran low, log 12-10) A forecast a burst doesn't inflate: intensity damped over short bursts, or aware of hours the user is
     away, so one busy evening doesn't read as the week's pace (12-04 01:41 said 107%, 10:51 said 88% with
     one point used between; `reflections/2026-12-03-hub-and-app.md`). Judged by the backtest.
5. **Waybar module** (done). `claude-usage waybar` prints the module JSON from the state file, per decision 7; add
   `custom/claude` to `~/.config/waybar/config.jsonc` and its styles. Exit: the module shows in the bar
   with the tooltip, including the blocked and stale cases.
   - [x] In the bar
   - [x] The tooltip, checked by the user (2026-12-02)
6. **Nix packaging** (done). Flake package and home-manager module here. Then the lead asks the user to publish
   the repo and waits; with the remote in place, the input and module are enabled in `~/repos/nix`. The user switches. Exit: the service runs from the nix build.
   - [x] Package and home-manager module in this repo
   - [x] The user publishes the repo
   - [x] Input and service in `~/repos/nix`; the user switches
7. **Several machines (decision 10)** (done). After the pace work merges, since it touches the same files.
   - Export: after each ingest, the new buckets are appended to
     `<shared>/<host>/buckets-<YYYY-MM>.jsonl` (minute, model, five counts; deltas, added on import) and each
     stored reading to `readings-<YYYY-MM>.jsonl` (the snapshot JSON). Append-only, monthly files, written only
     by their own host, so syncthing never sees two writers on one file. The host is the machine's hostname.
   - Import: each poll reads the other hosts' files from a stored offset per file, holding back a partial
     last line, into the store with a `host` column (migration 4): buckets keyed by host, minute and model so
     a re-import can't double count, readings deduplicated by fetch time. The own host's folder is never
     imported. A missing or empty shared dir means single-machine behaviour.
   - Polling: before polling, a daemon looks for a reading from any host newer than 80% of the interval and
     skips its poll if there is one; a little jitter keeps the hosts apart.
   - Config: `--shared-dir` on the daemon; a home-manager option `services.claude-usage.sharedDir` (default
     null, set to `~/persist/claude-usage` here). `~/repos/nix` enables the service and the option on
     jupiter, venus and mars; the user switches each.
   - Exit: with two machines running, both bars show the same forecast within one poll, the merged buckets
     equal the sum of each host's own, and the account is polled about once per interval in total.
   - [x] Sharing through `~/persist`, poll skipping, `sharedDir` option
   - [x] Deployed on jupiter and mars
   - [x] Hosts poll staggered, so only one calls the API; deployed
   - [x] The exit checked with real machines (one host polls, the other skips)
8. **Usage per project and an MCP server** (done). Token buckets carry the project (the git root of the request's
   `cwd`, worktrees mapped to their repo) through ingest, store and the shared files, and `claude-usage mcp`
   serves `usage_now`, `usage_history`, `usage_by_model` and `usage_by_project` over stdio to Claude Code
   sessions, reading only `state.json` and the database. Registered per machine with
   `claude mcp add -s user`. Exit: a Claude Code session answers "how much of my week did this repo use"
   and "when do I run out" from the tools on jupiter.
   - [x] Projects in the token data; `claude-usage mcp` with four tools
   - [x] Deployed and in use (user, 2026-12-02)
9. **Advice for leads (decision 12)** (landed; waits on the deploy). `usage_now` gives the answer with its reason, the agents active
   now and how many fit until the reset. Needs: none. Files: `crates/claude-usage/`. Exit: replayed over 12-09, it
   says `spend` through the evening, and the tests pass (`briefs/done/usage-advice.md`).
   - [x] The answer, the active agents and how many fit, in `usage_now`
   - [x] The cost of an agent-hour measured: 0.24%, leads counted
   - [x] `spend` through the evening, after the user's four changes to the rule
   - [ ] Deployed

`desktop` (the desktop app) needs this one closed.

## Log

- 20:05 Researched the existing tools and the data sources (above). User answered the four questions
  (decisions 1–4).
- 20:10 Reviewed the plan against the data. Changed: ingestion includes subagent transcripts and keeps
  history past the 30-day cleanup (decision 8); calibration fixes relative weights, fits one scale and sets
  aside unattributed usage; the backtest is scored on API samples (decision 6); the bar picks the limit most
  at risk and shows blocked and stale states (decision 7). User agreed.
- 20:12 User: no `git+file` input; they publish the repo at stage 6, and the lead asks them to then.
- 20:14 The live response also has `seven_day_breakdown` (window start, percent per surface: Claude Code,
  chat, cowork, other) and `weekly_scoped_shares`. The breakdown separates Claude Code usage from the rest,
  which the calibration's unattributed term needs. Crate skeleton on `main`; stages 1 and 3 started in
  parallel (`briefs/m1-s1-api-client.md`, `briefs/m1-s3-jsonl.md`), stage 3 without SQLite until stage 2
  lands.
- 20:17 Stage 1 merged (`e186eeb`): `claude-usage snapshot` prints the live limits; 11 tests pass. Not yet
  known: the session limit's `kind` (this plan has no five-hour window), so `session` and `five_hour` both
  map to it. Stage 2 started (`briefs/m1-s2-daemon-store.md`).
- 20:19 Checked hamed-elfayome/Claude-Usage-Tracker (4ba1fd4, 2026-11-13) for the session limit's name. It
  doesn't confirm one: its code reads the session from `five_hour` and treats any `limits` entry whose
  `group` isn't `weekly` as a session window. Only its hand-written test fixtures use
  `"kind": "session", "group": "session"`, which matches our guess. To do after stage 2 merges: also map an
  unknown kind with a non-weekly `group` to the session limit in `src/api.rs`.
- 20:20 Stage 3 merged (`bf50628`): totals match an independent count exactly on a frozen copy (98 files,
  22,640 responses); 20 tests pass. Found: the top-level `usage` misses advisor tokens and is zeroed in
  forked copies, so counts come from `usage.iterations` per iteration model; 312 responses repeat across
  session files. Open: the ingester's state (offsets, about 22k counted responses a month) goes into SQLite
  once stage 2 lands, with the buckets (decision 8). Stage 4 started (`briefs/m1-s4-predictor.md`) on pure
  inputs, so it doesn't wait for the store.
- 20:33 Stage 4 code merged (`47c040f`): calibration (one dollar-weighted scale per limit), profile,
  intensity, projection, spread, budget, blocked state, and the replay backtest; 35 tests pass. JSONL replay
  over the three past weeks: predictor MAE 2.8, linear 3.4 (81 points). Those weeks ended at 2–12% against
  this week's 77%+, so this doesn't rank the methods; the exit still waits on a week of daemon readings.
  Found: list-price ratios put Fable at 34% of `weekly_all` where `weekly_scoped_shares` says 50%, so the
  plan weighs Fable about 2.3× its list price relative to Opus. To do: parse `weekly_scoped_shares` and fit
  a per-model factor; decision 9 for the blocked Fable limit; the damping after a quiet start (a heavy day
  after three idle ones lifts the forecast 1.4×) is to be judged on the API replay.
- 20:41 Stage 2 merged (`dba436d`): the daemon polls, records into SQLite and writes `state.json` v1; 57
  tests pass. Started the real daemon from a copy of the release binary (state in
  `~/.local/state/claude-usage/`) at 20:41, for stage 2's hour-long run and the week of readings stage 4's
  exit needs. Notes: `resets_at` jitters by about half a second between polls (compare rounded); a 401
  before `expiresAt` is retried every interval. Started two workers: the daemon ingests the JSONL and
  writes forecasts into `state.json` (`briefs/m1-wire-forecast.md`), and per-model weights, decision 9 and
  the session fallback (`briefs/m1-weights-session.md`).
- 20:53 Merged the wiring (`76f65e6`): the daemon ingests the JSONL into SQLite on every poll and writes
  forecasts into `state.json` v2; 63 tests pass. First ingest 533 ms, later polls 4–11 ms. The current
  forecast has intensity 17.6 against the three light past weeks, giving 132% at reset. Started stage 5
  (`briefs/m1-s5-waybar.md`); the lead applies the waybar config after the merge. Decision 7's "most at
  risk" read as: the non-blocked limit with the highest projection, blocked limits as a marker beside it.
- 20:55 Merged the weights change (`5ddfe38`, merge `827bf34`): the Fable factor fitted from
  `weekly_scoped_shares` (2.30× its list-price weight relative to Opus), decision 9, and the session
  fallback by `group`; 77 tests pass. The first merge broke a daemon test, because reset times are now rounded
  to the minute, so it was taken back off `main` and redone with the test updated. With the factor and decision 9 the
  forecast for `weekly_all` drops from about 132% to 97.5% ± 7.7, with no crossing. The shares aren't stored
  or used by the daemon yet: a chore is on it (`briefs/m1-shares-wiring.md`).
- 20:58 Merged the shares chore (`ec1aebe`): shares on the snapshot and in the store (migration 3), the daemon
  forecasts through `forecast_limits`, `state.json` gains `excluded`, `excluded_until` and `factors`; 79 tests
  pass. Restarted the real daemon on this build (schema-1 database backed up in the scratchpad): the upgrade
  and full ingest (103 files, 0.8 s) worked. The endpoint has answered 429 since 19:56Z, after a worker's test
  daemon polled every 60 s beside the real one; the daemon backs off. Until a reading with shares is stored,
  no Fable factor is fitted and `weekly_all` shows 109% at reset instead of about 97%. Stage 2's hour-long run
  restarts from here.
- 21:00 Merged stage 5 (`8b57afe`, `82f25df`): `claude-usage waybar` with classes ok, warning, critical,
  partly-blocked, blocked, stale and missing; 94 tests pass. Applied it: the release binary installed at
  `~/.local/bin/claude-usage` (the nix package replaces it at stage 6), `custom/claude` first in
  `modules-right` and its CSS appended to `style.css` (originals backed up in the scratchpad), waybar reloaded
  with SIGUSR2. A screenshot shows `󰧑 80% → 109% · Fable blocked ⚠` in red, dimmed as stale while the daemon
  waits out the 429. Open: the bar's current percent is the forecast's (80) rather than the API's (79).
- 21:02 Stage 6, this repo's part: `packages.claude-usage` (tests run in the build) and
  `homeManagerModules.default` (`services.claude-usage`: the package on PATH and a systemd user service
  running `daemon`). rusqlite's `bundled` still links `-lsqlite3` in the nix build, so `sqlite` is a build
  input. `nix flake check` passes; the module evaluates against `~/repos/nix`'s home-manager to the expected
  unit. Waiting on the user to publish the repo; then the input and `services.claude-usage.enable` go into
  `~/repos/nix`, the user switches, and the session daemon and `~/.local/bin/claude-usage` are removed.
- 21:06 The user published the repo (github:norpie/claude-stuff, `main` at `8a24ace`). In `~/repos/nix`,
  uncommitted, beside the user's own uncommitted changes: the `claude-stuff` input (nixpkgs follows), a new
  `hosts/common/optional/claude-usage.nix` (staged as intent-to-add so the flake sees it) importing the
  home-manager module with `services.claude-usage.enable = true`, imported by jupiter. `flake.lock` gained only
  the new input (the previous lock is in the scratchpad). The unit evaluates to the same store path built here.
  Waiting on the user to switch.
- 21:10 The user switched. `claude-usage.service` runs from the nix store (`/nix/store/zh36y5bk…`) since
  21:08; stopped the session daemon and removed `~/.local/bin/claude-usage`, so waybar runs the nix binary.
  The session daemon's last poll (20:08:25Z) was `ok` and stored the first reading with shares; with the Fable
  factor fitted, `weekly_all` now projects 99% at reset. The service's first poll, 8 s later, got a 429
  and backs off 10 minutes. Stage 6's exit is met. Left: stage 2's hour-long run (on the service, from
  21:08) and stage 4's week of readings (until about 2026-12-06).
- 22:04 The user expects to run out in 8–9 h at the current pace; the tooltip said Wednesday 17:35.
  Readings since 20:41 climb 2.7–3%/h (6–7 h for the 18% left). Likely cause: decision 9 projects from the
  non-Fable models with a 48 h intensity half-life, while Opus took over Fable's work only once Fable
  blocked. Worker on it (`briefs/m1-pace.md`): measure intensity since the block, a shorter half-life, and
  a current-pace run-out in `state.json` and the tooltip.
- 22:18 User asked how usage on other machines is handled. Today the breakdown files remote Claude Code under
  `claude_code`, so the fit treats it as local. Added to the pace worker (user-approved): an "elsewhere"
  stream for increases the local tokens don't explain, kept out of the fit and included in pace and
  projection. Planned stage 7 (decision 10): daemons on every machine share buckets and readings through
  `~/persist`; syncing the raw JSONL was dropped (hundreds of MB per machine, and two-way sync into
  `~/.claude/projects` would break `/resume` and spread each machine's cleanup).
- 22:26 Merged the pace work (`df809fe`..`77d97b2`); 106 tests pass. Intensity after a block is measured from
  the blocked model's last use (19:07 tonight); half-life 24 h (replay MAE 1.59 against 1.62 at 48 h and 1.97
  linear: within noise, chosen for evening out a day); current pace over 2 h as the larger of the scaled
  tokens plus elsewhere and the readings' rate (at least 3 steps in 2–6 h); the "elsewhere" stream refits the
  scale only on stretches where it stays flat. On a copy of the real database at 21:58: pace 2.91%/h, reaching
  100% Mon 04:09 (the user expected 8–9 h); the projection at reset is 182% ± 38, which extrapolates the
  evening's rate over three days and is probably high. Open: the first-hour prior after a block reprices the
  blocked model's tokens at Opus prices and came out about 4× low tonight.
  The service gets 429s often even at 5 minutes (20:48Z, 21:03Z, 21:13Z), with nothing else of ours polling.
  Claude Code itself probably calls the same endpoint on the same token, so stage 7's poll sharing matters
  more than planned, and the interval may need to be longer.
- 22:52 Merged stage 7 (`914d0d6`, `ce8ed70`, `974a27e`); 116 tests and the nix build pass. Two daemons on
  scratch dirs as different hosts made one API call per interval between them and ended with identical
  buckets and readings. Also fixed: the forecast left out the reading just fetched (the poll's time was taken
  before the fetch). Found and stopped two daemons left running by the wiring worker's live run (interval 60 s,
  since 20:49 and 20:51): they, not Claude Code, are the likely cause of the evening's 429s. Workers are now
  told to stop their processes before reporting (`.claude/agents/worker.md`). In `~/repos/nix`, uncommitted:
  `sharedDir = /home/norpie/persist/claude-usage` in `hosts/common/optional/claude-usage.nix`, which the user
  had already enabled on jupiter and mars (not venus). Deploying needs the user to push, the `claude-stuff` lock updated, and a switch on each
  machine.
- 23:07 Limit resets (support articles 17007452 and 17506494): a weekly reset puts the weekly usage back to
  full at once and keeps the reset day and time; a Fable reset removes Fable's usage from both the Fable
  limit and `weekly_all` (80% with 50 Fable → 30%). Max gets one to three Fable resets until 2027-03-08. The
  predictor assumed usage only grows within a fixed window, so a reset would collapse the scale. The user
  plans a weekly reset soon (the high usage this week is another project at full pace). Worker on it
  (`briefs/m1-resets.md`): reset events found in the stored readings, the zeroed models' earlier tokens
  dropped from everything that measures this window.
- 23:30 Merged the reset handling (`b16db63`, `b265cba`); 126 tests and the nix build pass. Resets are found in
  the stored readings (a fall of more than 1.5 points with the same reset time), told apart by `weekly_all`
  falling to about zero (weekly) or to about its non-Fable part (Fable), and the zeroed models' earlier
  tokens are dropped from calibration, factor fit, elsewhere and the readings' pace. The worker kept
  intensity on all tokens, against the brief: a reset returns percent, not demand, and the brief's version
  projected 24.7% at reset after a simulated weekly reset against a pace of 2.5%/h; kept. Simulated on copies
  of the real database: Fable reset 85→35 gives 89.8% at reset; weekly reset 85→0 gives 100.5%.
  Stage 7 live: jupiter and mars exchange buckets and readings through `~/persist`, but both poll about 2 s
  apart every interval (syncthing is slower than that), so the skip rule never fires. Chore on it
  (`briefs/m1-poll-phase.md`): settle the hosts half an interval apart. No 429s since the stray daemons
  were stopped.
- 23:36 Merged the polling stagger (`493fe94`); 135 tests and the nix build pass. The brief's rule failed in
  simulation (both hosts move together); the host ranked r of n by name aims for r × interval / n after the
  first host's latest reading, and rank 0 never moves. Simulated with 20–60 s sync latency, 2 and 3 hosts end
  at one API call per interval; the worst seed takes about 15 intervals to settle.
- 23:50 The user wants a small MCP so Claude Code sessions can query usage, with per-project usage (user's
  choice). Planned as stage 8; worker on it (`briefs/m1-s8-mcp.md`). The weekly reset test waits for the
  user.
- 00:12 (2026-11-30) Merged stage 8 (`626c2f2`, `138aedf`); 149 tests and the nix build pass. Buckets carry the
  project (migration 5 recounts this host's logs once at the next start, without re-exporting); on a copy
  of the real database the per-minute, per-model totals are unchanged and every token got a project
  (`Leonida/tandem` 75.5% of `weekly_all`, the project sum equal to the 86.3% total). `claude-usage mcp`
  (rmcp 3.12, stdio) serves `usage_now`, `usage_history`, `usage_by_model`, `usage_by_project`, reading only
  `state.json` and the database (opened read-only, schema 4 or 5). Register per machine with
  `claude mcp add -s user claude-usage -- claude-usage mcp`.
  Stage 7 on the real machines, after the user switched to `a4f9a59`: since 22:40Z only jupiter stores
  readings (every 5 min) and mars none, so mars skips; mars's journal not checked from here.
- 2026-11-30 11:31: the user's weekly reset, checked live. Detected at 23:52:56Z between the 23:50 and 23:55
  readings; the API zeroed both `weekly_all` (87 to 0) and Fable (100 to 0), reset time unchanged
  (2026-12-02T23:00Z). `weekly_all` forecast after it: 55% at +13 min, up to 78% with the overnight run, 75% ±
  23 at 10:19Z with usage 19%: plausible. Fable: linear (no past Fable windows), 329% at +13 min, 116% at
  10:19Z though flat at 17% for five hours. Worker on `briefs/done/m1-scoped-profile.md` to borrow the weekly
  profile for a scoped limit without its own.
- 2026-11-30: scoped-profile merged. Fable had no tokens in past windows (first used 11-26), so its own
  profile was empty. A scoped limit with an empty profile now borrows all models' profile at its share of
  this window's weighted usage (0.56–0.57 tonight); `state.json` adds `borrowed_share`. Replay of tonight:
  Fable at reset 64–88% instead of 116–258%, weekly unchanged. Open: intensity ~30–35 as this week's usage
  is 9–50× past weeks'; the borrowed profile lacks the elsewhere series; MCP doesn't show `borrowed_share`.
- 2026-11-30 12:37: scoped-profile deployed on jupiter (lock `cf6ff99`). First state: Fable 18% now,
  76% ± 26 at reset, borrowed share 0.55, upper bound crossing Wed 22:40 local; weekly 20%, 74% ± 23.
- 2026-12-02 21:31 User: deployed and in use for a couple of days; the tooltip is fine. Stage 5 and 8 closed.
  Only stage 4's backtest is left (about 12-06). `desktop` starts now, on stage 3.
- 2026-12-04 20:49 The Fable-scoped scale in `state.json` is 0.000377 where the share data implies about 0.0376 (a factor of 100), so the Fable limit's `elsewhere` was 20.8 of 21% and `spend`'s Fable shares read near 0; found by `spend` stage 2. A worker on it (`briefs/done/usage-fable-scale.md`).
- 2026-12-04 20:56 Fixed (`briefs/done/usage-fable-scale.md`): not a units error. `fit_stretches` measured each later flat stretch from the reading that had raised the elsewhere level, a reading high by selection, so the scale came out low and the scale-and-level rounds walked it down (Fable 0.0483 → 0.000376; all models 0.0248 → 0.0188 without converging). Later stretches now get their own offset. On a copy at 19:45Z: Fable scale 0.0468, elsewhere 20.8% → 1.4%, at reset 55.7% → 70.0%; all models 0.0229, elsewhere 7.3% → 2.5%, 1% = $53 → $44. All models is still about 7% under the share data's 0.0247 (the tolerance's bias). The deployed daemon refits on its first poll; no migration. A third runaway of the kind `briefs/done/m1-pace.md` item 6 records. 627 tests pass on `main`.
- 2026-12-07 08:50 Database backtest landed (`2cfb2f6`..`7da94b1`, `briefs/usage-backtest.md`): `examples/db_backtest.rs` over `backtest::replay_limits`, each hour replayed from data cut at that hour (a test checks there is no look-ahead); 1092 tests pass. Window A at reset, MAE predictor / linear: all models 7.8 / 7.7, Fable 7.2 / 1.9 (linear overshot a limit that reached 100, and the cap scores it a hit). The predictor beats linear at +6 h and +24 h in both windows (+24 h all models: A 10.1 / 21.1, B so far 3.9 / 12.7). The spread is too narrow (all models within 1 / 2 spreads 55% / 76% against 68% / 95%). The 12-04 107% → 88% swing was intensity decaying through quiet nights the profile expected busy, not a burst; Fable stays inflated after going unused because the 24 h prior holds intensity at 0.4 or more. Half-life and prior variants trade A against B, so no default changed. The exit waits on B's at-reset numbers: rerun after 12-09 23:00Z with the command in the brief.
- 2026-12-10 00:08 Backtest rerun with window B complete (`briefs/usage-backtest.md`). At reset, MAE predictor / linear: all models 12.8 / 10.1, Fable 31.2 / 31.9. The predictor still wins at +6 h (1.7 / 2.5, 2.0 / 3.3) and +24 h (4.4 / 9.0, 8.3 / 14.0). The all-models forecast ran about 20 points low with one to four days left, as 43 of the 99 points came in the last two days, so burst damping is dropped. The spread is far too narrow (47% / 59% within 1 / 2). A 12 h intensity prior is better at reset on both limits in both windows, but was picked after seeing them: default unchanged, tested on window C.
- 2026-12-10 00:16 The unexplained usage (7.4 points at 12-09 02:26, 10.6 at the week's end) is the daemon's scale fitting about 10% low: a plain fit of the readings against the logs leaves 1.5 points. Separately, cache reads seem to count at about a third of list price, which fits the readings better and leaves the forecasts as they are. `briefs/done/usage-scale-low.md`.
- 2026-12-10 00:18 The user chose the lower cache-read weight (decision 11). The worker on `briefs/done/usage-scale-low.md` makes it after the scale fix, as both change the same files.
- 2026-12-10 01:14 Landed (`5347819`, `9f9b393`, `briefs/done/usage-scale-low.md`): the scale is fitted from blocks of usage, apart from the elsewhere level, and limits count cache reads at 0.033 (decision 11). Window B's elsewhere goes from 10.6 to 0, 1% from $42 to $38 at list price; known outside streams added to the readings come back within about a point. Limits: a spell under 2 points, or slower than a fifth of local usage, isn't reported, and one spread over the whole week reads about 3 of 22 points low. Backtest at reset, all / Fable: A 7.4 / 6.2, B 12.8 / 31.1, none worse than before. The spread is unchanged (B 47% / 57% within 1 / 2). State files work between old and new programs both ways. 1168 tests pass.
- 2026-12-10 15:40 Stage 9 landed (`a8335d4`..`a857f83`, `briefs/done/usage-advice.md`); 1195 tests pass. An agent-hour costs 0.24% of the week with leads counted (0.35 counted subagents only); `LEAD.md` corrected. Replay of 12-09: `spend` from 12:00 to 22:20, then `normal` to the reset, with the week ending at 99%. Hourly from 11-30, every `hold` fell in the new week's first day (12-03 02:00 to 12-04 02:00) and was a false alarm. Four changes to the rule are with the user; the thresholds stay as given until then.
- 2026-12-10 15:44 The user took all four changes to the rule (decision 12). Replayed: 12-09 is `spend` from 12:00 to the reset, and of the 25 hourly `hold`s since 11-30 three are left, 12-04 00:00 to 02:00, just past the first 24 hours.
- 2026-12-21 21:43 Promotion spans (`briefs/usage-promo.md`, branch `worktree-usage-promo`): tokens in the holiday span (12-21 19:00Z to 01-04 00:00Z) count half (`predict/promo.rs`, `Weights::weigh_at`); the profile and intensity measure unweighted demand and each projected hour is converted at its factor. `weekly_all` at 12-21 20:28Z on a database copy: 87.8% at reset against 102.4% without the span; scale 0.0483 against 0.0482. 1480 tests pass.
- 2026-12-23 03:55 The 12 h prior and the spread (`briefs/usage-spread.md`, `038e5cd`, `de2e040`). On windows C and D the 12 h prior is worse than the default on all models (C at reset 23.8 against 22.4, D so far 8.8 against 7.0) and better on Fable (7.3 against 11.9, 6.1 against 9.0): default unchanged. The spread is now 31 points × √(share of the window left) in place of past windows' relative errors, and covers 68% / 96% within 1 / 2 at reset over A, B and C against 52% / 80% before; fitted without C, it covers C's all models 43% / 98%. D's forecasts so far fall within it 99 to 100% of the time. Exit not met in full: at reset, MAE predictor / linear, C is 22.4 / 27.7 on all models and 11.9 / 4.1 on Fable, and Fable also loses at +6 h and +24 h in C and D, where it was hardly used. Rerun when D has ended (12-23 23:00Z). Needs a daemon rebuild and restart.
