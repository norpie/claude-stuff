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

## Findings
