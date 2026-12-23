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

1. **The sort** of every built-in (`briefs/commands.md`).
2. **Pass-throughs, model and effort**, with pickers in both clients.

## Left open

## Log

- 2026-12-23 03:40 Started on the user's go; stages 1 and 2 briefed (`briefs/commands.md`).
