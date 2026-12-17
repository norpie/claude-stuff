# Brief: deliver hub prompts into the running turn

Role: worker. Branch: `worktree-agent-a558a4a916b10b68a` from `main`. Files it may touch: `plugins/hub/**`,
`docs/code.md` (the mod's entry only), this brief. A change needed in `crates/` goes to the lead instead.

## Where it stands (12:26)

Worker started 12:26: Steps written; the change and the live check are next.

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
