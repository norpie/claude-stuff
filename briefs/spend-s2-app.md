# Brief: `spend` stage 2: each session's share of the plan in the app, and the expected mark

Role: worker. Branch: `worktree-spend-s2` from `main`. Files it may touch: `crates/claude-app/` (its `ui/`,
`src/`, tests). The hub only if a field stage 2 needs is missing, and then say why in Findings. Not
`docs/code.md`, `STATUS.md`, `plans/` or other briefs: list what `docs/code.md` should gain in Findings and
the lead adds it.

## The symptom

What has to exist (`plans/spend.md`, stage 2 and decisions 2–4):

- **The session header, option B** (decision 3; the mockup is `design/spend-header/mock.html` and
  `header.png`, the "B" one): Context and Plan side by side, small labels above. The Plan bar is the whole
  weekly all-models limit: all use so far in grey, this session's share (`SessionInfo.spend.total.all`,
  with its agents) in the accent colour, and the even-pace tick. The figure beside it; the Fable share
  (`total.scoped` with model Fable) beside that only when the session used Fable. The header already has
  the context bar, the tree button and, since `notify2` stage 3, the bell (`#t-watch`): fit them all at
  phone width.
- **The agent tree** (`ui/agents.js`): the lead card gets the same Context and Plan pair. Each agent row
  shows its own share (`Agent.spend.own`) and, when it has agents under it, its share with them
  (`spend.total`). The mockup's tree (drawn with option A's header) shows the rows; only the lead card
  changes to B.
- **The expected mark on the app's usage screen and home line** (`ui/usage.js`): the even-pace tick on both
  weekly bars, as the desktop window now has (`crates/claude-usage-app/ui/app.js` `evenPace`,
  `.meter-pace`; usage.js copies that window's code).
- Figures under 0.001% come as 0 from the hub; show something sensible for a session that has used almost
  nothing (your call; say what in Findings). A hub without `spend` (older) shows the header as today.

## The evidence

`plans/spend.md`, `briefs/done/spend-s1-data.md` (the protocol fields: `SpendInfo { own, total }`, each
`Spend { all, scoped: [{model, percent}] }`, rounded to 0.001; sent every 10 s), `docs/code.md` (app
section), `crates/claude-hub/src/protocol.rs`, the app's `src/board.rs` (session and agent views),
`ui/transcript.js` (`renderSessionControls`, the header), `ui/agents.js`, `ui/usage.js`.

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions. The
  hub reads the daemon's `state.json` read-only for the rates; don't stop the user's `claude-usage` daemon
  or write to its database.
- **The test phone** is the Note20, `ANDROID_SERIAL=R5CN807MWEY` on every adb command,
  `claude-app-install` included. Never the S24. Take `flock /tmp/note20.lock` per check and give it back
  between checks. Pair it only with your temp hubs and unpair at the end. Screenshots in `/tmp/spend-s2/`.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).
- No phone notifications to the user.

## What a good answer looks like

On the Note20 against a temp hub, with a session that ran an agent with a sub-agent (haiku keeps it cheap):
screenshots of the header (B, with and without a Fable share if you can get one; without is fine if not),
the tree with the lead card and the agents' own and total shares, and the usage screen and home line with
the even-pace tick. The figures on screen match `watch`'s. Tests where the Rust side has them (view
fields). Lint and all tests pass. Findings: screenshots, lines for `docs/code.md`, what is left open.

## Steps

Shared rules for the page (steps 2–4):
- **Share figure** (`fmtShare(v)`, one helper used by the header, the tree and the agent rows): `v >= 1`
  one decimal (`6.0%`), `0 < v < 1` up to three decimals with trailing zeros dropped (`0.75%`, `0.002%`),
  `v == 0` `<0.001%` (the hub rounds anything under 0.001 to 0, and a session that has made no request yet
  has used under 0.001 too, so the label is true for both).
- **Fable share**: `spend.total.scoped` entry with `model === "Fable"`, shown only when present.
- **The week's reading for a session**: `Usage.week(hub_id)`: the usage entry for that hub
  (`data.entries[].hub_id`), its `shown` index into `data.shown`, and from that view's state the
  `weekly_all` limit: `{ percent, pace }`, `percent` the same "current" the home line shows
  (`f.current` when projected, else `l.percent`), `pace` from `evenPace`; `null` without a reading.
- **The Plan bar**: grey fill `0..week` (`--ink-3`, faded as in the mock), the session's `total.all` in
  `--accent` from `max(0, week - total)` with width `min(total, week)` (min-width 2px when total > 0 so
  it shows), the even-pace tick as `.meter-pace`. No reading: the accent part from 0 alone, no grey, no
  tick. A session without `spend` (older hub): no Plan, today's header and lead card.

1. **View fields** (`crates/claude-app/src/board.rs`, and other Rust literal sites that need the field).
   `SessionView.spend` and `AgentView.spend`: `Option<SpendInfo>` copied from `SessionInfo.spend` and
   `Agent.spend`. A test in `board.rs`: a snapshot with spend on the session and on a nested agent shows
   both in the views (`tree` and `agents`), and none when absent. Also `ui/app.js` `withoutFigures`
   drops `spend` so the home screen doesn't redraw every 10 s. Check: lint, `cargo nextest run -p
   claude-app`.
2. **Even pace on the usage screen and home line** (`ui/usage.js`, `ui/style.css`). Copy `evenPace` and
   `WEEK_MS` from `crates/claude-usage-app/ui/app.js` (pace against the reading's `NOW` on the screen,
   `Date.now()` on the home line, which has no `NOW` of its own); the `.meter-pace` mark in `limitRow` (so
   on the all-models and every weekly scoped bar, Fable included) and on the home line's `.uh-meter`, with
   the aria-label as the window has it. Style `.meter-pace` as the window does, its shadow in the colour
   behind the meter. Add `Usage.week(hub_id)` above, and on each `receive` call the transcript head and
   `Agents.render()` again (through a callback the page sets, e.g. `Usage.onChange(fn)`, so usage.js
   doesn't reach into app.js). Check: `node --check` on the file; the page loads in the desktop build
   (`cargo build -p claude-app`) without console errors if you can run it headless, else leave to step 5.
3. **Header B** (`ui/app.js` `renderTranscriptHead`, `ui/agents.js` for the shared pieces, `ui/style.css`).
   Main conversation with `s.spend`: the `.t-treebtn` becomes a block button: one row of two halves,
   each a small uppercase label with its figure at the right (`CONTEXT  143k / 467k`, `PLAN  6.0% · F
   0.4%`, the Fable part in `--m-fable`), the bar under each (the context bar as `Agents.meter` draws it,
   at the full half's width); under them the agents line (`6 agents · 2 running`, `No agents` when none)
   with the chevron. The mockup is `design/spend-header/mock.html` panel B; reuse its class ideas but
   name them in the app's style. Put the plan bar and the label-and-figure halves in `agents.js` and
   export them (`Agents.plan(s)`, `Agents.halves(s)` or similar) since the tree's lead card uses them too.
   Without `s.spend`: today's button unchanged. An agent's transcript head unchanged. Must fit 360 px
   wide (the t-bar with End, bell and state is above and not changed). Check: `node --check`; lint and
   tests still pass.
4. **The tree** (`ui/agents.js`, `ui/style.css`). The lead card: under its top line the same two halves
   as the header (instead of the lone `meter`), when `s.spend`. Each agent row with `a.spend`: on its
   `ag-sub` line, right-aligned, the own share in the accent colour, and when it has children
   `<own> own · <total> with agents`; a Fable part (`· F 0.4%`) after it when `total.scoped` has Fable.
   Folded rows show the total (`<total>` with agents) only. Without `a.spend` the row as today. Check:
   `node --check`; lint and tests pass.
5. **Live check** (me). Temp hub from this branch (own socket, port, state dir, `usage_dir` a copy of the
   daemon's `state.json` and a read-only backup of `usage.db`), `watch` paired, a `claude -p --model
   haiku` session in `/tmp/spend-s2/proj` (hub plugin from this worktree, `hub@claude-stuff` off) that
   runs an agent which runs a sub-agent. APK on the Note20 (`ANDROID_SERIAL=R5CN807MWEY`, `flock
   /tmp/note20.lock` per check), paired to the temp hub only. Screenshots in `/tmp/spend-s2/`: header,
   tree, usage screen, home line; figures against `watch`'s. Unpair, stop everything by PID, delete the
   test transcripts' folder.

Who builds: steps 1–4 write code, so a `coder` builds them, one step at a time in one worktree; step 5 is
runs and checks and stays with me.

## Findings

### Step 1 (coder)

`aa2176c`: `SessionView.spend`, `AgentView.spend` (from `SessionInfo.spend` and `Agent.spend`), test
`spend_reaches_the_session_and_its_agents`, `withoutFigures` drops `spend`. Lint clean, 89 claude-app
tests pass (coder's run). Reviewed.

### The live setup (me, 20:32)

Temp hub `/tmp/spend-s2` (debug build of this branch, `0.0.0.0:47993`, address `192.168.1.94`, own
socket `mod.sock`, state `state/`, `config.toml`, `usage/` a copy of the daemon's `state.json` and a
read-only SQLite backup of `usage.db`; PID in `hub.pid`, log `hub.log`). `watch` paired
(`watch.log`; PIDs in `watch.pids`: subshell, `sleep`, watch). Session in tmux
(`/tmp/spend-s2/tmux-me.sock`, session `s2`) in `/tmp/spend-s2/root/proj`, `bin/claude-s2` (worktree's
`plugins/hub`, `hub@claude-stuff` off, a no-op `claude-notify` first on PATH). No temp hub from stage 1
was still running at 20:31 (its PID files' processes were gone; the only `claude-hub serve` was the
user's service).


### Step 2 (coder)

`3ebf758`: `evenPace(l, f, now)` in `usage.js` (reading's `NOW` on the screen, `Date.now()` on the home
line and in `week`), `.meter-pace` on every weekly bar of the usage screen and on the home line,
`Usage.week(hub_id)` (`{percent, pace, fable?}`), `Usage.onChange` re-rendering the transcript head and
the tree. `node --check`, lint, 89 claude-app tests (coder's run). Reviewed.

### First figures (20:33–20:34, `watch.log`)

Round 1, all haiku (lead, general-purpose, Explore listing two files): `spend 0% (own 0%)` for all
three, each under 0.001 %. Round 2, sonnet agents each reading a 60 KB file (`root/proj/board.rs`):
general-purpose `0.004% (own 0.002%)`, its Explore `0.002% (own 0.002%)`, session `0.004% (own 0%)`.

### Step 3 (coder)

`77f3041`: `Agents.fmtShare`, `Agents.plan(s)` (grey week, accent session part at its end with a 2 px
minimum, `.plan-pace` tick), `Agents.halves(s)` (Context and Plan, uppercase labels with the figure at
the right, `· F <share>` in `--m-fable`), the header's `.t-treebtn.spend` (halves, then the agents
line, `No agents` when none); without `spend` the old button. The lead card already uses `halves` (part
of step 4). Reviewed.

### Step 4 (coder) and the first phone look (20:37–20:40)

`56e3d34`: `share(a, folded)` on each agent row's `ag-sub` line (own; `own · total with agents` with
children; total only when folded; `· F` part), the context meter shrinks first. Reviewed.

On the Note20 (APK of `56e3d34`, paired to the temp hub by typing the payload; Samsung's keyboard put a
space after `?`, removed with ctrl+home, 18 right, forward-delete): home line (`shots/02-home.png`) and
usage screen (`shots/04-usage.png`) show the even-pace mark at about 27 % (5 d 3 h before the reset)
on the all-models and the Fable bar. **The session header's strip was empty** (`shots/03-header.png`):
`Spend.scoped` is skipped in JSON when empty, so `s.spend.total.scoped.find` threw in
`renderTranscriptHead`. Fixed in `db8f44e` (me): `fable(spend)` reads `scoped || []`. The WebView logged
nothing to logcat for the throw.
