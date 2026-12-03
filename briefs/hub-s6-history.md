# Brief: `hub` stage 6, older transcript pages on demand

Role: worker. Branch: `worktree-hub-s6-history` from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`. Not `crates/claude-app/` (another worker adds the app's action buttons at the same time and
reads the protocol: additions only, and no new `Event` variant or `SessionState`/`SessionInfo` field, since the
app matches `Event` exhaustively and builds those structs in tests), not `nix/`, `docs/code.md`, `STATUS.md`
or `plans/`.

## The symptom

What has to exist at the end: stage 6 of `plans/hub.md`, decision 7 there. The hub keeps 200 rows per
conversation (`claude_hub::state`); a client scrolling past them, or reconnecting after a hub restart, has
nothing older. A client asks for a page of older rows of a session's conversation (main or an agent), before
a given row, and gets them in the same `Row` shape as live ones, with a flag when the start is reached. The
hub reads them from the session's transcript files (`transcript_path` from the mod's hello, and the
subagents' files beside it), not from a full copy of its own; the mod's transcript read is the fallback if the
files can't be found. Ended sessions whose files are still on disk can be paged too.

## The evidence

- The hub as it is: `crates/claude-hub/` (`docs/code.md`), `src/title.rs` already reads the transcript file
  incrementally; the mod turns transcript rows into `Row` in `plugins/hub/hooks/register.ts`, and the page
  must give the same result for the same row (uuid, blocks, agent id).
- Stages 1–5 findings in `briefs/done/hub-s*.md`.
- The user's hub runs as a systemd user service with the mod enabled in every session: test on a temp socket
  and port, and use `--settings` to switch off the user's copy of the mod in a test session (stage 5's
  findings say how). Don't touch the user's service or sessions.

## What was ruled out, and how

- A full copy of every transcript in the hub: not wanted (decision 7).

## What a good answer looks like

From the test client, a live session's main conversation and a subagent's page back to their first row, the
rows identical (same uuids and blocks) to what arrived live; a page for a session the hub saw before its own
restart works; a large transcript (find a long one under `~/.claude/projects/`, read-only) pages quickly
without reading the whole file each time if that's cheap to avoid. Tests with fixture transcripts. Lint and
tests pass. Findings: what you ran and saw, the new protocol messages, the lines for `docs/code.md`.

## Findings
