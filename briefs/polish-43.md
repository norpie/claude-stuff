# Brief: finished agents fold at every level of the tree (`polish` 43)

Role: worker. Branch: `worktree-polish-43` from `main`. Files it may touch: the agent tree in the app
(`crates/claude-app/ui/`, likely `agents.js` and `board.js`, their tests in `crates/claude-app/tests/`) and in the
TUI (`crates/claude-tui/src/`, wherever the board's and the session's agent trees are drawn, and its tests),
`docs/code.md`, this brief. Not `crates/claude-hub`.

## Where it stands

Not started.

## The symptom

`plans/polish.md` item 43 (the user, 12-14). In a session's agent tree, only the top level folds its finished agents
into a "N done" row. A worker's own children (coders, explorers) are all listed, finished or not, in start order, so
a working one can sit between finished ones and is hard to spot. The user's screenshot (app on the tablet): worker
"Engine stage 8 vision worker" with children explorer done, explorer done, coder working, explorer done, then the
top level's "45 done" row.

## What a good answer looks like

- At every level, finished agents fold into a "N done" row like the top level's, which opens the same way.
- Each level lists working agents first, then waiting, then done (the folded row last); within a group the order
  stays as now.
- A parent that is done but has a working child stays visible (it isn't folded away with its live child).
- The same in the app (the session's agent view and the board's tree under a session) and the TUI (its board and
  session trees), as far as each one shows nesting.
- Tests for the order and the folding at a nested level in both clients. Lint and tests pass (`AGENTS.md`).
- App: checked on the Note20 through `workflow-lock --need note20` against a test hub with a nested tree,
  screenshot in `briefs/polish-43-shots/`. Never the user's devices.

## Steps

<Written by the worker before any code.>

## Findings
