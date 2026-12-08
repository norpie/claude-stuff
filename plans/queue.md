# Plan: `queue`, a review queue in the hub and the app (2026-12-05)

PLAN.md's `queue`: a glanceable list of what happened while the user was elsewhere, that knows what they've seen
and what they want gone, so the lead needn't repeat it every turn. It takes over STATUS.md's Finished, Problems
and Waiting on you.

## Where it starts

- The hub keeps everything in memory (`crates/claude-hub/src/server/state.rs`); only devices, TLS and config
  are on disk in its state dir. Nothing outlives a hub restart but those.
- Each machine runs its own hub; the app holds one connection per hub and already merges what several hubs send
  for usage (`crates/claude-app/src/usage.rs`).
- The mod's `notify` tool (mod 0.8.0) posts to `/mod/notify`, and the hub turns it into a notification the
  app shows on Android (notify2 stages 2–3), withdrawn when settled.
- The lead reports through STATUS.md, which the user reads on coming back.

## Decisions

1. **The exit (user, 2026-12-04).** After a night of work the user clears the queue on the phone, and the
   next morning's lead knows from it what they've seen and answered without asking again.
2. **Going through it (user, 2026-12-04)** like mail: a swipe one way marks an item seen, the other sends it to
   the back of the queue, which only changes the order.
3. **One queue for the user (user, 2026-12-04)** across every project and machine; Claude in a project sees
   only that project's items.
4. **Items live per project (user, 2026-12-04)** and outlive sessions. A decision can be answered only while a
   session of its project is open; otherwise it shows greyed out with its project and a link to start a
   session there.
5. **History (user, 2026-12-04)** of cleared items for 48 hours.
6. **One section on the app's home (user, 2026-12-04)**: real questions always first and attention grabbing;
   queue items a gentle nudge to review.
7. **An update to a seen item (user, 2026-12-04)** makes it unseen again, with the new line marked.
8. **A session sees when the user last opened the queue (user, 2026-12-04)**, to tell "hasn't looked" from
   "looked and left it".
9. **STATUS.md is cut (user, 2026-12-04)** to the milestones and what is in progress once the queue exists.
10. **An action item swiped seen (user, 2026-12-04)** stays in an Open list until it's marked done or the lead
    closes it.
11. **Order (user, 2026-12-04)**: hub, then the app, then the notes.
12. **A project is its git remote (user, 2026-12-05)**, so the same repo on two machines is one project. A
    folder with no remote falls back to its path on that machine (default).
13. **An answer to a decision (user, 2026-12-05)** goes to the live lead of its project as a prompt, and is
    kept on the item.
14. **Which session (user, 2026-12-05)**: the one that posted the decision while it lives, else the project's
    newest live session.
15. **Seen state is the hub's (user, 2026-12-05)**, so every device (the phone, a later TUI) agrees.
16. **Unseen items don't expire (user, 2026-12-05)**; they stay until cleared.
17. **Quiet hours are the phone's (user, 2026-12-05).** The hub notifies for decisions and problems at any hour;
    the app holds them during quiet hours set in its settings, and when they end posts one notification with
    the count of items still unseen. Default hours 23:00–08:00 (default).

## Stages

1. **Hub** (done). Items stored on disk in the state dir, keyed by project and the poster's key; the
   `review` tool in the mod beside `notify` (post or update an item, list the project's items with their seen
   and answered state and the user's last look); the client protocol for the queue (snapshot, changes, seen,
   to the back, done, answer); answers routed to a live session; notifications for decisions and problems, at any hour.
   Exit: a temp hub survives a restart with its items, and `watch` goes through a queue a session posted.
2. **App** (done). The home section with questions first and the queue after it, merged across hubs;
   swipes; the Open list; the 48-hour history; answering a decision, greyed out with a start link when its
   project has no session; quiet hours in the settings, with the one count notification at their end. Exit: checked on the Note20 against a temp hub.
3. **Notes** (done; exit met 12-08). LEAD.md's rules for posting to the queue; STATUS.md cut to milestones and work in
   progress. Exit: the plan's exit, after a night of work.

## Left open

## Log

- 2026-12-05 01:52 Plan written from PLAN.md's entry and the user's answers (decisions 12–16).
- 2026-12-05 01:55 Decision 17: quiet hours set on the phone, with a count notification at their end.
- 2026-12-05 02:00 Stage 1 to a worker (`briefs/queue-s1-hub.md`).
- 2026-12-05 02:23 Stage 1 landed (`briefs/done/queue-s1-hub.md`), 667 tests on `main`: items in `queue.json`, project by normalised `origin` (else `path:<machine>:<folder>`), mod 0.10.0's `review` tool, the client messages, answers as prompts to the poster or the project's newest live session (`no_session` otherwise), notifications for decisions and problems withdrawn when seen. Checked live on a temp hub with a haiku session, a restart and older peers. Open: no item cap; each hub sees only its own sessions' items; review notifications are lost on a hub restart (items kept); the answer prompt quotes the title Rust-style (to stage 2).
- 2026-12-05 02:25 Stage 2 to a worker (`briefs/queue-s2-app.md`).
- 2026-12-05 02:57 Stage 2 landed (`briefs/done/queue-s2-app.md`, screenshots in `briefs/done/queue-s2-app/`), 690 tests on `main`. Checked on the Note20 against a temp hub with a live haiku session: the section under the questions, both swipes, the Open list and Done, history, answers by button and by text reaching the session, an update's new line marked, a greyed decision whose start link resumed the session, a review notification opening its item, quiet hours (02:00–02:55) holding a problem and posting "3 items to review" at 02:55. External links now open in the browser (they replaced the app in its WebView). The count at the end of quiet hours is every unseen item, posted only when something was held. Open: the held count is in memory (an app restart in the night loses it); a held notification is never posted alone; Android's back from an item opened by a notification leaves the app; a hub refusal on an item not seen on the phone (tests only); the Note20's screen timeout was left at 10 min.
- 2026-12-05 03:10 Stage 3's notes written on `worktree-queue-notes` (`05b36fb`), parked: they would send reports to a queue the user's hubs don't have until the deploy. At landing, STATUS.md is cut and its Finished, Problems and Waiting on you are posted as items.
- 2026-12-05 04:25 Follow-ups landed (`briefs/done/queue-git-followups.md`), 753 tests on `main`, checked on the Note20: review notifications are the hub's with stable ids (`review-<item>-<updates>`), raised again on start for unseen decisions and problems, so a hub restart neither loses nor repeats one; the quiet-hours held count is kept in `held.json`. Open: an app older than this batch loses a review notification on a full snapshot; the first deploy changes the ids, so each standing one is posted once more; a force-stop or a cleared shade isn't reposted (any kind, older than this).
- 2026-12-05 10:36 Hub nix build fixed (git for the tests, 9797fd6); the user tried the queue live (an answer to `logo` came back as a prompt) and answered `queue-notes`: land it. Stage 3 landed (2bdc868); STATUS.md cut to three sections, its other entries posted as items.
- 2026-12-08 14:55 Closed at the user's word: the queue has been worked through from the phone and read back by the leads since 12-05.
- 2026-12-08 17:31 The app gaps from the 12-05 log fixed with notify2's batch (`briefs/done/notify2-s4-ask.md`): a held notification posted alone, back from a notification's item going home, reposting after a force-stop or a cleared shade.
