# Brief: review screens' spacing (2026-12-05)

Worker, branch `worktree-queue-ui` (worktree `.claude/worktrees/queue-ui`, already made, with the change
uncommitted). Only `crates/claude-app/ui/queue.js`, `crates/claude-app/ui/style.css` and this brief.

## What the user saw (S24, two screenshots)

- **Review item** (a decision): the item's card, the answer card and the Seen / To the back buttons touch, no
  gap between them. "Default: Keep it" shows twice, as a line and as the textarea's placeholder.
- **Review screen, Open tab**: the row sits on the page with no card behind it; the text runs flush to the left
  edge of a card-coloured strip that stops short of the Done button. Same for the Queue and History tabs.

## The change (written, uncommitted)

- `#item-body` gets `display: flex; flex-direction: column; gap: 12px`.
- The three tab lists get the `card` class (`q-list card`), with 4 px top and bottom padding.
- The textarea's placeholder is "Your answer" always; the default stays as the line above the options.

## Do

1. Read the diff; fix anything off in it (the swipe colours behind a row inside a card, a row's width).
2. Check on the Note20 (`flock /tmp/note20.lock`, `ANDROID_SERIAL`) against a temp hub, the way
   `briefs/done/queue-git-followups.md` did (own socket, port, state dir; never the user's hub or sessions):
   a decision with options and a default, an action seen (Open tab), an item in History, two or more unseen
   items. Screenshot the item screen, each tab, and a row mid-swipe into `briefs/queue-ui-spacing/`.
3. Lint isn't needed (no Rust), but run `node --check` on queue.js.
4. Commit (`fix(app): space the review screens' cards`) with explicit paths, plus the brief and screenshots.
5. Clean up: app data cleared on the Note20 as the earlier brief did, temp hub stopped by PID, nothing left
   running. Report the commits and what the screenshots show.

## Second step: a settings page (user, 2026-12-05)

The user: "there should be an actual settings page for the quiet hours. It'll get more settings later."
Started after the spacing fix is committed, on the same branch; may also touch `crates/claude-app/ui/index.html`,
`app.js` and a new `ui/settings.js`.

- A `#settings` screen (a sheet like `#queue`: back arrow, title "Settings"), opened from a gear button in
  the home titlebar. The phone's back gesture returns home, as from the other sheets.
- The quiet hours card moves off home onto it unchanged in behaviour (same `get_settings` / `set_settings`,
  same ids if tests or scripts use them). Lay it out so more sections can follow: one card per setting group.
- The quiet hours code moves from `queue.js` to `settings.js` if that keeps `queue.js` about the queue;
  update `docs/code.md`'s entries for the files you change.
- Check on the Note20 in the same temp-hub run: gear → settings, change the times, leave and come back (and
  restart the app) to see them kept, back gesture home; screenshots in `briefs/queue-ui-spacing/`.
- Commit as `feat(app): move quiet hours to a settings page`, separate from the spacing commit.

Built by: this worker, no coder (one small CSS/JS change and one UI move, then a device check).

## Notes

- The worker ran in its own worktree (`agent-a4d86a5ed4d25dded`, branch `worktree-agent-a4d86a5ed4d25dded`, same
  base 9646dca): the harness refused git in `queue-ui`. The uncommitted change was copied over from there.
- Before: `briefs/queue-ui-spacing/before-1.jpg` (item screen), `before-2.jpg` (Open tab), the user's S24.

## Results (10:40 to 10:49)

**Step 1, spacing** (`fix(app): space the review screens' cards`). The written change, plus what the device
run showed it needed:
- `.sheet .card` makes every card on a sheet a 12 px-gap flex column, so the list cards would have spaced
  their rows apart: `gap: 0` on `.rq-body > .q-list.card`.
- Swipe colours: the card's own side padding would have inset the coloured strip behind a row. The list card
  has no padding and `overflow: hidden`; swipe rows carry `10px 16px` and plain rows (Open, History) `0 16px`,
  so the colour fills the card's width and clips to its corners. The card's top and bottom 4 px went into the
  first and last rows (`14px`), since with it on the card a strip of card colour showed under the last row's
  swipe colour.
- `.q-list.muted` dims the rows, not the card (it would have dimmed the card's background in History).
- `node --check` clean on `queue.js`, `settings.js` and `app.js`.

**Step 2, settings page** (`feat(app): move quiet hours to a settings page`): `ui/settings.js` (`Settings`, the
quiet hours load/save moved from `queue.js`, `routed` showing `#settings`), the gear (`#settings-open`,
`.icon-btn`) after the live dot in the home titlebar, the `#settings` sheet holding the unchanged `#quiet-card`
(same ids), the card gone from home, `Settings.routed` in `app.js`'s `route()`, `docs/code.md` updated.

**On the Note20** (APK built from this branch; temp hub `/tmp/qus`: the debug `claude-hub` of `536dd29`, no hub
changes since, on `127.0.0.1:47986` through `adb reverse`, own socket, state dir, config, machine `qusbox`; a
mod session `qus-s1` made by `curl`, no Claude session). Items: a decision with three options and a default, an
action, two done, a problem; one done and the action swiped seen (one in History, one in Open, three unseen).
- Item screen (`after-1-item.png`): 12 px between the item card, the answer card and the buttons; the default
  shows once, the textarea says "Your answer".
- Queue, Open, History (`after-2` to `after-4`): each list in a card; the Open row's Done button inside it.
- Mid-swipe (`after-5`, `after-6`, held with `input motionevent`, released without acting): green and amber
  fill the card's width, clipped by its rounded corners at the top and bottom row.
- Settings (`settings-1` to `-5`): gear → Settings; start set to 21:00 in the picker; back to home and in
  again: 21:00; app reinstalled, force-stopped and started: 21:00; back returns home; home ends at Machines.

Clean-up (10:48): app data cleared (`pm clear`), `adb reverse` removed, the hub stopped by PID; DND and the
screen timeout weren't touched (read 1 and 600000). The APK of this branch stays installed. Logs and all
screenshots stay in `/tmp/qus/`.
