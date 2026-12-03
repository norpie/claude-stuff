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

### Code (22:10)

- 861e1ae `feat(app)`: `src/usage.rs` (`Reading`, `choose`, `UsageView`), each `Hub` keeps its last
  `UsageInfo` (kept while offline, gone with the hub), `Hubs::usage` and `take_usage_change`, the
  `usage` command and event in `lib.rs`; `jiff` (workspace) to read the timestamps, `claude-usage` as a
  dev-dependency for the test's store. Unit tests in `usage.rs` (times read from the view in the
  daemon's nanosecond format, one account shown once from the freshest, the hub's read time breaking a
  tie, another reset time shown beside, an ended window giving way, unavailable never hiding a
  reading, a reading without a weekly limit); `tests/hubs.rs`
  `usage_is_kept_per_hub_and_the_reading_is_shown_once` (a hub with usage `off` and one with
  `no_daemon`, then the store and state appear, a change, the hub stopped with the reading kept, the
  hub removed and the reading gone).
- b770107 `feat(app)`: `ui/usage.js` (the home line and `#usage`), the screen in `index.html`, the
  palette's chart colours and the scoped desktop rules in `style.css`, routes and events in `app.js`.

### On the phone (22:04 onward, Galaxy S24 Ultra, dark)

Two temp hubs from this worktree's debug build, paired by paste beside the user's `jupiter`:
`usage-test` (`serve --mod-socket /tmp/app-s4u/mod.sock --state-dir /tmp/app-s4u/state --listen
0.0.0.0:47951 --config /tmp/app-s4u/config.toml --machine usage-test`, `usage_dir = /tmp/app-s4u/usage`:
a copy of `state.json` and a backup of `usage.db` taken through Python's sqlite3 opened `mode=ro`) and
`no-daemon` (port 47952, `usage_dir = /tmp/app-s4u/empty`). Logs `/tmp/app-s4u/hub*.log`.

- The user's `jupiter` hub sends no usage (its service predates hub stage 8): with only it paired the
  home line stays hidden.
- After pairing `usage-test`: the home line "Weekly 20% → 100%, runs out Wed 03:56" with its meter and
  the expected-at-reset tick. The screen: "Read 3 min ago by jupiter", the hero (all models 20% → 100%,
  resets in 6 d 1 h, Thu 00:00; Fable 21% → 91%), the chart (Opus 7.0%, Fable 5.2 8.9%, Sonnet 0.3%,
  the measured line, the forecast with its band to 100%), the hourly strip, Pace, Projects, and
  Machines: jupiter "sent no usage; its hub may be older than usage", no-daemon "unavailable: no usage
  daemon there", usage-test "shown, read 3 min ago". Same figures as the daemon's state.
- An update: the copy's weekly percent set to 33 through a temp file and a rename at 22:06:58; the open
  screen showed 33% with the forecast's start moved within about 2 s.
- The readout: a tap on the chart shows the hour's figures ("Thu 09:00 … Claude Code here 12.2%,
  Measured 15%") and stays after the finger lifts.
- Changed after the first look: the chart title wrapped beside the window pager ("This window, by
  model"), now "By model" / "Earlier"; unavailable is amber rather than red.
- Several hubs: `no-daemon`'s directory given the same `usage.db` and a `state.json` an hour older
  (15%): the home line still showed one reading (33%), and its row on the screen said "same account as
  usage-test, read 1 h 4 min ago". Then a `state.json` with another weekly reset (61%, Sun 13:00): two
  home rows named by machine, and tabs on the screen.
- Found and fixed in ac00dfc: the screen kept the tab's position, so an account that became fresher
  took the tab over; the pick now follows the hub, and a home row opens its own account. The
  unavailable home line printed `[object HTMLSpanElement]` (the `el` helper takes text, not a child); it
  now names each machine's reason ("Usage unavailable. no-daemon: no usage daemon; usage-test: no usage
  daemon."). The chart's title and pager no longer wrap ("22 Nov – 29 Nov" had).
- Unavailable: both `state.json` files moved away: the home line gave the reasons, the screen "Usage is
  unavailable: no machine sent figures", the header "No data", and each machine's reason in amber.
  Moved back: the figures were back within about 2 s.
- Light mode (`cmd uimode night no`, put back to `yes`): the home line, tabs, hero, chart and an
  earlier week (Fable 5.1 in amber) all read well. Paging back and forth works.
- A Spotify promotion came to the front once while I drove the phone (22:09); I didn't touch it and
  brought the app back with `monkey`, checking the foreground app before taps after that.
- Teardown: both test hubs removed in the app (their readings went with them; the user's `jupiter`
  left), both hubs stopped by PID. The user's service, daemon and sessions untouched. The app on the
  phone is this branch's build (ac00dfc).

### Lint and tests (22:14)

Lint clean; `cargo nextest run --workspace`: 513 passed.

### What the user should try

Once the hub service runs hub stage 8 (the deployed `jupiter` hub sends no usage yet): the weekly line
under the home screen's title; tap it for the usage screen; drag a finger along the chart for the
readout, page to earlier weeks with ‹ ›, and compare with the desktop window.

### Open

- The user's own hub wasn't tried: its service predates hub stage 8 and sends no usage.
- "Same account" is judged by the weekly reset time (within 10 minutes): two accounts resetting within
  the same 10 minutes would show as one.
- The page gets ~110 KB per usage change per account (at most every 5 minutes); not measured for jank.
- Ages use the phone's clock; the chart's "now" is the hub's read time (`generated_at`), as on the
  desktop, so the series and forecast start there.

### Lines for `docs/code.md`

Under `crates/claude-app/`:

- `src/usage.rs`: plan usage from the hubs: `Reading` (a hub's last `UsageInfo`, its `fetched_at` and
  weekly reset read out), `choose` (the freshest reading per account, accounts told apart by the
  weekly reset time; each hub's role: shown, older, ended, unavailable, unheard) into `UsageView`.
- `ui/usage.js`: the home screen's usage line and the usage screen (`#usage`): the desktop window's
  hero, chart, pace and projects (copied from `crates/claude-usage-app/ui/app.js`), one tab per
  account, and what each machine sent.

And amend: `src/hubs.rs` keeps each hub's last usage (`Hubs::usage`, `take_usage_change`);
`src/lib.rs` the `usage` command and event; `ui/style.css` the chart palette and the desktop rules
scoped under `.usage`.
