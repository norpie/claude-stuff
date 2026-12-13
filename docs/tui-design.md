# The TUI redesign: one integrated tool

The design for milestone `redesign` (`plans/redesign.md`), written in its stage 1. It says what the terminal
client becomes and what changes from today, view by view, for whoever builds stages 2–6. The user's decisions
in the plan are the requirements: overlays for starting a session, the notices and the queue (2), answering in
place (3), a palette and more global keys (4), a slot for `lockview` (6), no protocol changes (7).

The prototype is `crates/claude-tui/examples/redesign/`, on canned data; run it from the main checkout with
`nix develop -c cargo run -p claude-tui --example redesign`. Text renders of each view and overlay at 80 and
160 columns are in `briefs/redesign-study-renders/`.

## Today, in short

The survey is in `briefs/redesign-study.md` § Findings. What matters for the design:

- The session screen is home: the session list on the left, the transcript and prompt in the middle, the
  session's facts and agents on the right (from 114 cells). Every other screen (inbox, queue, notifications,
  start, projects, git, usage, hubs) covers it whole, one at a time, and Esc or `q` goes back.
- Global keys exist only at home and only as plain letters (`R N U H n P L`); `q` and `i` work only with the
  list focused, since the prompt takes letters. Each screen has its own handler, so the same key means
  different things in different places, and the key help lists them per screen.
- An open question is answered in a modal opened by Enter or `a` on its row in the transcript, or from the
  inbox or notifications, with every question of the ask stacked in it and one Send.
- The palette has 16 fixed entries, the same whether a session is shown or not.
- The same thing is done several ways: Esc hints, empty states, confirmations (`y`/`n` on some), where errors
  show (toasts for failures of the action just taken, against the crate's own rule), modal widths, kind tones,
  and style helpers copied between files.

## Layout

One shell. Its home is the session screen as today, three columns:

```
┌ left 30, --card ─────┐┌ middle, --background ───────────────────┐┌ right 34, --card ─┐
│ claude               ││ transcript                               ││ session name      │
│ 2 hubs · 1 offline   ││  …                                       ││ facts             │
│                      ││                                          ││                   │
│ Needs you            ││                                          ││ Context           │
│ 2 questions        a ││                                          ││ Plan              │
│ 3 to review        R ││                                          ││                   │
│ 1 notification     N ││ prompt box, or the question card         ││ Agents            │
│                      ││                                          ││  tree             │
│ ▾ claude  3          ││ footer: where · hints · ctrl+p commands  ││                   │
│ ┃ ● redesign-study   ││                                          ││                   │
│   …                  ││                                          ││                   │
│ 5h  ━━━━━━━──  62%   ││                                          ││                   │
│ Week ━━────── 21%    ││                                          ││                   │
│ Locks  none held   K ││                                          ││                   │
└──────────────────────┘└──────────────────────────────────────────┘└───────────────────┘
```

- **Left column** (navigation, 30 cells, `--card`, padding `1 2`): the title and the hubs' line; **Needs
  you**, one line per kind of thing waiting on the user with the key that opens it (questions `a`, review `R`,
  notifications `N`), each line clickable, the whole block left out when nothing waits; the session list
  grouped by project as today; pinned to the bottom the usage bars and the **Locks** line (the `lockview`
  slot, below). Today's review teaser and counts line merge into Needs you.
- **Middle**: the transcript, then the prompt box, or the question card in its place while a question is open
  (§ Answering), then the footer.
- **Right column** (about the shown session, 34 cells, `--card`): unchanged. It shows from 114 cells; below
  that it folds and `l` swaps it into the list's place, as today.
- **At 80 columns**: left and middle, as today.

Overlays open over the home (or over a full view) and close back to it; full views replace the whole screen.
Nothing else covers the home.

## Overlays

All three dim the screen and trap focus (tuidom's `Modal` and `Drawer`); Esc closes, and focus returns to
where it was. One overlay at a time: opening another replaces it.

- **New session**: a centered `Modal`, 76 cells wide (the screen less 4 when narrower), at most 24 rows. Its
  steps are today's start screen: hub and root (skipped when there is one), the folder picker, then the form
  (model, agent, Start). Esc goes back a step, then closes. Opened by `n` from anywhere, the palette, and `n`
  on a project in the projects view (which opens it at that folder). On a start it closes; the start shows as
  a `starting` row in the session list, and its session opens when ready, as `Starter::drive` does today. A
  start that fails later is a toast, as today.
- **The drawer**: a `Drawer` on the right edge, 60 cells (the screen less 20 when narrower), with three tabs:
  **Questions**, **Review** and **Notifications**, each with its count. It holds today's inbox, queue and
  notifications screens, as lists rather than tables (the drawer is narrow; the age and machine go in a
  muted fact line under each row's title).
  - `A` opens it on Questions, `R` on Review, `N` on Notifications. Pressed while the drawer shows that tab,
    the key closes it; on another tab, it switches. `h`/`l` move between tabs.
  - Questions: every open question, oldest first. Enter shows its session and puts the keys on its card;
    the drawer closes.
  - Review: one list under the headings Unseen, Open and Earlier (today's three tabs, the last 48 h of
    history). Enter opens an item in place under its row (an accordion: title, text, links, actions). `s`
    seen, `b` back, `d` done; a decision's options take the keys as a question card's do (§ Answering).
  - Notifications: newest first. Enter does what it is about: a question goes to its card, a turn or
    notify opens the session, a review item opens on the Review tab.
- **The palette** (§ Palette) and **confirmations** are modals too. Every confirmation (stop, clear, end,
  remove a hub) is a `ConfirmDialog`.

## Full views

Git, usage, projects, hubs, locks and help stay full views (decision 2). They share one frame:

```
Git  ·  claude › redesign-study  ·  main                                    (title bold, facts muted)

body: the view's tables, tabs and panes, as today

esc back                                          enter open  r reload  ? keys  ctrl+p commands
```

- The header row: the view's name in bold, then what it is about as a `FactLine`.
- The footer: `esc back` at the left, the view's own two to four hints and `ctrl+p commands` at the right.
- Esc goes back one level inside the view (diff to commit to log), then home. `q` is Esc in a full view.
- From a full view every global key works: an overlay key opens the overlay over the view, another view's
  key switches to it, and back goes home (no history stack).
- Help (`?`) becomes a full view of every key by scope, the same groups as § Keys, so the table here and the
  help can't drift: both come from one list in `keys.rs`.

## Keys

Four scopes. A key is looked up from the narrowest scope out, and the first that has it acts:

1. **The focused element**: a list, table or tree (`j k g G ctrl+d ctrl+u enter space`), the transcript (the
   same, plus `v` images), the question card (§ Answering), a text field (everything it types).
2. **The open overlay or full view**: its own keys, such as `s b d` in Review, `x p r` in hubs.
3. **The home's session**: acts on the shown session from any pane of the home, not only the focused one.
4. **Global**: from anywhere, the home, every overlay and every full view.

**Typing.** In a text field (the prompt, Other's text, a filter, a form field) the plain keys type. There, the
global and session keys are the same keys with alt held (`alt+n`, `alt+R`), and `ctrl+p` opens the palette;
alt chords never edit an input in tuidom (`motion_for_key` and `input_edit` in `tuidom/src/document/input.rs`
leave them alone), so they cannot clash with typing. Esc leaves a field (in the prompt's vim mode: insert to
normal, then out, as today).

| Key | Does | Scope |
| --- | --- | --- |
| `ctrl+p`, `:` | the palette | global (`ctrl+p` also while typing) |
| `?` | keys (help view) | global |
| `n` | new session (overlay) | global |
| `a` | the next open question: shows its session, its card takes the keys; again for the one after | global |
| `A` | drawer: Questions | global |
| `R` | drawer: Review | global |
| `N` | drawer: Notifications | global |
| `P` `U` `H` | projects, usage, hubs (full views) | global |
| `K` | locks and landings (full view, `lockview`) | global |
| `L` | git of the shown session or agent (full view) | global, needs a shown session |
| `[` `]` | previous, next session in the list's order | global |
| `esc` | back one level: close the overlay, leave the field, the view's level, then home | global |
| `q` | home: quit; elsewhere: as `esc` | global |
| `i` | write in the prompt (or go to the question card) | session |
| `s` | stop the turn (confirm) | session |
| `C` `E` | clear, end the session (confirm) | session |
| `w` | watch or unwatch | session |
| `o` | open the session a `/clear` started | session |
| `r` | load earlier rows again | session |
| `tab` `shift+tab` | next, previous pane: list, transcript, box or card, agents | session |
| `h` `l` | one pane left or right | session |

What changes: `R N U H P n L` work from every view and overlay, not only at home; `q` quits only at home and
from any pane; `i` writes in every pane (today it opens the inbox with the list focused, and writes in a
session); the inbox becomes the drawer's Questions tab (`A`); `a` finds the next question from anywhere
instead of opening the modal on a selected question row; `[ ]`, `K` and the alt forms are new; `p` (write a
note) goes, since `i` writes to whatever conversation is shown.

Clashes checked: `s` is stop at home and seen in Review, which holds focus while open, so the scopes never
meet; capitals and lower case are different keys (`r`/`R`, `n`/`N`, `a`/`A`, `k`/`K`, `l`/`L`, `h`/`H`,
`g`/`G`); digits are the card's (and git's merge parents, in its own view). Usage keeps `[`/`]` for its
older and newer window: the view's scope is narrower than the global one, so it wins there. A review item's
links, which take digits today, open by Enter or a click on the link's row, since the digits now pick a
decision's options.

Made the same everywhere: every confirmation takes `y` and `n` (today only the session's do; remove hub
doesn't); `ctrl+s` sends every form (the start form, a card with Other text, pairing), as Enter does where it
isn't a new line; Esc's hint says `back` (five screens say `board` today, and there is no board).

## Palette

`ctrl+p` or `:`. Built from the state each time it opens, so it lists what can be done now. Groups:

- **Suggested**: up to three open questions (`Answer: claude › redesign-study — Which model…`), New session,
  and Review queue with its count when items are unseen.
- **Sessions**: every live session, `project › name` with its machine tag, so typing a name switches to it.
- **This session** (only with one shown): Write a message `i`, Stop the turn `s`, Clear `C`, End `E`,
  Watch or Unwatch `w`, Open the cleared-to session `o` (only after a `/clear`), Load earlier `r`, Git `L`,
  Images of the selected item `v` (only with images).
- **Open**: New session `n`, Open questions `A`, Review queue `R`, Notifications `N`.
- **Views**: Projects `P`, Usage `U`, Hubs `H`, Locks and landings `K`, Keys `?`.
- **App**: Reconnect all, Running tasks in full, Quit `q`.

Entries that can't act now are left out rather than disabled, so the list stays short.

## Answering in place

An open question is answered where it is, as in Claude Code and the phone app: no Enter or `a` on a row, no
modal.

- **Where**: while the shown session has an open question (asked by the main conversation or any agent), its
  **card** takes the prompt box's place under the transcript; the draft is kept and comes back when the
  question settles. The question's row in the transcript reads `answering below`.
- **Focus**: the card is the box's focus stop. When a question opens while the box has focus, or the session
  is reached by `a`, Questions or a notification, the card has focus at once. Otherwise `i` or Tab gets there.
- **One question, single-select**: options numbered `1`–`9`; a digit picks and sends; `j`/`k` or the arrows
  move, Enter picks the highlighted one.
- **Multi-select**: `[ ]` boxes; a digit or Space toggles; Enter goes on (sends, with one question).
- **Other**: the last option, `Other…`. Picking it opens a text field in the card, which takes the typing;
  Enter confirms the text (and sends, with one single-select question), Esc goes back to the options.
- **Several questions**: a strip at the card's top, `Model ✓ · Scope · Submit`; each question is a page,
  answered as above, and picking moves to the next; Tab and shift+Tab, or the arrows left and right, move
  between pages, and Tab leaves the card only from the last page. The last page, Submit, lists the answers;
  Enter sends. Nothing is sent before it.
- **Who asks**: the card's header names the asker when it isn't the main conversation (`researcher asks`),
  and the agents tree marks it as today.
- **Settled elsewhere**: the card goes and the draft returns; a muted line in the footer says where it was
  answered for a few seconds.
- **Failed to send**: the error shows in the card's footer, as the prompt's does, and the picks stay.
- A review **decision** in the drawer uses the same card, under the Review list while its item is open (a
  `List` row has a fixed height, so the card can't sit inside the row); Esc on it closes the item.

`AnswerForm` (`answer.rs`) already holds each question's picks and Other text; what is new is the page index
and the card's view and keys.

## Style

One style sheet, `style.rs`, replacing the helpers spread over `ui.rs` and the screens. It follows tuidom's
`docs/look-and-feel.md`:

- **Surfaces**: `--background` for content (transcript, tables, forms); `--card` for the side columns and
  the user's messages; `--popover` for modals, the drawer, the palette and toasts; `--input` for the prompt
  box and the question card.
- **Text**: `--foreground` for what is read, `--muted-foreground` for what explains it (facts, ages, paths,
  hints' actions), `--faint-foreground` for separators only. Headings bold, never coloured.
- **One accent**: `--primary` marks focus and the selection, nothing else.
- **Tones** say status, always with a word or mark beside them: `--warning` for what waits on the user (a
  question, an unseen review item, a session waiting), `--destructive` for a failure, `--success` for done.
  The transcript keeps its kind colours (`--chart-2` tools, `--chart-5` agents, `--chart-3` notices).
- **Marks**: a braille spinner for a running turn (muted when only agents run), `●` in a tone, `○` for stale,
  away or ended, `?` before a session with an open question.
- **Spacing**: screens `padding: 1 2 0 2` and `gap: 1 0` between groups; side columns, modals and the
  drawer `padding: 1 2`; hints `gap: 0 2`.
- **Borders**: none, except column rules in tables.
- **Empty states**: one muted line centered in the pane, with the key that would fill it under it
  (`n new session`).
- **Errors**: next to what failed (a field's `error`, the card's footer); toasts only for what happened
  elsewhere, as today's rule in `toasts.rs` says.
- **Footers**: tuidom's `StatusBar`: where the user is, muted, at the left; two to four hints and
  `ctrl+p commands` at the right.
- **Lists or tables**: lists in the side column and the drawer; tables in full views.

## `lockview`

`lockview` (the locks and landings view) gets two places, filled later in both clients:

- the **Locks** line at the bottom of the left column (`Locks  none held`, or `2 held · 1 waiting`), which
  opens the view;
- the full view **Locks and landings**, `K` and the palette. Until `lockview` lands it says what will be
  there, centered, as an empty state.

## What changes, view by view

| Today | After |
| --- | --- |
| Session screen, left column: title, counts line, hubs, list, usage bars, review teaser | the same, with counts and teaser merged into Needs you (one line per kind, with its key) and the Locks line added |
| Session screen, middle: transcript, prompt, footer | the same; the question card takes the prompt's place while a question is open |
| Session screen, right column | unchanged |
| Session keys `s C E w o r i` only in the transcript or agents pane | from any pane of the home, the list included |
| Answer modal (Enter or `a` on the row) | gone: the card in place (§ Answering) |
| Inbox screen (`i` on the list) | the drawer's Questions tab (`A`), and `a` for the next question from anywhere |
| Review queue screen (`R`), tabs and item modal | the drawer's Review tab: one list under three headings, items open in place, decisions answered with the card |
| Notifications screen (`N`) | the drawer's Notifications tab |
| Start screen (`n`), with the New folder modal | the New session modal, same steps; New folder replaces the step's content instead of a second modal (one modal at a time) |
| Projects screen (`P`) | a full view in the shared frame; `n` opens the New session modal at the project |
| Git (`L`), usage (`U`), hubs (`H`) | full views in the shared frame; their own keys stay |
| Key help modal (`?`) | the Keys full view, from the same list as the key layer |
| Palette: 16 fixed entries | built when opened: questions, every session by name, the shown session's actions, overlays, views, app |
| Toasts for failures of the action just taken (watch, images, stop, end, a start not sent) | the failure next to the action (the footer's left for a session key); toasts only for what happened elsewhere |
| Six empty-state forms, three wordings of zero | one: a muted line centered, the key under it |
| Modal widths 50, 60, 70, 76 | two: 50 for confirmations, 76 for the rest |
| — | the Locks and landings view (`K`) and the Locks line, for `lockview` |

## Stages 2–6, by files

Stage 2 lands first; it adds the places the others plug into, so 3, 4 and 5 can run side by side; 6 is last.

| Stage | Files | Notes |
| --- | --- | --- |
| 2 Keys and palette | new `keys.rs` (scopes, the table, alt forms, help's groups), new `palette.rs`, new `help_ui.rs`, new `overlay.rs` (the overlay signal: none, start, drawer tab), `ui.rs`, the screens' `key` functions (remove what became global), `tests/keys.rs` | `overlay.rs` opens today's start, queue, notices and inbox screens until 4 and 5 replace them |
| 3 Answering in place | new `question_ui.rs`, `answer.rs`, `session_ui.rs`, `tests/answers.rs` | the answer modal goes |
| 4 Start as an overlay | `start_ui.rs`, `projects_ui.rs`, `tests/starts.rs` | |
| 5 Notices and queue as overlays | new `drawer_ui.rs`, `queue_ui.rs`, `notices_ui.rs`, `inbox_ui.rs`, `side_ui.rs` (Needs you), `tests/queue.rs`, `tests/notices.rs`, `tests/inbox.rs` | the decision card reuses `question_ui.rs` from 3, so 5 starts its Review tab after 3 lands |
| 6 One look | new `style.rs`, every `*_ui.rs`, `ui.rs`, `tests/look.rs` | alone; also the full views' frame |
