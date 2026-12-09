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

## Findings
