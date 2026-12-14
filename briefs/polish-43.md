# Brief: finished agents fold at every level of the tree (`polish` 43)

Role: worker. Branch: `worktree-polish-43` from `main`. Files it may touch: the agent tree in the app
(`crates/claude-app/ui/`, likely `agents.js` and `board.js`, their tests in `crates/claude-app/tests/`) and in the
TUI (`crates/claude-tui/src/`, wherever the board's and the session's agent trees are drawn, and its tests),
`docs/code.md`, this brief. Not `crates/claude-hub`.

## Where it stands

Built and checked (20:47): app and TUI fold finished agents at every level and order each level working,
waiting, done. Seen on the Note20 (shots in `briefs/polish-43-shots/`) and in the TUI against a temp hub with a
replayed nested tree. Left: `workflow-land --check`.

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

The rule for every level of every tree: an agent's **rank** is the best over itself and its descendants:
0 if any has a turn running (`busy`), 1 if any is still running (waiting or idle), 2 if all have finished. A level
lists its rank-0 agents, then rank-1, in their current order (a stable sort), then, where the view folds, one
`N done` row holding the rank-2 ones (`N` counts them and all their descendants), closed by default. So a done
parent with a working child ranks 0 and stays out of the fold, with its child under it.

1. **App** (`crates/claude-app/ui/agents.js`, `crates/claude-app/ui/app.js`,
   `crates/claude-app/tests/agents.test.mjs`, `docs/code.md`'s `agents.js` entry).
   - `agents.js`: an exported `Agents.order(list)` (the rank sort, no folding) and `rank(a)`. `tree(s)` and
     `agentRow`'s children both go through one function that lists the live ones by rank, then `doneGroup` for the
     finished ones. The open state stays in `opened`, keyed `<hub>/<session>` for the top level as now and
     `<hub>/<session>/<agent id>` for a nested one. A nested done row is an `li.ag-done` inside the parent's
     `ul.agents`, as at the top.
   - `app.js` `agentList` (the board card, which only gets running agents and their finished ancestors): children
     in `Agents.order`; no folding there (nothing finished is listed but ancestors of live ones).
   - Tests: nested level folds (closed by default, count includes grandchildren, opens and closes on its own key,
     independent of the top level's); order working, waiting, then done row, at the top and nested; a done parent
     with a working child stays out of the fold and ranks with the working ones; `Agents.order` on its own.
   - Check: `node --test crates/claude-app/tests/` passes.
2. **TUI** (`crates/claude-tui/src/agents_ui.rs`, `session_ui.rs`, `board.rs`, `docs/code.md`'s `agents_ui.rs`
   and `session_ui` entries).
   - `agents_ui.rs`: `Rows::node` builds each node's children with the rule (main's level as now, every agent's
     level too). The fold node's id is `done` under main (unchanged) and `done/<agent id>` under an agent; a
     `pub fn is_done(id)` says whether an id is a fold node. `agent_of` gives `None` for any fold node; `opening`
     leaves every fold node out. Rank 0 is a `busy` row, 1 a row not `ended`, 2 an ended one.
   - `session_ui.rs`: the two `== agents_ui::DONE` checks use `is_done`.
   - `board.rs` `session_row` (the side board's flat list of running agents): stable sort busy ones first after
     the start-time sort, so the shown ones (`AGENTS_SHOWN`) favour working agents; update `snapshot_fills_rows`.
   - Tests in `agents_ui.rs`: nested fold with its id and count, order at the top and nested, a done parent with a
     working child ranks first and isn't folded, `agent_of`/`opening`/`is_done` for nested fold ids.
   - Check: lint and `cargo nextest run -p claude-tui` pass; then full lint and tests.
3. **Phone check** (mine; files: `briefs/polish-43-shots/`, this brief). A temp hub with a replayed mod stream
   (`crates/claude-hub/tests/fixtures/resumed-agent.jsonl` as the model) holding a session whose worker has
   done, working, waiting and done children, plus done top-level agents; the branch's APK on the Note20 through
   `workflow-lock --need note20`; screenshots of the agents screen closed and opened, and the board card. The TUI
   against the same hub in a private tmux server, captured as text. Check: the order and folds as above.
4. `workflow-land --check`.

Who builds: steps 1 and 2 write code across several files with tests, so one `coder` builds them in turn (same
worktree and build); step 3 is runs and stays with me.

## Findings

### Step 1 (20:37)

Coder's `c9417d4`, reviewed and fast-forwarded: `rank`/`order`/`level` in `agents.js`, `agentList` ordered in
`app.js`, 64 Node tests pass (`node --test 'crates/claude-app/tests/*.test.mjs'`; the bare directory form fails
under Node 22 with `MODULE_NOT_FOUND`). Folding applies inside an opened fold as well: a finished agent's finished
children sit under a closed `N done` row of their own; two old assertions changed for that.

### The rig for step 3 (20:40)

Installed `claude-hub` (hub code unchanged by this branch): `serve --mod-socket /tmp/p43/mod.sock --state-dir
/tmp/p43/state --config /tmp/p43/config.toml --listen 127.0.0.1:47943 --address 127.0.0.1:47943 --machine p43box`,
PID in `/tmp/p43/hub.pid`. `/tmp/p43/scripts/replay.py` posts a hello and one batch: 14 agents (worker `a02` with
done, done, busy coder, done, waiting-with-a-done-child children; done worker `a10` with a done and a busy coder;
waiting `a13`; done `a01`, `a09`, `a14`). `/tmp/p43/scripts/keepalive.sh` holds a `/mod/poll` open so the session
stays connected (PID in `/tmp/p43/keepalive.pid`). `claude-hub watch` (credentials `/tmp/p43/watch.json`) shows
the tree as posted. Expected top level: `a02`, `a10`, `a13`, `3 done`; under `a02`: `a05`, `a07`, `3 done`.

### The app on the Note20 (20:40 to 20:42)

APK from `c9417d4` (`claude-app-apk`), installed on the Note20 (serial `R5CN807MWEY`) through `workflow-lock --need
note20`, hub reached by `adb reverse tcp:47943`, paired by typing the payload. Settings read before and after,
none changed: screen timeout 600000, `accelerometer_rotation` 1, `user_rotation` 0, size override 1080x2316. Shots
in `briefs/polish-43-shots/`:

- `agents-closed.png`: top level worker `a02`, done worker `a10` (kept for its working coder), waiting `a13`, then
  `3 done`. Under `a02`: working coder, waiting explorer (with its own `1 done`), then `3 done`. Under `a10`: the
  working coder, then `1 done`. As expected.
- `agents-nested-open.png`: the worker's `3 done` opened shows its three explorers; the top `3 done` stays closed.
- `agents-top-open.png`: the nested row closed again, the top one opened: `a01`, `a09`, `a14`.
- `board-card.png`: the home card (running agents and their finished ancestors only) in the same order.

After: the temp hub removed in the app (the `Remove?` confirm needs a second tap), `adb reverse` removed, the
hub lists the phone as not connected. The branch's APK stays installed, as in earlier runs. Another worker's
`narr` hub entry in the app was there before and left alone.

### Step 2, the TUI (20:46 to 20:47)

Coder's `8dc9c7d`, reviewed and taken as `940c309`: `Rows::rank` and `Rows::level` in `agents_ui.rs` (fold ids
`done` under main, `done/<agent id>` under an agent; `is_done`), `session_ui.rs` uses `is_done`, `board.rs`'s side
list puts busy agents first. `claude-tui` 598 of 598, lint clean. It also changed `tests/session.rs` (not in the
step's files): the done-subtree test now opens the nested `1 done` node before looking for the child. A finished
agent that has children still opens on its own (`opening`); only the fold nodes under it stay closed.

The coder's debug `claude-tui` (built 20:44, after its last source edit) against the same temp hub, in a private
tmux server, 160x45. The side board lists the two working coders, then the waiting worker, `+2 agents`. The
session's tree, then the worker's `3 done` opened with Enter:

```
 ▾ ● main  agents working
   ▾ ◐ worker  Engin…  waiting
       ⠹ coder  Build step 2:…
     ▾ ◐ explorer  P…  waiting
       ▸ 1 done
     ▾ 3 done
         ● explorer  Find the…
         ● explorer  Read the…
         ● explorer  Check th…
   ▾ ● worker  Polish item 40…
       ⠹ coder  Build step 3:…
     ▸ 1 done
     ◐ explorer  Rea…  waiting
   ▸ 3 done
```

All stopped at 20:47: the TUI and its tmux server, the keepalive loop, the hub (by their saved PIDs);
`ps` shows nothing from `/tmp/p43`.
