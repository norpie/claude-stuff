# Brief: move the tuidom pin to its fixes and replace the TUI's stopgaps with them

Role: worker. Branch: `worktree-tui-tuidom-pin` from `main`. Files it may touch: `Cargo.toml` (the three
tuidom pins), `Cargo.lock`, `flake.nix`/`nix/` only if the pin's hash needs it, `crates/claude-tui/`,
`docs/code.md` (the claude-tui part), this brief. Don't edit `~/repos/tuidom`: its own session works there.
Read its `.plans/ISSUES.md` and `docs/` for how each fix is meant to be used. A new gap found there goes
in this brief for the lead, not into tuidom.

## The symptom

`Cargo.toml` pins tuidom, tuidom-components and tuidom-ui at `2c0c79d`. tuidom's `main` (`9b5058a`, pushed)
is 94 commits on, and every issue the TUI filed (`~/repos/tuidom/.plans/ISSUES.md`) is fixed or documented.
The TUI still carries a stopgap for each (`plans/tui.md` Left open). What has to exist: the pin at
`9b5058a` (or tuidom's `origin/main` when you start, if newer) and each stopgap below replaced by the fix,
with the stopgap's code deleted.

| tuidom fix (ISSUES.md) | The TUI's stopgap today |
| --- | --- |
| `TreeNode::mark` (spans or spinner) | session list and agents are `List`s drawing their own marks (`side_ui.rs`, `agents_ui.rs`); move them to `Tree` if it fits |
| `SuggestionKeys`, `highlight`, `Hints::Descriptions`, width cut | the `/` menu lost Tab and Ctrl-n/p, pads and cuts its own descriptions (`slash_menu.rs`) |
| `FilePicker` `selected`, `FileEntry::detail`/`new`, `refresh`, `keep_root`; `loading…` fix | `N` and `s` act on the root; no detail; no refresh (`start_ui.rs`, `projects_ui.rs`) |
| `Column::grow()` | the board's name column fixed at 30 |
| `.key(\|i\| id)` on a virtual list | the transcript is a keyed `each` that builds every item on open (`transcript_pane.rs`) |
| `scroll_anchor: true` | `Session::keep_place` holds the view when history pages in |
| `StatusBar` `left_min` and `KeyHint` priority | `footer.rs` drops hints by rank itself |
| `TextArea` `bar: BarShown::Always` | the prompt's bar styled on through its `style` prop (`prompt_ui.rs`) |
| `Table` `cell_spans` | the git graph is one colour (`git_ui.rs`) |
| `on_reach_end` with `end_within` | the git log pages in when the selection nears the end |
| `derived` with `T: PartialEq`, equal recomputes stop | `memo::settled` holds each screen's value (`memo.rs`) |
| keyed `each` with a duplicate key: documented | check no list of ours can repeat a key |
| guide: a transcript with selectable items | check the transcript follows it |

Also from stage 7 (`plans/tui.md` log, 12-08), if the new pieces make it easy: `agents working` wraps in the
30-cell sidebar; `agents_ui` marks a main with an idle turn and live agents with the warning dot the list
uses for "waiting on you".

## The evidence

- `plans/tui.md` (Left open, decisions 8 and 10), `docs/code.md`'s claude-tui section, `briefs/done/tui-s5*`,
  `tui-s6*` for where each stopgap went in.
- tuidom's API changes may break the build at the new pin (`FileEntry` is `#[non_exhaustive]`, `TreeNode`
  is no longer `Eq`, `derived` needs `PartialEq`); fix those first.

## What was ruled out, and how

Nothing tried yet.

## What a good answer looks like

The pin moved; each row above done (stopgap deleted, the fix used) or written up here with why not; the
TUI's tests pass and new ones cover what changed in behaviour (Tab in the `/` menu, `N` on a selected
folder, the board's name growing, the git graph's colours, paging at the end). A live run against temp
hubs in a private tmux server with captures in the brief, as stage 7 did: never the user's hubs or sessions.
`nix build .#claude-tui` passes. Lint and the workspace tests pass.

## Steps

<The worker's spec, before any code.>

## Findings
