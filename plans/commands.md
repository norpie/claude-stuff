# Plan: `commands`, everything the terminal does, from the app and the TUI (2026-12-23)

PLAN.md's `commands`: the user works from the clients and opens tmux only for what they don't support.

## Where it starts

- The plugin passes on eight built-ins (`plugins/hub/hooks/register.ts:53`); `/model`, `/effort`, `/goal` and
  the rest are refused `unknown_command`, shown raw. The shown model is read from the hello only and goes
  stale after a switch (`briefs/aihub-survey.md` 4).

## Decisions

1. **Headless (user, 12-23).** No terminal needed as long as everything needed is supported.
2. **Default until decided:** a switch from a client changes only that session, not the default for new ones.

## Stages

1. **The sort** of every built-in (done, cce2a4a; `briefs/done/commands.md`).
2. **Pass-throughs, model and effort**, with pickers in both clients (done, cce2a4a).

## Left open

- `/model` and `/effort` aren't in the clients' `/` menus yet.
- An effort changed in the terminal shows in the clients only after the next turn.
- A switch drives Claude Code's own picker in tmux; a Claude Code update that redraws it can break the switch.

## Log

- 2026-12-23 03:40 Started on the user's go; stages 1 and 2 briefed (`briefs/commands.md`).
- 2026-12-23 04:36 Stages 1 and 2 built and run live, the app on the Note20 (`briefs/commands.md`): the built-ins
  sorted, 12 more allowed and 4 of them only with an argument, refusals in words, the model and effort shown and
  switched for one session from both clients. Waits on landing and the user's deploy.
- 2026-12-23 04:40 Landed (cce2a4a). Waits on the user's deploy (hub, plugin 0.17.0, TUI, app), then the week of the exit.
