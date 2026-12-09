# Brief: `polish` items 26 and 27: finished agents off the board, elsewhere on the app's usage chart

Role: worker. Branch: `worktree-polish-board-usage` from `main`. Files it may touch: `crates/claude-app/`
(not `gen/`), this brief. Item 28 (tablet layouts) goes to another worker after this lands, so keep the
change to what these two items need. Not `docs/code.md`, `STATUS.md`, `plans/` or other briefs: list what
`docs/code.md` should gain in Findings and the lead adds it.

## The symptom

From `plans/polish.md`; decision 2 holds (states by look, no hint prose).

26. **Finished agents off the board.** A session's card on the home screen still lists agents long done: the
    user's screenshot shows an idle session `ky-bi` with `worker … done` and under it `coder … done`. An agent
    that is done, with all its own agents done, leaves the card. The agent tree screen keeps it (item 22 folds
    it there). Decide what a card shows when every agent is done (nothing, most likely) and whether a card with
    a running agent still shows its finished siblings; say why in Findings. The card's list is drawn in
    `ui/app.js` (around `class: \`agent ${a.running ? …`); check whether `src/board.rs` shapes it first.
27. **Elsewhere on the app's usage chart.** The desktop window (`crates/claude-usage-app/ui/app.js`, landed
    in `briefs/done/desktop-elsewhere-band.md`) draws usage the models don't account for as a hatched grey
    band on top of the model stack, with a legend total, a segment in the hourly strip and rows in the hover
    readout. The app's `ui/usage.js` is a copy of that drawing fitted to a phone and lacks it. The hub
    passes the daemon's view JSON through unchanged (`claude_hub::protocol::UsageInfo::view`), and
    `claude_usage::view::View` now carries `elsewhere`, so a hub built from `main` already sends it. Port
    the band to the app, keeping the phone's own behaviour (the readout follows a finger and stays). An older
    hub's view without `elsewhere` must still draw as today.

## The evidence

`docs/code.md` (the app and claude-usage sections), `briefs/done/desktop-elsewhere-band.md` (how the band is
built and checked, and its screenshots), `briefs/done/polish-app.md` (item 22, the tree's folding),
`crates/claude-usage/src/view.rs` (`elsewhere`).

## Testing

- **Temp hubs only**: own socket, port and state dir, with a usage dir holding a copy of the daemon's state
  (never the live db or `state.json` themselves: copy them to `/tmp` first). Test sessions with the user's
  mod switched off (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the
  user's `claude-hub` service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or live sessions.
- **The test phone** is the Note20, on adb over Wi-Fi as `192.168.1.19:5555` (model SM-N986B; check
  `getprop ro.product.model` if the address changes). `ANDROID_SERIAL` on every adb command,
  `claude-app-install` included. Never the S24 (SM-S928B). Take `flock /tmp/note20.lock` for one check and
  give it back between checks. Pair it only with your temp hubs and unpair at the end. Screenshots with
  `adb exec-out screencap -p` into `/tmp/polish-board-usage/`; copy the ones that show each item into
  `briefs/polish-board-usage/` for the lead.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

On the Note20 against a temp hub: a session whose agents are all done shows no agent rows on its card, one
with a running agent shows it, and the tree screen still lists the finished ones; the usage screen shows the
elsewhere band, its legend total and readout rows, matching the desktop's look. Tests where the app has them.
Lint and all tests pass. Findings: the choices for 26, screenshot paths, lines for `docs/code.md`, what is
left open.

## Steps

Written 13:15. What the code does now: `board.rs` shapes the card's list (`Session::view` calls
`agent_tree(Some(FINISHED_SHOWN))`: every running agent plus the three latest-ended finished ones, the rest
counted in `finished_hidden`, which `app.js` `agentList` draws as "N earlier finished"); `tree` holds every
agent for the tree screen. The app's `ui/usage.js` chart has no elsewhere series; the hub's view already
carries `history.elsewhere` (the live `state.json` has 101 rises).

1. **26: the card keeps running agents only.** `crates/claude-app/src/board.rs`, `ui/app.js`,
   `tests/hubs.rs`. The card's list is the running agents and, to nest them, their finished ancestors; an
   agent that is done with all its agents done is not on it. `FINISHED_SHOWN` and `finished_hidden` go, and
   with them the "N earlier finished" line. `tree` unchanged. Check: board unit tests rewritten for the rule
   (all done gives an empty list with the tree full; a running child keeps its finished parent; finished
   siblings and finished children of a running agent are dropped); `tests/hubs.rs` reads the finished agent
   from `tree`; lint and the workspace tests.
2. **27: the elsewhere band in the app.** `crates/claude-app/ui/usage.js`, `ui/style.css`. Ported from
   `crates/claude-usage-app/ui/app.js`: `windowData`'s `else` row (from `H.elsewhere ?? []`, kept when its
   window total is >= 0.05), the y-max counting it, the band on top of the stack (10% tint, 45-degree hatch,
   dashed edge), its legend entry and total, a strip segment, readout rows "Elsewhere" (above the models) and
   "With elsewhere" (after "Claude Code here"); `--elsewhere` in both palettes as on the desktop. The
   finger-following readout untouched. Check: the page's JS parses (`node --check`), and step 3.
3. **On the Note20** (runs). A temp hub (own socket, port, state dir, `usage_dir` a copy of the daemon's
   state in `/tmp/polish-board-usage/usage/`), sessions and agents posted to its mod socket as
   `tests/hubs.rs` does (no Claude Code session needed, so no project folders), APK from this branch through
   `adb reverse`. Screenshots: a card with all agents done (no rows), one with a running agent, the tree screen
   with the finished ones, the usage screen with the band, legend and readout; one against a view without
   `elsewhere` is covered by the `?? []` path (an older hub) and checked by editing nothing else.
4. **Wrap-up**: Findings (choices for 26, screenshots copied to `briefs/polish-board-usage/`, lines for
   `docs/code.md`, what is open), lint and tests.

Who builds: I do. Two steps write code, each a few dozen lines; the rest is runs on the phone.

## Findings

- 13:19 Steps 1 (`f62f8c4`) and 2 (`60f5952`) done; claude-app tests 73/73, lint clean.
- Run setup: temp hub `pbu-hub` (this branch's `claude-hub`, `/tmp/polish-board-usage/hub/`, socket
  `hub/mod.sock`, `127.0.0.1:47986`, PID in `hub/hub.pid`), `usage_dir` a copy of the daemon's state in
  `/tmp/polish-board-usage/usage/` (`usage.db` through SQLite's backup API from the live file opened
  read-only). Two made-up sessions posted to the mod socket by `/tmp/polish-board-usage/scripts/mod.py`
  (`setup`; `keep` re-sends their hellos every 15 s, PID in `keep.pid`): `pbu-done` (worker and its coder,
  both done) and `pbu-run` (a done Explore; a running worker with a running coder, the coder's done
  Explore, and the worker's done chore). No Claude Code session, so no project folders to clean up.
- 13:25 Note20 setting changed for a light-mode shot: `cmd uimode night` was `yes`; set back to `yes` after.

### On the Note20 (13:22 to 13:25)

APK from `60f5952` (built 13:22), Note20 over Wi-Fi, `pbu-hub` through `adb reverse tcp:47986`, paired by
typing the payload (the part after `?` typed first, then Home and `claude-hub://pair?`, which avoids the
keyboard's space after `?`). Another worker's hub `ptbox` was paired on the phone throughout and left alone.
Screenshots in `briefs/polish-board-usage/`:

- 26: `26-board.png`: `alpha` (pbu-hub, worker and coder done) has no agent rows; `beta` (pbu-hub) shows
  only `worker` running with `coder` running under it: the done Explore beside them, the coder's done Explore
  and the worker's done chore are gone. `26-tree.png`: the tree screen of `beta` still has the chore and the
  Explore under the running coder, and the done top-level Explore folded under `1 done`.
- 27: `27-usage-dark.png`: the hatched grey band on top of the stack, `Elsewhere 7.9%` in the legend after
  the models; models 57.5 + 10.7 + 4.6 + 7.9 = 80.7 against 80 measured. `27-readout-dark.png` and
  `27-readout-light.png`: a tap at Tue 04:00 shows Elsewhere 5.5% above the models, "Claude Code here" 53.3%,
  "With elsewhere" 58.7%, Measured 58%; the readout stays after the finger lifts. `27-earlier-dark.png`:
  26 Nov – 2 Dec with its band (7.6%). `27-no-elsewhere-dark.png`: with `elsewhere` removed from the copied
  `state.json` (the hub resends on the change), the chart draws as before the change: no band, no legend
  entry. A view JSON without the field at all (an older hub) takes the same path through `H.elsewhere ?? []`.
- Unpaired `pbu-hub` in the app afterwards, `adb reverse` for 47986 removed, hub and `keep` loop stopped by
  PID. Night mode back to `yes`.

### Decisions for 26

- **All agents done: no rows.** The card says what the session is doing now; a done agent is history, and
  the tree screen (one tap from the transcript header, "N agents") keeps it with its figures. The "N earlier
  finished" line went too: with no finished agents on the card there is nothing to count, and decision 2
  rules out hint prose.
- **A running agent's finished siblings and children don't show.** The rule is per agent: on the card while
  it or one of its agents runs. So a finished agent stays only as the parent a running one hangs under
  (worker done, its coder still running), since dropping it would lift the coder to the top and lose who
  started it. The same rule applies at every depth, which is what the brief's "an agent that is done, with
  all its own agents done, leaves the card" says.
- Shaped in `src/board.rs` (`Session::agent_tree(running_only)`), not in `app.js`, so `SessionView.agents`
  means the same to every reader and the tests cover it. `SessionView.finished_hidden` and
  `FINISHED_SHOWN` are gone; `app.js` `agentList` lost its `hidden` argument and `.a-more` its CSS.

### For `docs/code.md` (the lead adds these)

- `src/board.rs`: replace "agent tree, finished agents folded" with "`SessionView.agents` the card's list:
  running agents under their finished ancestors (`agent_tree(true)`); `SessionView.tree` every agent".
- `ui/usage.js`: after "the desktop window's hero, chart, pace and projects copied from
  `crates/claude-usage-app/ui/app.js`", add "with the elsewhere band (`windowData`'s `else`, from
  `history.elsewhere`; none when the hub sends none), its legend total, strip segment and readout rows".

### Tests (13:28, at `60f5952`)

Lint clean. `cargo nextest run --workspace`: 1134 passed, 0 skipped. `node --test
crates/claude-app/tests/agents.test.mjs`: 3 passed.

### Open

- The light `--elsewhere` (#A29D90) sits close to `--m-other` (#8F8C83) in the strip, as on the desktop
  (`briefs/done/desktop-elsewhere-band.md`); copied unchanged so the two stay alike.
- The desktop's legend entry has a hover title explaining elsewhere; the phone has no hover and, under
  decision 2, no hint prose, so it has none.
