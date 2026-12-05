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

Built by: this worker, no coder (one small CSS/JS change, mostly a device check).

## Notes

- The worker ran in its own worktree (`agent-a4d86a5ed4d25dded`, branch `worktree-agent-a4d86a5ed4d25dded`, same
  base 9646dca): the harness refused git in `queue-ui`. The uncommitted change was copied over from there.
- Before: `briefs/queue-ui-spacing/before-1.jpg` (item screen), `before-2.jpg` (Open tab), the user's S24.
