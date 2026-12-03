# Brief: `app` stage 4, scrolling back through older history

Role: worker. Branch: `worktree-app-s4-history` from `main`. Files it may touch: `crates/claude-app/`. Not
`crates/claude-hub/`, `plugins/hub/` or `nix/` (another worker is on `hub` stage 7 there; message the lead if
the library needs a change), not `docs/code.md`, `STATUS.md` or `plans/`.

## The symptom

The app's side of hub stage 6. A transcript shows only what the hub kept live (200 rows per conversation) or
received since connecting; scrolling up past the oldest row should load older pages from the hub
(`ClientMsg::History`), seamlessly, until the start, for the main conversation and subagents alike, without
the view jumping when rows are added above. Today's "earlier messages aren't kept" note goes away except when
the hub can't page (a refusal). It also fixes a reconnect after a hub restart, which today shows nothing
older than the snapshot.

## The evidence

- The protocol and its edges: `briefs/done/hub-s6-history.md` (`ClientMsg::History`,
  `ServerMsg::History(HistoryPage)` to the asking client only, `start`, refusal reasons; a client whose oldest
  row is a `queue` row or one never written gets `unknown_row` and asks again with its next oldest; `/compact`
  adds rows to pages that never arrived live, so merge by uuid; history rows have door `history`).
- The app: `crates/claude-app/` (`docs/code.md`), `src/transcript.rs`, `ui/transcript.js` (virtual list),
  stage 3 and 4 findings in `briefs/done/app-s3-transcripts.md` and `briefs/done/app-s4-actions.md`.
- The user's hub runs as a systemd user service with real hubs paired in the app: test against a temp hub on
  its own socket and port, with the user's copy of the mod switched off in test sessions
  (`briefs/done/hub-s5-actions.md`); remove any test hub you pair; don't touch the user's service or sessions.
  A long transcript to page through can be made by pointing a temp hub at a copy of a long session file, or
  by a test session with many tool calls.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

On the phone: a session with more than 200 rows scrolls back smoothly to its first row, the view holding
still as pages load; a subagent's likewise; after a hub restart the transcript still pages back; rows that
came live and by page appear once. Tests for the merge (by uuid, order, `unknown_row` retry, `start`). Lint and
tests pass. Findings: what you ran and saw, what the user should try, the lines for `docs/code.md`.

## Findings

Worker log, 2026-12-03, from 20:58. Branch `worktree-app-s4-history`. Not marked large: the worker writes the
code itself.

### Design (21:05)

- `transcript::Conversation` knows what lies before its first kept row (`Older`): `more` (may be older rows:
  ask), `loading` (a request out, before a row or the newest page), `start`, `refused` (the hub's reason). The
  old `cut()` guess (a 200-row snapshot, a `backfill` first row) is gone: every transcript asks once, which is
  also what fixes a reconnect after a hub restart (the snapshot has none of the old rows; the first ask has no
  `before` when the app keeps no row the file could have).
- `ask_older`: `before` is the oldest kept row that isn't a `queue` row (in no file) or one the hub already
  answered `unknown_row` for; none: the newest page. `apply_page` takes only the page it waits for (same
  `before`). `unknown_row`: that row is noted and the next one asked at once (`PageOutcome::Retry`, sent by
  `Hubs::on_update`). Other reasons: `refused`, which the page offers to try again.
- **Merge by uuid**: a run of the page's new rows goes before the kept row that follows it in the page; the run
  after the page's last kept row goes just after that row, or first when the page has none (the rows above
  `before` here are ones no file has: queued messages, unfiled notes). Rows already kept stay as they came live.
- **Memory**: live rows still drop the oldest past 1000 per conversation, but not once older pages were loaded;
  closing the transcript (or opening another) trims it back to 1000 (`Conversation::trim`).
- **No answer**: the connection dropping puts a request back to `more`; a request unanswered after 20 s is
  `refused` with `no_answer` (a hub from before stage 6 ignores the message).
- `Hubs::load_older` (Tauri `load_older`, async so it runs on the runtime for the timeout task).
  `TranscriptDelta` gains `tail`: the items kept at the end, so a page added above re-sends only the new items
  and the few whose pairing changed (a result whose call was "Earlier call"), not the whole list.
- `/compact`'s summary, which pages have as a user row the mod never saw, shows as a notice ("Conversation
  compacted") instead of a prompt from the user.
- The page: asks for the next page when the view is within two screens of the top and the state is `more`
  (once per delta); the top line says "Loading earlier messages", the start, or why it can't load, with "Try
  again". An item above the view changing keeps the item at the view's top where it was by id (`render`'s
  `pin`), since the nodes on screen are replaced with the new offsets; `overflow-anchor: none` on the scroller
  so Chrome's own scroll anchoring doesn't move it as well. "New below" counts only items added at the end.
