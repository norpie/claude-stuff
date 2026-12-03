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

### Tests (21:05)

- `transcript.rs`: the cap and paged conversations, paging to the start, `queue` rows skipped and the
  `unknown_row` retry with the page placed above the unfiled rows, merge by uuid (a live row arriving while the
  newest page is read; runs placed around kept rows), stale pages, refusals, lost requests and the timeout.
- `tests/hubs.rs` `older_pages_through_the_hub`: a real hub with a 250-row transcript under a temp projects
  folder (all hub tests now use one, so none read `~/.claude/projects`), live rows `queue` + the last two: three
  pages to the start, each delta `from` 0 with the items below kept (`tail`), the whole transcript then exactly
  the file's rows in order with the queued row above the live ones; an agent with no file: `unknown_agent`.
- 474 workspace tests pass; lint clean.

### On the phone (21:06 to 21:16, Galaxy S24 Ultra)

Test hub `claude-hub serve --mod-socket /tmp/app-s4h/mod.sock --state-dir /tmp/app-s4h/state --listen
0.0.0.0:47950 --machine s4h-test` with `CLAUDE_CONFIG_DIR=/tmp/app-s4h/config`, whose `projects/` held a copy
of a finished session of this repo (`7505f234-...`, 720 rows, 3 `/compact`s, 7 subagents). The session was
announced by a hello and events posted to the mod socket (one subagent, a `queue` row, the file's last row,
and a newest row in no file); paired by paste beside the user's hub.

- **Main conversation to the start**: opening it asked at once (3 rows kept), and scrolling up asked page
  after page: 8 pages of 100 and one of 19 with `start` (11–41 ms each at the hub), 720 rows = the file's 720.
  "Start of the session · 14:20" over the first prompt. The queued row sat above the live ones, as merged.
- **The view holds**: a slow 600 px drag during which a page arrived moved the content by exactly the drag
  (screenshots either side). Flinging the paged transcript down and up: 2422 frames, 2.0% janky, 95th
  percentile 8 ms.
- **Found and fixed** (1d12fb9): on opening, the first page arrived while the view followed the bottom, and the
  view ended mid-transcript: `render` picked the items around the old scroll position, scrolled to the bottom
  of estimated heights, and measuring them moved the bottom. Following the bottom now renders the last items.
- **A subagent** with no rows kept: the newest page first ("before the end"), then 4 more to "Start of the
  agent's work" with its task (483 rows).
- **After a hub restart** (the test hub stopped and started on the same state; the session announced again
  with one new row in no file): the app asked before that row (`unknown_row`), then the newest page, and paged
  back 9 pages to the start; the new row stayed last.
- **A real session** (haiku, `--plugin-dir` this worktree's `plugins/hub`, the user's mod off in `--settings`,
  tmux `app-s4h`): two prompts, a Read, `/compact`, a prompt. Opened in the app: one ask, 0 rows and `start`
  (every row came live). After a hub restart and one more prompt: the newest page (19 rows, start) put the
  whole conversation back, each row once, the compact summary as "Conversation compacted: it went on from a
  summary", the live rows after it.
- Teardown: the session `/exit`ed and its tmux session gone, the test hub removed in the app (the user's hub
  left), the hub stopped by PID. Nothing from `/tmp/app-s4h` running.

### What the user should try

Once the main checkout's app is rebuilt **and the user's hub service runs a build with stage 6** (the one
running now, `/nix/store/hkjb3qxd...-claude-hub-0.1.0`, has no history support: the app would say after 20 s
that the hub didn't answer and may be older than the app): open a long session and scroll up to its first
message; open a finished subagent and do the same; restart the hub service and check a transcript still pages
back.

### Open

- `/compact`'s rows come in the file's order: its summary notice shows before the `/compact` prompt the mod
  sent live.
- Nothing pages forward: a gap in the middle (rows lost while the app was away, beyond what the hub's catch-up
  resends) isn't filled; after a hub restart the conversation is replaced and paged again instead.
- The scroll position is set by script when a page lands; that may end a fling early on some WebViews. Not
  seen here.

### Lines for `docs/code.md`

- `crates/claude-app/src/transcript.rs`: also what lies before a conversation's first kept row (`Older`), the
  request for the next older page (`ask_older`, skipping rows no transcript has) and the merge of a page by uuid
  (`apply_page`).
- `crates/claude-app/src/board.rs`: also routes `ServerMsg::History` to its conversation, the `unknown_row`
  retries (`take_asks`), lost requests on a disconnect, `trim` when a transcript closes.
- `crates/claude-app/src/hubs.rs`: also `load_older` (sends `ClientMsg::History`, refused as `no_answer`
  after 20 s), deltas that keep the items at the end (`tail`).
- `crates/claude-app/ui/transcript.js`: also asks for older pages near the top and keeps the view still as they
  land (`render`'s `pin`).
