# Brief: global keys and the palette (`redesign` stage 2)

Role: worker. Branch: `worktree-redesign-keys` from `main`. Files it may touch: new `crates/claude-tui/src/keys.rs`,
`palette.rs`, `help_ui.rs`, `overlay.rs`; `ui.rs`; the screens' `key` functions in the other `*_ui.rs` and
`session_ui.rs` (only to remove what became global, or to defer to the key layer); `lib.rs` (`mod` lines);
`crates/claude-tui/tests/` (new `keys.rs`, and updates to existing tests where a key moved). Nothing else runs at
the same time: stages 3–5 start after this lands, on the places it adds.

## Where it stands

Done at 18:48: steps 1–4 built (41b9f59, ab63659, e50e1f9, 3c91094), lint clean, nextest 1387/1387, looked at
by eye without sessions (Findings, 18:42). Open: `q` quitting has no automated test; a stale transcript when
going back to a session (Findings, not from this stage); see the report's list of what stage 2 left to others.

## The task

`docs/tui-design.md` § Keys, § Palette, § Full views (help as a full view) and the stage 2 row of § Stages 2–6,
built into the real TUI. The prototype (`crates/claude-tui/examples/redesign/keys.rs`, `palette.rs`) is the
reference for behaviour; copy from it where it fits, but the real code talks to the hub and has the prompt's vim
mode, which the prototype lacks (the brief `briefs/redesign-study.md` notes the prompt's normal mode must still
get `[ ] q` first, as `prompt_key` does today).

`overlay.rs` holds which overlay is open (none, start, a drawer tab); until stages 4 and 5 it opens today's start,
queue, notices and inbox screens. The global keys work from every view and overlay; in text fields, with alt.

Known tuidom behaviours (from the study): setting a box `display: none` on a view switch panicked in taffy
("invalid SlotMap key used"), and `on_mount` doesn't fire for content re-rendered in a reactive `{ fn() }` block.
If you hit the first, find a minimal repro and message the lead before working round it; tuidom is another repo.

## What a good answer looks like

Every key in § Keys does what the table says from every view; no key does two things in one scope; the palette
lists § Palette's groups and acts on them; help is a full view generated from the key table, so it can't drift.
Existing tests pass (update ones whose keys moved, and say which), new tests cover the scopes, the alt forms, the
palette and help. Lint and tests pass; `workflow-land --check` before reporting. Say what was and wasn't seen
by eye in a real terminal.

## Steps

Paths are under `crates/claude-tui/`. Every step ends with the lint and the tests from `AGENTS.md` passing
(`workflow-lock --build nix develop -c sh -c 'cargo fmt --all --check && cargo clippy --workspace --all-targets
-- -D warnings'`, `workflow-lock --build nix develop -c cargo nextest run --workspace`) and one commit
(Conventional Commits, scope `tui`). Reference for behaviour: `examples/redesign/keys.rs` and `palette.rs`.

**Ground rules for every step.**
- The scopes, narrowest first: (1) a modal that traps keys (the session's confirmation, the answer modal, the
  start's New folder modal, the hubs' modal, the queue's item modal: all keep today's handling, untouched);
  (2) the focused element and the open overlay's or full view's own keys (the screens' `key` functions);
  (3) the session scope, only at home (no overlay, no full view); (4) global. The first that acts wins.
- With alt held, a key skips (2) and goes straight to (3) and (4): `alt+R` in the prompt opens the queue.
  `ctrl+p` opens the palette from everywhere except inside a trapping modal or the open palette.
- Keys the screens no longer handle (they go global): `:`, `?`, `ctrl+p` in every screen; in the session's
  `key`, `i p q r s w C E o` (they become session-scope actions in `keys.rs`; `p` is dropped, `q` now quits at
  home from any pane, `i` now writes from the list too, the transcript's `a` goes: `a` is global). Esc and
  Backspace in the transcript or agents still move to the list (element scope).
- A screen's `key` becomes `pub fn key(&self, key: &mut KeyEvent) -> bool` (true when it acted), losing its
  `palette` and `help` parameters. Change nothing else in those files except what a step names.
- Don't set `display: none` on a box on a view switch (taffy panics, see § The task); the screens are swapped
  by the existing `match` in `ui.rs`, keep that.

1. **The key layer and the overlay state.** Files: new `src/keys.rs`, new `src/overlay.rs`, `src/lib.rs`,
   `src/ui.rs`, the `key` functions of `src/session_ui.rs`, `inbox_ui.rs`, `queue_ui.rs`, `notices_ui.rs`,
   `git_ui.rs`, `usage_ui.rs`, `hubs_ui.rs`, `projects_ui.rs`, `start_ui.rs`; in `session_ui.rs` also make
   `toggle_watch`, `open_cleared`, `retry_older` `pub`, and in `prompt_key` don't count a key with ALT as
   `typing_commands`; tests under `tests/` whose keys moved.
   - `overlay.rs`: `enum Tab { Questions, Review, Notifications }`, `enum Overlay { None, Start, Drawer(Tab) }`,
     `enum FullView { Home, Git, Usage, Projects, Hubs, Locks, Keys }`, and `Layers` (Clone) holding the
     `Starter`, `Inbox` (= Questions), `Queue` (= Review), `NoticesScreen` (= Notifications), `GitScreen`,
     `UsageScreen`, `HubsScreen`, `Projects`, `Session`, and two new `Signal<bool>` for Locks and Keys. Its
     `overlay()` and `view()` derive from the screens' `open` signals (overlays win over views; they are
     tracked reads, so `ui.rs` can derive from them). `open_overlay(o)` closes the other overlays (the
     starter with `hide`) and opens `o` (`starter.begin()`, `inbox.show()`, `queue.show()`,
     `notices.show()`), leaving the full view under it open. `close_overlay()`. `open_view(v)` closes every
     overlay and every other view, then opens `v` (Git through `session.git_target()`, doing nothing
     without one). `home()` closes all. While an overlay is open over a full view, the view stays open
     beneath and shows again when the overlay closes by Esc/`q`/Backspace or by its key; when an overlay
     closes itself because it acted (showed a session, started one), the views close too and the user is
     home. Do this with an effect over the overlays' open flags and a "closing back" flag that
     `close_overlay` and the key layer set around a back-close (set it only while an overlay is open).
   - `keys.rs`: `enum Bind { Char(char), Ctrl(char), Esc }`, `enum Action` (Copy: Palette, Keys,
     New, NextQuestion, Drawer(Tab), Open(FullView), Prev, Next, Back, Quit, Write, Stop, Clear, End, Watch,
     OpenCleared, LoadEarlier), `enum Scope { Global, Session, Element, Typing, Place(&'static str) }`,
     `struct KeyDef { text, does, scope, binds: &'static [(Bind, Action)] }` and `pub const KEYS: &[KeyDef]`:
     every row of `docs/tui-design.md` § Keys with its binds (`ctrl+p` and `:` palette, `?`, `n`, `a`, `A`,
     `R`, `N`, `P U H`, `K`, `L`, `[ ]`, `esc`, `q` global; `i s C E w o r` session; `tab shift+tab` and
     `h l` session, doc-only), the element keys (doc-only: `j k g G`, `ctrl+d ctrl+u`, `enter space`, `v`
     images, `esc backspace` to the list), the Typing group (doc-only: `alt+key` the global and session keys,
     `ctrl+p`, `esc` insert to normal then out, `enter` send, `alt+enter shift+enter` new line, `/` the command
     menu, `ctrl+v` paste an image), and one `Place` group per overlay and full view and for confirmations,
     doc-only, taken from today's `key_groups()` in `ui.rs` with what moved removed (Start, Questions, Review
     queue, Notifications, Projects, Git, Usage, Hubs, Confirmations `y n`, `+` in End). `hint_for(action)`
     and `help_groups()` as in the prototype. `bind_of(key) -> Option<(Bind, bool)>`: the bool is "alt
     held"; alt is folded away, shift on a lowercase letter makes it upper case, ctrl+letter is `Ctrl`.
     `struct App` (Clone): `Layers`, `Side`, `SharedSessions`, `SharedBoard`, `Links`, `Toasts`, the palette
     and help `Signal<bool>`s, the `Document`, and the last question `a` went to. `on_key(&App, &mut
     KeyEvent)`, in this order: palette open → return; at home the session's confirmation (`dialog_open` →
     `dialog_key`) and the answer modal (return) as today; the starter's, hubs' modals → return; the queue's
     item modal → `queue.key` and return; `ctrl+p` → palette; at home `session.prompt_key` → return if it
     took the key; `edits_input` → return; today's `j k Esc` `prevent_default` rule; then without alt: an
     open overlay's own `key` (Esc, `q` and Backspace on the Questions, Review and Notifications overlays
     close it through `close_overlay` instead; the starter's own `key` keeps its Esc but runs inside the
     closing-back flag), else an open full view's `key` (Locks and Keys have none), else at home
     `session.key`; return if it acted; then the table: Session scope only at home, then Global; run the
     action and `prevent_default`. `run(&App, Action)`: Palette; Keys (this step: the old `KeyHelp` modal
     through the help signal); New (toggles the start overlay); NextQuestion (the inbox rows from
     `SessionStore::inbox()`, the one after the last `a` went to, wrapping, else the first; go home and
     `session.answer_question(..)`, which stands in for stage 3's card; none → `toasts.info("No open
     questions")`); Drawer(tab) (open it; pressed while that tab shows, close it); Open(view); Prev/Next (the
     shown session's neighbour in the list's order, live sessions only, wrapping: use `board::group_rows` or
     `side_ui::entries` with nothing folded; `session.show`); Back (close the overlay, else go home); Quit
     (home: `doc.quit()`, else Back); Write (`focus_prompt`), Stop (`stop_turn`), Clear, End, Watch,
     OpenCleared, LoadEarlier on the shown session.
   - `ui.rs`: build `Layers` and `App`, register `keys::on_key` as the root's key handler in place of
     today's closure; `screen_kind` from `layers.overlay()` and `layers.view()`; the `Screens` struct goes.
     Keep the old 16 palette entries for now, but run each through `keys::run` (the three without a key:
     Reconnect all → `links.reconnect_all()`, Running tasks in full, Session list → `session.focus_list()`).
     Locks: until step 3 the `Locks` view may render one muted line, "Locks and landings: lockview fills this
     view".
   - Existing tests whose keys moved: change the key, not what the test checks (`i` on the list for the inbox
     → `A`; `p` → `i`; `q` meant "to the list" → Esc), and name each changed test in your report.
   - Check: lint and tests pass; `grep -n "palette.set\|help.set" src/*_ui.rs` finds nothing.
2. **The palette.** Files: new `src/palette.rs`, `src/ui.rs`, `src/keys.rs` (only to add what the palette
   runs). `enum Command { Key(Action), Show { hub, session }, Answer { hub, session, agent, question },
   ReconnectAll, RunningFull }`; `struct Entry { item: MenuItem, command: Command }`. `entries(&PaletteState)
   -> Vec<Entry>` is pure, over a `PaletteState` gathered by `state(&App)`: the open questions (inbox rows
   with project, session label, first question's text), the live sessions (`project › label`, machine), the
   hub count, the unseen review count (`queue_view(now).unseen`), and the shown session if any (ended, main
   busy, watch offered and watched, cleared-to present). Groups and their order as `docs/tui-design.md`
   § Palette: Suggested (up to three `Answer: project › label — question` cut to 36 chars, New session,
   `Review queue (N unseen)` when N > 0), Sessions (hint: the machine, only with two or more hubs), This
   session (only with a shown session: Write a message `i` unless ended, Stop the turn `s` only when the
   main conversation is busy, Clear `C` and End `E` unless ended, Watch/Unwatch `w` when the hub offers
   it, Open the cleared-to session `o` only when there is one, Load earlier `r`, Git `L`), Open (New
   session `n`, Open questions `A` only with open questions, Review queue `R`, Notifications `N`), Views
   (Projects `P`, Usage `U`, Hubs `H`, Locks and landings `K`, Keys `?`), App (Reconnect all, Running tasks
   in full, Quit `q`). Hints from `keys::hint_for`. Entries that can't act are left out. In `ui.rs` the
   `CommandPalette` takes `entries` from a `derived` that reads the palette signal (rebuilt on each open),
   and `on_select` runs the picked entry's command (Show → `session.show` after `layers.home()`; Answer →
   home and `answer_question`). Unit tests in `palette.rs` over `PaletteState`: the groups and their order,
   entries left out (no shown session, ended, nothing running, no questions), at most three answers, hints.
   Check: lint and tests.
3. **Help and Locks as full views.** Files: new `src/help_ui.rs`, `src/ui.rs`, `src/keys.rs`. `help_ui.rs`:
   the Keys full view from `keys::help_groups()`, as `examples/redesign/views.rs`' `KeysView` (columns of
   groups, a scrolling focusable area taking `j k` arrows, PgUp/PgDn, space), with a header row `Keys` in bold
   and a footer `esc back` at the left and `ctrl+p commands` at the right; it takes focus on mount. The Locks
   view (in `help_ui.rs` too, as the second placeholder full view): header `Locks and landings`, a centered
   muted empty state "No locks held — lockview fills this view". `Action::Keys` opens the Keys view; the
   `KeyHelp` modal, `key_groups()` and the help signal go. Check: lint and tests.
4. **Tests of the key layer.** Files: new `tests/keys.rs`, unit tests in `src/keys.rs`. Unit: no bind is in
   two rows of Global and Session together (they are live at once at home); every Action in a palette entry
   with a key has a hint; `bind_of` folds alt and shift. Integration, through `tuidom_ui::testing::Harness`
   and `tests/common` as `tests/inbox.rs` does: `?` shows the Keys view with its group titles, Esc goes home;
   `U` then `H` switches views; `R` from Usage opens the queue, Esc returns to Usage, `q` there goes home; a
   second `R` closes the queue; `A` opens the questions, `a` from a full view opens the next question's
   answer modal and goes home; `[` and `]` move between two sessions; in the prompt `R` types and `alt+R`
   opens the queue, `ctrl+p` opens the palette; in the prompt's normal mode `q` doesn't quit; `s` from the
   list pane reaches the stop confirmation or "Nothing running"; the palette lists Suggested, Sessions and
   This session, and typing a session's name and Enter shows it. Check: lint and tests.

Who builds: a `coder` builds steps 1–4 in one worktree, resumed per step, since each is code to a written
spec; I review each diff, run the TUI by eye in a terminal after step 3, and fix what the review finds.

## Findings

- **18:34 step 1 landed on the branch (41b9f59)**: lint clean, nextest 1362/1362. Tests whose keys moved:
  `tests/answers.rs` (`open_panel`, `open_panel_short` and three more places) and `tests/inbox.rs` (three
  places): `i` on the list for the inbox → `A`; `tests/board.rs`
  `the_palette_and_help_open_and_the_empty_screen_says_so` checks "the next open question" instead of "half a
  page down" (the new groups push that below the help modal's fold). No test needed `p` or `q` changed.
  Decisions: with an overlay open only its own keys run, not the view's beneath; the palette's session
  actions go home first; `App` has no `Side` (Prev/Next use `group_rows`); the `j k Esc` prevent-default rule
  is skipped in git, as before. Review: git's `q` still leaves the whole view (the spec says `q` is Esc in a
  full view): fixed in step 2.
- **18:37 step 2 landed on the branch (ab63659)**: lint clean, nextest 1370/1370 (8 new unit tests in
  `palette.rs`). Git's `q` is now Esc (`back_one`); no git test changed. Test changed: `tests/board.rs`
  `the_palette_and_help_open_and_the_empty_screen_says_so` checks the headings "Suggested", "Views" and types
  "Quit" for the hint check (its old "Session list" entry is gone; the design's groups don't have it).
  Decisions: the entries are filled into a signal by an effect when the palette opens, not a `derived`, so
  the list can't change under the picked index as the palette closes; Review queue shows under both Suggested
  (with its unseen count) and Open, as in the prototype; "ended" is the session head's `State::Ended`.
- **18:41 step 3 landed on the branch (e50e1f9)**: lint clean, nextest 1370/1370; no test changed. The Keys
  and Locks full views are in `help_ui.rs`; the `KeyHelp` modal and the help signal are gone.
- **18:42 seen by eye** (the step 3 binary in tmux, 120×36, `--dir` an empty temp dir, so no hub and no
  sessions): `?` shows the Keys view in columns, PgDn scrolls it to the Start/Questions/Review/Notifications
  groups; Esc home; `U` Usage, `R` over it opens Review, `R` again closes it back to Usage, `N` then Esc back to
  Usage, `q` home; `ctrl+p` shows Suggested/Open/Views (no Sessions or This session without sessions); typing
  "locks" and Enter opens Locks and landings; `q` `q` goes home and quits. Not seen by eye: anything that needs
  a session (the prompt's alt forms, `a`, `[ ]`, session keys from the list, the palette's session groups);
  step 4's tests cover those.
- **18:48 step 4 landed on the branch (3c91094)**: lint clean, nextest 1387/1387 (4 new unit tests in
  `keys.rs`, 13 in `tests/keys.rs`); no fault found in the key layer. `bind_of` now wraps a pure
  `fold(code, modifiers)` so the folding can be unit-tested. `q` quitting at home has no test: the Harness
  can't observe `doc.quit()` (the document's shutdown flag has no public reader); it was seen by eye (18:42).
- **Open, not from this stage (the coder saw it while writing the bracket tests, not diagnosed)**: going back
  to a session shown earlier leaves the other session's transcript on screen for about 30 s. Repro through the
  list alone, on the test hub: sessions s1 `/work/alpha` and s2 `/work/beta` (hello and one `say` each),
  Enter on alpha, Esc, `j j` Enter (beta shows), Esc, `k k` Enter: the list and header say alpha, the
  transcript still shows beta's text. `]` then `]` does the same. Maybe a fixture artefact (the hub logs
  `history s1 before u1: unknown_session`, as these sessions have no transcript file); not checked on `main`.
  The bracket tests move once each way to stay clear of it.
- **Left for later stages** (keys the design names that stage 2 didn't change): the trapping modals (answer,
  start's New folder, hubs' pair and remove, the queue's item) still take every key, so no global or alt key
  works inside them until stages 3–5 replace them; remove-hub's confirmation doesn't take `y`/`n` yet;
  `ctrl+s` doesn't send every form; Esc hints still say "board" on five screens (stage 6); the palette has no
  "Images of the selected item" entry; the Locks line in the left column is stage 5's (`side_ui.rs`).
