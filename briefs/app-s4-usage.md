# Brief: `app` stage 4, the usage screen

Role: worker. Branch: `worktree-app-s4-usage` from `main`. Files it may touch: `crates/claude-app/`. Read-only:
`crates/claude-usage-app/ui/` and `design/usage-window/` (the desktop window: reuse its drawing code by copying
into the app's `ui/`, as stage 1 did with the fonts and palette, unless sharing the files is simple). Not
`crates/claude-hub/`, `crates/claude-usage*`, `nix/`, `docs/code.md`, `STATUS.md` or `plans/`.

## The symptom

The last part of `app` stage 4 (`plans/app.md`; `plans/hub.md` decision 10). The hub now sends
`ServerMsg::Usage(UsageInfo { available, view, reason, updated_ms })`: `view` is exactly the JSON the desktop
usage window draws (`claude_usage::view::load`), sent after login, on each change, and on `ClientMsg::Usage`.
The app shows it: a usage screen per machine with the same figures and history chart as the desktop window,
fitted to the phone (portrait, touch, light and dark), and a compact line on the home screen (the main limit's
percent and when it's forecast to run out) that opens it. When a hub says usage is unavailable (`no_daemon`,
`off`, `read_failed`), say so plainly; with several hubs, the readings are usually the same account's, so
show the freshest once rather than one per machine unless they differ.

## The evidence

- The protocol and the payload: `briefs/done/hub-s8-usage.md` (~110 KB with 4 weeks of history, at most every
  5 minutes), `crates/claude-hub/src/protocol.rs`, `crates/claude-usage/src/view.rs`.
- The desktop window: `crates/claude-usage-app/ui/` (`app.js` `receive()` draws from the same payload),
  `design/usage-window/`, `plans/desktop.md` (the user's decisions on its look).
- The app: `crates/claude-app/` (`docs/code.md`), stage 3–4 findings in `briefs/done/app-s*.md`.
- The user's hub runs as a systemd user service with real hubs paired in the app: test against a temp hub on
  its own socket and port with `usage_dir` pointing at a copy of the usage data (read-only), remove any test
  hub you pair, and don't touch the user's service, daemon or sessions.

## What was ruled out, and how

- The app polling the usage API itself: the hub forwards the daemon's figures (decision 10).

## What a good answer looks like

On the phone: the home line and the usage screen with live figures and the history chart, matching the
desktop window for the same data; an update arrives when the copy's `state.json` changes; a hub with no
daemon shows "unavailable"; light and dark both read well. Tests for the app's handling of `UsageInfo` (kept
per hub, freshest chosen, unavailable). Lint and tests pass. Findings: what you ran and saw, what the user
should try, the lines for `docs/code.md`.

## Findings

Worker log, 2026-12-03, from 21:55. Not marked large: the worker writes the code itself.

### What is there (22:05)

- The app matches `ServerMsg` with `_`, so `Usage` is dropped today. The hub sends it after the login's
  catch-up and on each change only (`same` ignores `generated_at`), so a reading's `generated_at` can be
  much older than the phone's now: the desktop window reloads every 60 s and uses `generated_at` as "now"
  for everything. The app keeps `generated_at` as the chart's now (the series end there) and uses the
  phone's clock for "read 3 min ago" and "resets in".
- `state.json` has no account id. Readings of one account share the weekly reset time (to the second:
  `2026-12-09T22:59:59.637514Z`, jitter below a second), so that is what tells accounts apart.

### Design (22:05)

- **Rust** (`src/usage.rs`): each hub keeps its last `UsageInfo` (parsed once: `state.fetched_at`, the
  weekly_all reset). `choose` makes the page's `UsageView`: one entry per hub (shown, same account but
  older, unavailable with its reason, or nothing heard) and the readings to show: available ones grouped
  by weekly reset time (within 10 minutes), the freshest of each group (by `fetched_at`, then
  `updated_ms`), freshest group first; a group whose window has ended is dropped when another remains.
  A reading with no weekly limit joins the first group. Sent as its own `usage` event (and a `usage`
  command), only when a hub's usage changes or a hub comes or goes, so the board's frequent events don't
  carry ~110 KB.
- **Page**: `ui/usage.js`, route `#usage`: the desktop window's hero, chart (legend, stacked areas,
  measured line, forecast, hourly strip, window paging, readout by touch), projects and pace, then the
  machines and what each sent. Copied from `crates/claude-usage-app/ui/app.js` with ids prefixed `u-`
  and the CSS scoped under `.usage`. Several accounts: one tab each. Home: a compact usage line under
  the title (percent, expected at reset, when it runs out or resets) that opens the screen.
