# Brief: the two row faults left from `midturn` (a typed mid-turn prompt shown twice; folded prompts missing from history)

Role: worker. Branch: `worktree-midturn-rows` from `main`. Files it may touch: `crates/claude-hub/` (history and state),
`crates/claude-transcript/` if the row reading lives there, `plugins/hub/**` (the mod, if the double row starts there;
bump its version), `docs/code.md` (their lines), this brief. Not `crates/claude-app/`, `crates/claude-usage-app/`: the
`polish` worker is there.

## Where it stands

Built and checked live (06:44); `workflow-land --check` is what's left. A prompt typed mid-turn shows once in the hub, live and after a
reload, and folded prompts are in the history pages (mod 0.18.0). It needs the hub redeployed and the mod updated. One hole is
left: "Open" at the end.

## What has to exist

Read `briefs/done/midturn-prompts.md` ("Where it stands", lines 125-145), then `crates/claude-hub/src/history.rs`
(`row_from_line`) and the mod's `queue` door in `plugins/hub/hooks/register.ts`.

1. **A prompt typed in the terminal during a turn shows once in the hub**, live and after a reload. Find which of the two
   `queue`-door rows (enqueue, dequeue) is the duplicate and drop it where it starts, keeping the row's id stable
   between live and history.
2. **A folded prompt (a `queued_command` attachment line) is in the history pages** read back from the transcript, as
   the same row the live view showed, at the same place.
3. Tests for both, from recorded transcript lines; a live check with a real session in a test hub of its own (own
   socket and state directory, `workflow-tmux -L <name>`), typing a prompt mid-turn and sending one from the TUI.

Write your Steps before code; coders build them. `workflow-land --check` before reporting.

## Steps

1. **The mod sends each queued text once** (coder). `plugins/hub/hooks/register.ts`, `docs/code.md` (a "Mod 0.18.0" line in the
   mod's entry, after the last one there).
   - `foldedPromptText(e)`: leaves out rows with an `agentId`, then takes the text from the attachment's first text block by its
     wording, whatever the `origin` kind: the existing "The user sent a new message while you were working:" pattern (spell its
     opening out in the regex; `asUser` plugin and typed prompts both have it); else a whole
     `<task-notification>…</task-notification>`; else a whole `<agent-message …>…</agent-message>` or
     `<cross-session-message …>…</cross-session-message>` (first opening tag to last closing tag). Any other: `undefined`.
     Its comment is rewritten to match.
   - `S.queuedTexts: new Map<string, 'waiting' | 'folded'>()`. In `session.append`, a function `repeatsQueued(e): boolean`
     decides before `enqueue($, row)` whether the row is dropped. For a folded prompt (a text from `foldedPromptText`): set
     `'folded'`, not dropped. For a `queue`-door row, keyed by its whole text (string content, or `resultText` of it): no entry:
     set `'waiting'`, not dropped; `'waiting'`: dropped; `'folded'`: delete the entry, dropped. Any other row: not dropped.
     `noteTaskEnds` still sees every event.
   - The map is cleared at the main loop's `turn.start`.
   - `MOD_VERSION` 0.18.0.
   Check: `git diff` read by the worker (nothing lints the mod); step 2 runs it.
2. **Live run of the mod, and the fixtures** (worker). Temp hub, `watch --json`, haiku session with this branch's mod: a typed
   prompt, a hub prompt, an agent's message and a task's notice, all folded; one typed and dequeued; one taken back with Up.
   Check: one `queue` row each, then its `delivery` row with the transcript line's uuid (`prompt` for the dequeued one). The
   session's lines and live rows are cut into `crates/claude-hub/tests/fixtures/history/midturn.jsonl` and `midturn-live.json`.
3. **History has the folded rows** (coder). `crates/claude-hub/src/history.rs`, `crates/claude-transcript/src/transcript.rs`
   (tests only), `docs/code.md` (`history.rs`'s line).
   - `row_from_line` takes a line of `type: "attachment"` whose `attachment.type` is `queued_command`, only for the main
     conversation (`agent_id` None; the agent checks stay as they are), when `attachment.origin.kind` is `task-notification` or
     `peer`; `plugin` with `asUser: true`; or `human` or no origin, without a true `attachment.isMeta`. The row: the line's
     `uuid` and time, role user, `is_meta` false, `name` None, one text block: `attachment.prompt`, or the text blocks of an
     array prompt joined with a newline. No text: no row.
   - Tests in `history.rs`: a page of `midturn.jsonl` equals the non-`queue` rows of `midturn-live.json` (as `same_rows`, but
     without its limit on `at_ms`: a folded line has the time the prompt was typed); paging back two at a time gives the same;
     a page before a folded row's uuid works; an array prompt with an image gives its text alone; a `coordinator` line, a plugin
     line without `asUser` and an agent's notice give no row.
   - Tests in `transcript.rs`: rows `queue` then `delivery` of the same text show one prompt; the same text folded twice in a turn
     (`queue`, `delivery`, `delivery`) shows two; a folded agent message shows once.
   Check: the lint, and `cargo nextest run -p claude-hub -p claude-transcript`.
4. **Live check of both** (worker). This branch's hub and mod: typed mid-turn and sent from the TUI (`claude-tui`); the TUI shows
   each once, live, after a reconnect, and after a hub restart with history paged back. Then `workflow-land --check`.

Built by: a coder for steps 1 and 3, since both write code and the lead asked for it; steps 2 and 4 are runs and stay with the worker.

## Findings

Probe, 06:25 to 06:32: a copy of the mod that also sent each raw `session.append` event as a row, the installed hub on its own socket
and state directory, Claude Code 2.1.337, haiku.

- **What the mod gets for a queued text.** One `queue`-door row when it is queued. When it leaves the queue without a turn of its own
  there is a second `queue`-door row with the same text and another uuid (in the transcript a `queue-operation` `remove`). Both have
  origin `engine` and nothing that tells them apart. Neither uuid is in the transcript.
- **Folded** (typed, an agent's message, a task's notice): `queue`; then at the tool result the `queued_command` attachment (door
  `delivery`), whose uuid is the transcript line's; then 5 to 13 ms later the second `queue` row. So the duplicate is the row of the
  removal, and the lasting id is the attachment's.
- **Dequeued** (typed during a reply with no tool calls): `queue`, then the `prompt` row; no second `queue` row. The clients already
  hide that `prompt` row as the queue row's delivered copy (`shows` in `transcript.rs`).
- **Taken back with Up**: a second `queue` row and no attachment.
- **A hub prompt** has no `queue` rows, only the attachment.
- So agents' messages showed twice too; task notices didn't, since the clients drop a repeated notice.
- **Why the attachment is sent as a row for all of these**: the clients then hide it behind its queue row as they do a dequeued one,
  and a page asked for before or after it finds the same uuid in the file. Dropping a repeat while its text still waits loses nothing:
  a text typed twice shows its second copy when that one is delivered.
- **Origins** differ: a typed prompt is `composer` live and `human` in the file. The file's `attachment.prompt` is the bare text (an
  array with the image blocks when one was pasted; live has the text alone).
- **The line's time** is when the prompt was typed, though it sits where it was delivered.
- In 900 recent transcripts the folded lines of main conversations are task notices (360), peer messages (38), hub prompts (13) and typed
  ones (7). Agents' files have 2,300 task notices, 198 `coordinator` and 158 peer messages: none has a live row in the agent's
  conversation, so history leaves them out too (open).

### Step 2, live, 06:33 to 06:39

- The first run showed no `delivery` row for the agent's message and the notice: when the attachment carries `toolsUsedDelta`, its
  first text block is a reminder of the tools used, and the text is in a later one. Step 1's spec said "first text block"; the mod now
  looks through every block. It also takes the outermost tag, so a message that quotes a notice keeps its own text.
- Second run (session `9933e893`): PEACH (an agent's message), the task's notice, LIME (typed): one `queue` row each, then `delivery` with
  the uuid of the transcript's attachment line. LIME typed twice before the tool result: one `queue` row and two `delivery` rows, which
  the clients show as two prompts. KIWI (hub): one `delivery` row. QUINCE (dequeued): `queue`, then `prompt`. POPPED (taken back): one
  `queue` row.
- The fixtures `midturn.jsonl` and `midturn-live.json` are that session's first turn up to the reply after LIME: the user, assistant,
  queue-operation and `queued_command` lines, and the `total_tokens_reminder` attachments as lines that must stay out.
- A restarted hub gets no rows back from a running session (no backfill), so its clients read everything from the history pages.

### Step 4, live, 06:42 to 06:44

This branch's hub, mod and TUI. LIME typed in the terminal and KIWI sent from the TUI during one turn of four Bash calls. The TUI showed each
once, at the same place, in all four cases: live; the TUI restarted; the hub restarted under it; the TUI restarted after that, with the
19 rows read from the transcript. Only the "from tui@..." label of the hub's prompt is gone after a hub restart, as for any prompt.

Step 3's tests: 491 passed in `claude-hub` and `claude-transcript`; the four new history tests fail without the `row_from_line` change.

### Open

- **Resuming a session** (and by the same path a reload of the mod): the mod sends the last 20 rows from `$.session.messages`, which leaves
  folded prompts out, and clients page only before the oldest of those. So a prompt folded within those 20 rows is missing: LIME and KIWI
  both were after `claude --resume`. The hub could add them where it fills the bare rows (`fill_bare_rows` in
  `server/backend/claude.rs`), from the transcript between two of the rows sent. Not built: it isn't in this brief's items.
- **A prompt taken back with Up** still shows, once (twice before), though it was never sent: nothing in the event says it was taken back.
  If another queued prompt started a turn in between, it still shows twice.
- **Agents' own conversations** show no folded message or notice, live or in history, as before.
- The live text is cut from Claude Code's wording (2.1.337). If that changes, the `delivery` row goes missing live; history reads the bare
  text and isn't affected.
- History puts a folded prompt where it was delivered, but its time is when it was typed.
