# Brief: the terminal's commands from the app and the TUI (`commands` stages 1 and 2)

Role: worker. Branch: `worktree-commands` from `main`. Files it may touch: `plugins/hub/` (and its version),
`crates/claude-hub/src/` (protocol, state, the mod server), `crates/claude-app/` (ui and Rust),
`crates/claude-tui/src/`, `docs/code.md` (its lines for what you add), `briefs/commands.md`, log lines in
`plans/commands.md`. Another worker (`flakes`) works on test timing in the same crates: keep away from the
login path and the test hubs' timeouts, and tell the lead if you must touch them.

## Where it stands

**Done** (04:36): all five steps built, reviewed and run live, the app on the Note20 included ("The live run"). To use it
the hub, the hub plugin (0.17.0), the TUI and the app have to be deployed. The session's model and effort are switched
for that session alone, by the hub driving Claude Code's own picker with `s` ("use this session only"); no mod call does
it. So a switch needs the session in tmux, and a Claude Code update that redraws the picker can break it (it then ends
in a refusal, or waits with the picker open if the hub can't read it at all).

## What has to exist

Read `plans/commands.md`, then section 4 of `briefs/aihub-survey.md`, then `docs/code.md` for the map.

The user works only from the app and TUI and goes to tmux for what they don't support, such as `/model` and
`/goal`. Headless is the goal: everything needed works from the clients.

1. **The sort.** Every built-in slash command of the installed Claude Code (`nix/claude-code-patched.nix`
   gives the version) sorted, in this brief, into: runs as is; needs an argument (refuse it bare); needs a
   client screen; terminal-only (and why). Check by running them in a test session in `workflow-tmux -L
   <name>` with its own hub, not the user's. `/goal` is the user's example.
2. **Pass-throughs.** The plugin's allow list (`plugins/hub/hooks/register.ts:53`) grows to the first two
   groups; the clients show `unknown_command` in words.
3. **Model and effort.** A switch from a client: the "Switch model?" confirm answered (a hook if one exists,
   else as `exit.rs` answers dialogs), the session's model changed without writing the shared default in
   `claude-config/settings.json` (it is tracked in this repo; find how, or say it can't be done), the current
   model shown in the app and TUI and kept current after a switch in the terminal. A picker in both clients.
   Name the protocol pieces for any backend: `aihub` adds Codex and little-coder behind them.

Write your Steps before code; coders build them (`worker.md`). App changes are checked on the Note20
(`workflow-lock --need note20`). Plugin and hub changes need the user's deploy: say so in the report.

## Steps

Shared shapes. Names are backend-neutral: `aihub`'s adapters carry out the same action their own way.

- `Action::SetModel { model: Option<String>, effort: Option<String> }` (`{"type":"set_model"}`), at least one set, for
  this session only. Neither set, or a text over 200 bytes, is `bad_command`.
- `SessionInfo.effort: Option<String>` and `SessionInfo.controls: Option<Controls>`, `Controls { models: Vec<String>,
  efforts: Vec<String> }`: what a client may offer; absent when the session can't switch. Serde-default, skipped when
  absent, so older peers parse it.
- `Hello.set_model: bool` (default false), `Hello.effort: Option<String>`; `ModEvent::Model { model: Option<String>,
  effort: Option<String>, at_ms }` (`{"type":"model"}`): the main conversation's, sent on a change; a missing field
  leaves the old value.
- `protocol::model_label(id)`: `claude-opus-5-6` -> `Opus 5.6`, `claude-sonnet-5` -> `Sonnet 5`,
  `claude-haiku-4-5-20251001` -> `Haiku 4.5`, a trailing `[1m]` -> ` 1M`, anything else unchanged.
- Refusal reasons: `no_terminal` (no tmux pane), `unknown_model` (the picker has no such row), `no_effort` (the model
  takes no effort, or not that level), `not_switched` (the picker closed without the switch), `use_picker` (a typed
  `/model` or `/effort` that reached the mod), `needs_argument` (a bare command that opens a panel), and the existing
  `unknown_command`.

1. **Hub** (`crates/claude-hub/src/{protocol,state,watch}.rs`, `src/server/{mod,start,config,exit}.rs`, new
   `src/server/picker.rs`, `tests/serve.rs`).
   - The shapes above. `controls` is set at a hello with `set_model` and a `tmux_pane`, cleared at the session's end;
     its models come from `session_models` in the config, by default `claude-opus-5-6`, `claude-opus-5-5`,
     `claude-fable-5-2`, `claude-sonnet-5-6`, `claude-sonnet-5-5`, `claude-haiku-5-5`; efforts `low medium high xhigh
     max`. A `SetModel` for a session without a pane is refused `no_terminal`, and with a mod that lacks `set_model`,
     `unsupported`. Hub feature `set_model`.
   - `picker.rs`, spawned beside `exit::answer` when a poll hands out a `SetModel`; it shares `exit.rs`'s pane and
     socket lookup and its `Tmux`. While the command is `Delivered` or `Queued` it looks at the pane every 500 ms,
     only when the session's main turn isn't running (a queued switch can wait hours). Pure functions read a captured
     pane (tests on the panes under Findings): `picker(pane) -> Option<Picker { row: Row, effort: Option<String> }>`,
     the picker being the last `Select model` title with a footer line holding `Esc to cancel` or its wrapped
     `Esc to`; `Row` is `Model(label)`, `More { open }` or `Other`, from the line that starts with the cursor `❯`,
     its number and dot, the tick and the description dropped (two spaces or the tick end the label); effort is the
     first word, lowercased, before `effort` on the line with `to adjust`. `confirm(pane) -> Option<bool>`: under
     `Switch model?` or `Change effort level?`, whether the cursor is on the `Yes, switch to` line.
   - The run: with a model asked, press Down one row at a time (wait `REDRAW`, capture, read) until the cursor's label
     is `model_label(model)`; on a closed `More` row press Enter and go on; stop when the row the walk began on comes
     round again or after 60 presses, then refuse `unknown_model` and press Escape. With an effort asked, press Right
     or Left by the level's place until it reads as asked, at most 5 presses, else refuse `no_effort` and press Escape
     (no effort line: the same). Then `s`. If the confirm shows, Enter only with the cursor on Yes. **Never Enter on
     a model row: that saves the user's default for new sessions.** The refusal is recorded before Escape, since the
     mod reports `done` when the picker closes. Afterwards keep watching until the command settles; a picker that
     opens again (the user had one open) is driven again, at most 3 times.
   - When `s` (and the confirm) went through, the effort last read from the picker becomes `SessionInfo.effort`, with
     a `SessionUpdated`.
   - `claude-hub watch`: `model <session> <model|-> [<effort>]`, and its command line's wording.
   - Check: unit tests for the pane readers (wide, narrow, collapsed, expanded, no effort line, both confirms) and the
     state; a `serve.rs` test of the wire shape and the refusals; lint; `cargo nextest run -p claude-hub`.
   - Built 04:07 (c672832, 274871f; `workflow-land --check` passed), reviewed. Left as it is: an effort-only switch
     the user escapes in the terminal reads `done`, since the mod can't tell; the effort shown stays right.
   - **1b, a fix from the review** (`picker.rs`): a pane that redraws slower than `REDRAW` is read stale, so the walk
     can take the row it just left for the wanted one, and `s` then picks its neighbour. After Down, Left, Right or
     the More row's Enter, capture every 100 ms until the picker reads differently from before the key, for at most
     3 s; unchanged by then is `unknown_model` for Down and `no_effort` for Left or Right. Before `s`, wait `REDRAW`
     and capture once more: the row and the effort must still read as chosen, else drive again. Put the key and
     capture behind a small trait or closure so that a test can drive `choose` against a fake pane: rows found below
     and above the start, one under More, a late redraw, and no Enter on a model row in any of them.
   - 1b built (ac8e3f0), reviewed; the coder's `cargo nextest run -p claude-hub` passed 387 of 387.
2. **Mod** (`plugins/hub/hooks/register.ts`, `MOD_VERSION` 0.17.0).
   - Hello: `set_model: true`, `effort: S.effort`.
   - `classic.PostModelSwitch`: enqueue `{type:'model', model: e.to_model, effort: null, at_ms}`. `classic.Stop`:
     `e.effort?.level`, when it differs from `S.effort`, is kept and sent as a `model` event. At each main
     `turn.complete` compare `$.session.model()` with the last one sent and send a change.
   - Command `set_model`: `queued` if a main turn runs, then `await $.command.run({ command: 'model', args: '' })`,
     which opens the picker the hub drives and resolves when it closes. Then `done` if no model was asked or
     `$.session.model()` equals it (`[1m]` aside), else `refused` `not_switched`.
   - The allow list as sorted under Findings: `PHONE_BUILTINS` grows by the "as is" and "needs an argument" groups;
     `NEEDS_ARGUMENT` refuses a bare one with `needs_argument`; `model` and `effort` answer `use_picker`.
   - `/goal clear` (or `stop off reset none cancel`) while a main turn runs: start the run, then `abortTurn`, so the
     queued command runs at once. `$.command.run` waits for an idle session, which a goal in progress never reaches.
   - Constraints of the mod loader: event names are string literals, `$` is passed only to functions declared at the
     top of the file. Check: the live run in step 5.
   - Built (be1918e), reviewed by reading; not run until step 5. Added to the spec: the mod takes the effort as unknown
     after any switch until a turn ends, since each model has its own.
3. **App** (`crates/claude-app/src/{board,hubs,lib}.rs`, `ui/{transcript,agents,app}.js`, `ui/style.css`,
   `crates/claude-transcript/src/commands.rs`, `tests/`).
   - The session view gets `model_label`, `effort`, `controls` (models as `{ id, label }`). The transcript's header
     shows `Opus 5.6 · high`; with `controls` it is a button that opens a panel in the page's own style: the models,
     the efforts, the current ones marked, `This session only` under the title, and a Switch button that sends
     `set_model` with only what changed. It says what became of it as other commands do. While a turn runs the panel
     says the switch waits for it to end.
   - A composer text of `/model` or `/effort`, with or without arguments, opens the panel instead of being sent, when
     `controls` is there.
   - `REASONS` gets the new reasons and `unknown_command` in words: "this command only works in the terminal".
     Commands of kind `set_model` read `Switched` when done.
   - Check: Node tests and `cargo nextest run -p claude-app -p claude-transcript`.
4. **TUI** (`crates/claude-tui/src/`, its tests; `docs/code.md` lines for all four steps).
   - The side panel's run line shows the version (`Opus 5.6 · high`). A palette entry `Model and effort` and a free
     key, listed in the help, open a menu of models then efforts in the palette's style; the same `/model` and
     `/effort` interception in the prompt box; the same reasons and wording in `render.rs`.
   - Check: `cargo nextest run -p claude-tui`, lint.
5. **Live** (the worker): a temp hub of the debug build and a session in the sandbox described under Findings: the
   switch idle and mid-turn, effort alone, an unknown model, a user's Escape, a 60x18 pane, `/goal` and `/goal clear`;
   the scratch `settings.json` unchanged after each. The TUI in `workflow-tmux`, the app on the Note20. Then
   `workflow-land --check`.

Built by: a `coder`, steps 1 to 4 one at a time, since they are code to this spec. The worker does step 5, which is runs.

## Findings

Claude Code 2.1.337 (patched). 03:35 to 03:48, two haiku/sonnet sessions in `workflow-tmux -L cmds` with this
worktree's mod, a probe mod that calls `$.command.run`, and a temp hub on `127.0.0.1:47951`.

**The sandbox.** `/model` writes `~/.claude/settings.json`, which is this repo's tracked file, so the test sessions ran
under `bwrap --dev-bind / / --bind <scratch copy> /home/norpie/repos/claude/claude-config` (bubblewrap from the nix
store): writes land in the copy, and no credentials are copied. Scripts in `/tmp/commands-w` (`setup.sh`, `t.sh`,
`do.sh`, `sweep.sh`, `probe/`).

### Model and effort

- `/model x` and `$.config.set({ key: 'model', value })` both switch the session **and** write `model` to the user
  settings. `/effort x` writes `modelSettings.<model>.effortLevel`. The mod API has no session-only call:
  `$.session.model()` only reads. A `config.set` hook can only deny the whole switch.
- **The bare picker can.** `/model` with no argument has the key `s`, "use this session only", for the model and,
  with Left/Right, the effort. Tested for a model, for an effort alone (High on the current model) and for max:
  `Set model to Sonnet 5.6 for this session only with max effort`, and the scratch settings' `model` and
  `modelSettings` stayed as they were.
- The mod can open it: `$.command.run({ command: 'model' })` opens the picker, waits for the running turn, and
  resolves `{}` when it closes, on a switch and on Escape alike.
- "Switch model?" shows after `s` or `/model x` when the prompt cache is warm, cursor on "Yes, switch to ...". No hook
  a mod can add skips it (a mod's `classic.PreModelSwitch` can deny or ask; its `allow` is dropped), so the hub answers it.
  `$.config.set` skips the confirm but saves the default.
- Reading the current one: `classic.PostModelSwitch` fires at once with `to_model`, for typed switches and picks;
  `$.session.model()` is then right. `turn.step` carries `model` and `effort` of each request, but hooking it puts the
  mod in the response stream, so effort is read from `classic.Stop`'s `effort.level` at each turn's end. An `/effort`
  typed in the terminal therefore shows after the next turn.
- The picker's rows (150 columns; at 60x18 the list scrolls and the footer and descriptions wrap):

```
  Select model
  Your pick is the default for new sessions. For other models, use --model.

    1.  Default (recommended)  Opus 5.5 · Best for everyday, complex tasks
    2.  Opus 5.5               For complex work and everyday tasks
    3.  Opus 5.6               For complex work and everyday tasks
    4.  Fable 5.2              For your toughest challenges
  ❯ 5.  Sonnet 5.5 ✔           Most efficient for simpler tasks
    6.  Sonnet 5.6             Most efficient for simpler tasks
    7.  Haiku 5.5              Fastest for quick answers
    ▸   More models

  ◐ Medium effort (default) ←/→ to adjust

  ↑/↓ to navigate · s to use this session only · Enter to save · Esc to cancel
```

  "More models" (Enter opens it, `▾`) adds 8 to 15: Fable 5.1, Haiku 4.5, Sonnet 5, Opus 5, Fable 5, Opus 4.8, 4.7,
  4.6. On that row the effort line is gone and the footer reads `Enter to collapse · Esc to cancel`. Effort lines:
  `○ Low effort`, `◐ Medium effort`, `● High effort`, `◉ xHigh effort`, `◈ Max effort` (with a warning under it).
  At 60x18:

```
  Select model
  Your pick is the default for new sessions. For other
  models, use --model.
    ↑ 4 more
    5.  Sonnet 5.5             Most efficient for simpler
                               tasks
  ❯ 6.  Sonnet 5.6 ✔           Most efficient for simpler
                               tasks
    ↓ 2 more


  ○ Low effort ←/→ to adjust

  s to use this session only · Enter to save · Esc to
  cancel
```

  The confirm:

```
  Switch model?
  Your next response will be slower and use more tokens

  This conversation is cached for the current model. Switching to Sonnet 5.5 means the full history gets re-read.

  ❯ 1. Yes, switch to Sonnet 5.5
    2. No, go back

  Enter to confirm · Esc to cancel
```

### The sort

"Run" means through `$.command.run` in the test session; "read" means from the command's type and description in the
binary, not run, because it signs in or out, spends money, posts something or starts cloud work.

- **Runs as is**: `clear compact context init code-review security-review recap rename` (already allowed), and `color`,
  `list-agents`, `output-style`, `reload-plugins`, `reload-skills` (run), `insights`, `statusline`, `team-onboarding`
  (prompts for the model; read). Skills that are built in (`doctor`, `simplify`, `batch`, `debug`, `loop`, `verify`,
  `claude-api` and so on) already pass by name when the session has them on.
- **Needs an argument**: `goal` (bare opens a panel; `<condition>` sets it and starts a turn; `clear` clears it),
  `subtask` (bare prints its usage), `export` (bare asks where; `<file>` writes into the session's folder), `config`
  (bare opens the panel; `key=value` sets it, for all sessions). All run.
- **Needs a client screen**: `model`, `effort` (this brief); `usage`, `tasks`, `resume` (the clients have their own);
  `rewind`, `btw` (its answer shows only in a panel), `plan` (its approval dialog can't be answered from a client),
  `mcp`, `permissions`, `memory`, `skills`, `skill-doctor`, `plugin`, `hooks`, `status`, `advisor`, `autocompact`
  (`<tokens>` runs, but saves as the default), `add-dir` (asks for trust), `fast`, `sandbox`, `release-notes`,
  `privacy-settings` (all run), `cd` (run on the current folder only; a new one may ask for trust).
- **Terminal-only**: about the terminal itself: `theme tui focus ide help` (run), `scroll-speed keybindings
  terminal-setup voice copy diff` (read); it leaves or splits the session: `exit` (the clients have End), `branch` (run:
  the hub keeps the old session as live in the same pane), `fork background desktop teleport`; accounts, money and
  setup: `login logout upgrade usage-credits extra-usage limit-reset low-priority passes rate-limit-options
  pro-trial-expired access setup-bedrock setup-vertex install-github-app install-slack-app web-setup
  remote-env remote-control mobile chrome design* import send-to-project autofix-pr ultrareview bug feedback powerup
  heapdump agents` (read, but for `remote-env` and `mobile`, run).

### `/goal`

- `/goal <condition>` works from the mod. A goal not yet met keeps starting turns, so the session never goes idle and
  a `/goal clear` through `$.command.run` waits for ever; typed in the terminal it runs at once. A hub abort ends the
  turn and lets the next queued command run, hence step 2's order.
- Escape in the terminal empties the queue: a waiting `$.command.run` then throws "the command was removed from the
  queue before it ran", and later ones throw "the session was stopped and nobody has sent input since" until a prompt
  is typed. Both reach the client as the refusal's reason.

### The live run (04:13 to 04:36)

The sandbox above with the debug hub of this branch, sonnet and haiku, commands sent by `claude-hub watch`. The scratch
`settings.json` had the same checksum after every run.

- **Works**: a model, a model with an effort, an effort alone; rows above the start (the list wraps) and under "More
  models"; a switch asked mid-turn (queued, made when the turn ended); the "Switch model?" confirm, answered; a model the
  picker lacks (`unknown_model`, the picker closed); the user's Escape (`not_switched`); panes of 60x18 and 80x12.
  About 1 to 3 s from the command to `done`.
- `/goal <condition>` starts its turn; `/goal clear` in the middle of one stops the turn and clears it at once. Bare `/goal`
  is `needs_argument`, `/model` and `/effort high` are `use_picker`, `/theme` is `unknown_command`.
- **Three faults found and fixed**: the picker's run resolves before `$.session.model()` changes, so every real switch read
  `not_switched` (the mod now waits up to 3 s); after a `/model` typed in the terminal the hub kept the old model's effort
  (now unknown until the next turn ends); in a low pane the picker's first row pushes the footer off, the hub no longer saw
  the picker and left it open, blocking the session (now known by the `▔` rule above the title too, and the hub closes the
  picker after three failed drives).
- **The app** (Note20, `R5CN807MWEY`, by `adb reverse` to the temp hub): the header's button, the panel, a model with an
  effort, back closing the panel, `/model` in the composer opening it, the line about a running turn, `/theme` answered
  "this command only works in the terminal". Two faults fixed: the button's text was cut off, and an effort picked along
  with a new model was dropped when it equalled the old model's. Settings only read: `screen_off_timeout` 600000,
  `zen_mode` 1. The hub was removed in the app and the `adb reverse` taken away; the phone keeps this branch's APK.
- **The TUI**: the run line, `m` with its two steps, a switch, the line about a running turn, Esc.
- A switch made in the terminal (`s` in the picker) showed in both clients, without an effort until the next turn.

### Left open

- `/model` and `/effort` aren't in the clients' `/` menus, though typing them opens the picker.
- An `/effort` typed in the terminal shows only after the next turn. An effort-only switch the user escapes in the
  terminal reads `done`; the effort shown stays right.
- After `/branch` in the terminal the hub keeps the old session as live in the same pane (seen in the sort, not new).
- Step 1's first `workflow-land --check` (04:00) failed on `claude-notify::origin
  outside_any_repo_it_is_the_directory_itself`, and a rerun on that, two `claude-usage::jsonl` project tests and
  `claude-tui::usage the_screen_shows_the_pace_card...`; the same commit passed at 04:07. The paths suggest `/tmp` was
  taken for a git repo for a while. Not looked into.
