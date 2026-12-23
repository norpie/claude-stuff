# Brief: deliver hub prompts into the running turn

Role: worker. Branch: `worktree-agent-a558a4a916b10b68a` from `main`. Files it may touch: `plugins/hub/**`,
`docs/code.md` (the mod's entry only), this brief. A change needed in `crates/` goes to the lead instead.

## Where it stands (12:36)

Done, pending `workflow-land --check`. Mod 0.15.0 submits hub prompts with `wait: false` and reports `done`
when the submit resolves; it also sends a folded plugin prompt as a user row. Checked live (see "Live check"):
a mid-turn hub prompt reached the model after the next tool result and was reported `queued` then `done`; a
prompt the host kept out (a turn whose prompt named a skill) ran after the turn and was reported once.
Open: a typed mid-turn prompt shows twice in the hub (before this change too); the hub's history pages
(`row_from_line` in `crates/`) skip attachment lines, so a folded hub prompt's row is missing from pages read
back from the transcript.
Both fixed 12-23 06:48 (9136e89, mod 0.18.0, `briefs/done/midturn-rows.md`); a resumed session's last 20 rows
still lack folded prompts, left open there.

Investigation's summary (12:23):
Answered; no binary patch needed. `$.prompt.submit({ text, asUser: true, wait: false })` already sends a
plugin's prompt into the main session's running turn: the host folds it in after the next tool batch, as a
`queued_command` attachment, just as it does for a prompt typed in the terminal. The hub mod omits `wait`, so its prompts
get priority `"later"` and wait for the turn to end. The fix is in `plugins/hub/hooks/register.ts`: pass
`wait: false` and change the `S.waiting` / `turn.start` bookkeeping (see "What the mod change needs").
Not yet tried in a live session.

## The symptom

A prompt sent from the hub TUI or phone while the main session works shows "Queued" and reaches the model
only when the turn ends (12-17: "go ahead." waited about ten tool calls, by which time it no longer mattered).
A prompt typed in the Claude Code terminal reaches the model at the next tool result.

## Findings

Offsets are in `/nix/store/x631mw787z4gfqdfrvb12c1lizc63zq6-claude-code-patched-2.1.337/bin/.claude-wrapped`
(the JS source region; names are minified and module-local).

1. **Typed prompts and the mid-turn drain.** Queue priorities are `i0={now:0,next:1,later:2}`, and a command
   with no priority counts as `"next"` (`rhn`: `i0[e.priority??"next"]`, ~360371254). After each tool batch,
   the query loop (~370226070) builds what to fold in with
   `Di = RY(messageQueue.getCommandsByMaxPriority("next") …)`, so `now` and `next` are drained mid-turn and
   become `queued_command` attachments; `later` is not. Typed input takes the default `next`, which matches
   what the terminal shows. I didn't trace the REPL's enqueue call itself, so that last step is inferred from
   the default.
2. **Plugin `prompt.submit`.** The host's `Cis` (361445900) enqueues with `priority: zbt`, where
   `zbt="later"` (361437829), origin `{kind:"plugin",name,asUser?}`, and `entersTurn: true` only when the
   caller passes `wait: false` (`...E===!1&&{entersTurn:!0}`). With `consent` it also sets
   `drainOnly`, and `consent` together with `wait:false` is refused (check at ~363420153). As `later`, the
   prompt is left out of the mid-turn drain and runs as the next turn. The returned promise (`mis`, settled
   through `tio.record` on dequeue, ~361444568) resolves when the command leaves the queue, which is why
   the mod sees it resolve "when its turn starts".
3. **An existing path into the running turn: `wait: false`.** In the same loop, on the main thread
   (`be = le && !agentId`, where `le` is `repl_main_thread*` or `sdk`), the drain becomes
   `Rp = () => Di(be ? Sk(...) : [])`. `Sk` (~370117602) takes queued commands with
   `entersTurn===true && priority==="later" && origin.kind==="plugin"` and folds them in unless one of these
   holds (it logs `plugin_function_hooks_prompt_enters_turn` with the reason):
   - the first one is `drainOnly` (a `consent` prompt);
   - `held`: `Iut({steps})` reports plugin input held (the session was stopped, or a host limit), or a
     person's prompt (`YJ`) or a `requeueIfInterruptedWithinMs` command is already ahead in the drain;
   - `persons_grant`: `lm(e)`: the session has `alwaysAllowRules.command` (or stripped dangerous ones)
     from the `command` rule source, or the turn so far ran a `/` prompt command (a skill);
   - `cannot_fold`: the reply has a tool_use that `oZe` flags (a tool named `tr`, or one in the set `u3t`;
     not resolved, probably the person-facing ones) or a check on the folded request fails.

   When it is kept out, it stays `later` and runs after the turn as now. `$.session.append` and
   `$.session.send` weren't needed and I didn't trace them. The mod uses `session.append` for subagents.
   `plugins/hub/types/index.d.ts` and `plugins/self-compact/types/index.d.ts` hold only the mods' own state
   types, with no API docs. The one place the binary mentions `wait: false` is the `consent` error message.
4. **Patch.** None needed. A patch to change `zbt` to `"next"` would also work, but it would move every
   plugin's prompts and lose `Sk`'s guards (skills' grants, held input).

## What the mod change needs (not done)

- `runPrompt` (~line 997): `$.prompt.submit({ text, asUser: true, wait: false })`.
- Bookkeeping: a folded prompt starts no turn, so no `turn.start` matches it, and the check at ~1025
  (`S.mainTurn !== turnAtCall`) is false because the turn is the same one. Treat the submit's resolution
  (with no `drop`) as delivery: `forget()` and report `done`. A prompt kept out (`held`/`cannot_fold`)
  resolves when it is dequeued at turn end, so the same rule still holds. Update the 2.1.332 comment.
- Check live: a session running a `sleep`-heavy loop of Bash calls, a hub prompt sent mid-turn, and the
  model's next step should mention it. Also check `asUser: true` with `wait: false` (no check refuses the
  pair; `Sk` passes the origin through) and the review/TUI showing it as done rather than queued.
- Risk: with a skill run in the turn, or CLI `--allowedTools`-type rules (`persons_grant`), prompts still
  wait. That's the host's choice, and it's visible in the `plugin_function_hooks_prompt_enters_turn` event.

## Steps

1. **The change.** `plugins/hub/hooks/register.ts`: `runPrompt` submits with `wait: false`; on a resolution
   without `drop`, `if (forget()) commandResult(done)`, replacing the `S.mainTurn !== turnAtCall` check, so a
   folded prompt (no `turn.start`) is reported at its dequeue and a kept-out one by whichever of `turn.start`
   (`promptStarted`) or the resolution comes first, once (both go through `S.waiting`). The 2.1.332 comment
   rewritten. `MOD_VERSION` 0.15.0; a "Mod 0.15.0" line in `docs/code.md`'s mod entry. Check: lint (no Rust
   change, so `workflow-land --check` decides) and a read of the diff.
2. **Live check.** Temp hub (debug build of this worktree, own `--mod-socket`, `--state-dir`, `--listen`),
   `watch` paired, a haiku session in `workflow-tmux -L midturn` with `--plugin-dir` this worktree's
   `plugins/hub`, `hub@claude-stuff` off, `CLAUDE_HUB_SOCKET` set, `--debug-file`. (a) A turn of slow Bash
   calls, a hub prompt mid-turn: the model mentions it before the turn ends; the hub shows `queued` then
   `done`. (b) A kept-out case (a skill run earlier in the turn, `persons_grant`): the prompt runs after the
   turn and is `done`, reported once. Check: what the watch log and the debug log show, written below.
3. **Land.** Commit, `workflow-land --check`, report.

The worker builds these itself: step 1 is a few lines, and steps 2 and 3 are runs.

## Live check, 12:26 to 12:36

Temp hub: the installed `claude-hub` (`/nix/store/29jscfcc…-claude-hub-0.1.0`, no hub change on this branch)
with `--mod-socket /tmp/midturn/mod.sock --state-dir /tmp/midturn/state --listen 127.0.0.1:47933`; `watch`
paired as `w1`, commands through a fifo (`/tmp/midturn/watch.log`), a second `watch --json` for whole rows.
Session: Claude Code 2.1.337 (patched), haiku, in `workflow-tmux -L midturn`, `/tmp/midturn/scratch`,
`--plugin-dir` this worktree's `plugins/hub`, `hub@claude-stuff` off, `CLAUDE_HUB_SOCKET` set,
bypassPermissions, `--debug-file /tmp/midturn/debug.log`. Each turn ran `sh ./work.sh N` (a line a second)
several times in a row.

- **(a) Folded.** BANANA sent at 12:28:22, 4 s into the first 15 s Bash call: `pending`, `delivered`,
  `queued` at 12:28:22, `done` at 12:28:25 with the call's result. The model's next text quoted it ("New
  message from you, quoted as sent: …"), and the turn went on to its five runs; one `done`, no extra turn.
  The terminal showed it as "› Prompt from the hub plugin". Transcript: `queue-operation remove`, reason
  `absorbed_mid_turn`, then a `queued_command` attachment with `origin {kind: plugin, name: hub, asUser:
  true}`.
- **A skill run by `/slowwork` didn't keep it out.** CHERRY, sent during the skill's turn, folded the same way
  (`absorbed_mid_turn`). `lm` in the binary (~370117230) looks for a user message in the turn with a word
  `/<name>` naming a prompt command; the skill's own record apparently doesn't match (not traced).
- **(b) Kept out.** A typed prompt containing the word `/slowwork` (so `lm`'s check matches,
  `persons_grant`): DATE sent at 12:31:27 stayed `queued` through three more tool calls; at the turn's end
  (12:32:21) `done`, then its own turn (`row user`, `turn busy`, reply DATE). Transcript: `dequeue`, not
  `absorbed_mid_turn`. Reported once.
- **Idle.** ELDER sent with no turn running: `done` and its turn at once, as before.
- **The folded prompt had no row in the hub.** The mod drops attachments in `convertAppended`. The
  `session.append` event for it (probed in the mod at 12:33): `message {type: attachment, name:
  queued_command, role: user, content: [{text: "<system-reminder>\nThe user sent a new message while you were
  working:\n<prompt>\n\nThis is how Claude Code surfaces …"}]}`, `door: delivery`, `origin {kind: plugin,
  …}`, `uuid`. Now `foldedPromptText` takes the prompt out of that wording for a plugin's `queued_command`
  and sends a user row: KIWI (12:36:05) came as one `row user The secret word is KIWI.` beside the
  `done`. A prompt typed mid-turn already comes through the `queue` door as rows (twice: at enqueue and at
  its removal, LIME at 12:36:07 and 12:36:15), so typed ones are left out of the new row.

Teardown: the session `/exit`ed, the tmux server gone, the hub, both watches and the fifo writer stopped by
PID, nothing with `/tmp/midturn` as cwd or in its command line, `~/.claude/projects/-tmp-midturn-scratch`
removed. `/tmp/midturn` holds the logs.

### Open

- A typed mid-turn prompt shows twice in the hub (two `queue`-door rows). Not from this change (those rows
  aren't attachments); not looked into.
- The hub's history pages (`row_from_line` in `crates/claude-hub/src/history.rs`) skip `attachment` lines, so a
  folded hub prompt's row is missing from pages read back from the transcript (after a hub restart, or
  paging back). That is a `crates/` change, for the lead.
- The prompt's text is cut from the host's reminder wording; if a later version rewords it, the row goes
  missing (the prompt is still delivered and reported).
