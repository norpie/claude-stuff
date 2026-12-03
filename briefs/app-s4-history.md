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
