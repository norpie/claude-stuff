# Brief: can the orchestrator start a repo's lead unattended? (`orchestrator` stage 4, survey)

Role: explorer. Branch: `worktree-orchestrator-launcher` from `main`. Files it may touch: this brief only. Read-only
otherwise: no sessions started in real repos, no hub restarts, nothing sent to the user's hub.

## Where it stands

Survey done (05:35), answers under Findings. Waiting on the lead: the four choices at the end. Nothing was built,
and no hub or session was started.

## Questions

Read `plans/orchestrator.md` (stage 4), `workflow/ORCHESTRATOR.md`, `claude-config/agents/orchestrator.md`, then the
hub's start-session path (`crates/claude-hub/src/server/start.rs`, `config.rs`, and how a client asks for a start in
`crates/claude-hub/src/protocol.rs` or `crates/hub-protocol/` once it exists).

1. How does a start through the hub work today, step by step (who asks, what runs, in which tmux, with which
   arguments, the session id, the agent and model chosen)? With paths and lines.
2. Could a local session (the orchestrator, running `claude --agent orchestrator` in this repo) ask the hub to
   start a session in another repo's folder with no client and no user? Through which door (the plugin's tools, a
   socket the hub listens on, a CLI)? What would need adding, and what it should be allowed to start (only folders
   that run the workflow? only with a slot taken?).
3. What does the started lead need for a first prompt (its role, the slot it holds, "read STATUS.md and continue")
   and how does the orchestrator see it running and finished (workflow-slots, the hub's session list)?
4. Risks: a start that loops, two leads in one repo, a lead started while the user has one open there, a start
   that spends past the weekly limit. What guards exist already (`workflow-slots`, the usage advice) and what is
   missing.
5. The smallest stage 4 that would work, as numbered steps with the files each touches, for a worker to build.

Only read and reason; don't run a hub or a session. Answer each with paths and line numbers. Commit this brief on
your branch when done.

## Findings

Line numbers are `main` at 017c046. `start.rs` and the like are under `crates/claude-hub/src/server/`. Nothing was
tried live; unless marked "inferred", statements are from reading the code. Besides reading files I ran
`claude agents --json` and `claude --help` (both only list), and counted trust flags in `~/.claude.json`.

### 1. A start through the hub today

1. A paired client (phone, desktop, TUI, `claude-hub watch`) sends `ClientMsg::Start {start_id, root, path,
   model?, agent?, resume?}` over TLS WebSocket (`protocol.rs:1513-1530`; `clients.rs:441-457`).
2. `start::request` (`start.rs:437`) returns the known state for a repeated `start_id` (`:463-468`), else records
   it and spawns `run` (`:487`).
3. `check` (`:613`): `roots` not empty, the folder resolves under a root (`folders.rs`, `resolve`), the model is
   one of `models`, the agent is one of the folder's or the user's `.claude/agents` (`folders.rs:156`), and the
   resume rules.
4. The hub makes the session id, a v4 UUID (`:237`), and the line `claude --session-id <id> [--model m]
   [--agent a] <claude_args> && exit` (`:271`). Each word must pass `shell_word` (`:255`): no `'`, `\` or control
   characters.
5. Under one lock (`:530`) it opens a window in tmux session `__ai_claude-hub__` on the user's default server,
   with the folder as cwd (`:352`), and types the line into the shell there (`:393`).
6. For 90 s (`:17`) it looks at the pane every 2 s and answers the trust dialog (`:568`). The hub mod's
   `/mod/hello` with that id turns the start `ready` (`mod.rs:610-638`, `start.rs:199`); otherwise it fails with
   `no_hello` or `untrusted` and the pane's tail. A `no_hello` pane is left open.

On this machine `~/.config/claude-hub/config.toml` holds only `roots = ["~/repos"]`: no `claude_args`, no
`default_model`. So the model is claude's own default (`claude-config/settings.json`, `model`: Opus 5.6) and there
is no agent unless the client names one. The shell is fish (tmux `default-shell`), where
`~/.config/fish/config.fish:123` aliases `claude` to `claude --verbose --dangerously-skip-permissions`, so a
hub-started session runs with permissions bypassed (inferred: the alias is inside `status is-interactive`, which
the pane's shell is).

A start carries no first prompt. A client sends one afterwards as `ClientMsg::Command {Action::Prompt}`, which
the mod takes from `/mod/poll` and submits with `asUser: true` (`state.rs:995`;
`plugins/hub/hooks/register.ts`, `runPrompt`).

### 2. Can a local session ask for one?

Not through any door made for it.

- The mod's tools are `notify`, `ask` and `review` only (`plugins/hub/hooks/register.ts:1325-1400`).
- The hub's Unix socket (`$XDG_RUNTIME_DIR/claude-hub/mod.sock`, directory 0700) has `/mod/*` and
  `/admin/{pair,clients,revoke}` (`mod.rs:526-535`). No start route and no session list.
- The CLI has `serve`, `pair`, `clients`, `watch` (`crates/claude-hub/src/main.rs`).
- There is a roundabout way with no new code (not tried): `claude-hub pair`, then `claude-hub watch --pair
  <payload>` and `start <root> <path> [model] [agent]` on its stdin (`watch.rs:1566`). It makes a lasting device
  credential that can drive every session, so the orchestrator shouldn't use it.

Two ways to add one:

- **Through the hub**: `POST /admin/start` on the socket and `claude-hub start <folder>`, calling
  `start::request`. A CLI is better than a mod tool, which would offer starting to every session.
- **Without the hub**: a workflow script that opens the tmux window itself. The session still shows on the phone,
  because the mod reports every session. It loses the hub's start record and trust answering.

**What it should be allowed to start**: only a repo under `~/repos` that runs the workflow (the rule in
`workflow/tools/projects.sh`: `.git`, `STATUS.md`, and `AGENTS.md` naming `workflow/RULES.md`, or a note), with the
table not a draft, at least one free slot, and no session there. A slot can't be taken on the lead's behalf:
`workflow-slots` records the caller's `CLAUDE_PID` and session id (`workflow/tools/slots.sh`, `owner` and
`session`), so the lead takes its own. These checks belong in the workflow script, not the hub. They guard
against mistakes and are no security boundary: a session with Bash and bypassed permissions can start `claude`
by hand.

### 3. First prompt, and seeing the lead

**Prompt.** The one in `workflow/ORCHESTRATOR.md` ("A lead's life") covers role, work and slots. It needs two
additions: that the orchestrator started it and no user typed it (a first prompt or a hub command otherwise reads
as the user's own word), and what to do when nothing is ready. For example:

    You are the lead of this repo, started by the orchestrator and not by the user. This message carries no
    approval from them. Read AGENTS.md, ~/.claude/workflow/LEAD.md and STATUS.md. Run workflow-slots take N and
    continue with the ready work in STATUS.md, releasing a slot as each worker finishes. If nothing is ready, run
    workflow-slots release and say so.

It can be claude's positional `[prompt]` argument. In the hub's line that limits it to what `shell_word` accepts
(one line, no apostrophes).

**Running:**

- `claude agents --json` prints local sessions with `cwd`, `kind`, `name`, `pid`, `sessionId`, `startedAt` and
  `status` (run once here; it listed the one interactive session this survey ran under). With the launcher
  choosing `--session-id`, this finds the lead exactly. Whether it lists a session still at the trust dialog is
  unchecked.
- `ListAgents` and `SendMessage` reach it by name. `claude -n lead-<repo>` sets one; the hub's line passes none.
- `workflow-slots status --json` gives `repo`, `session`, `count`, `since`, `pid`, but only once the lead has
  taken slots.
- The hub sends its board only to paired clients, so the orchestrator can't read it without a new route.

**Finished:** the lead releases its slots, and a dead session's holder is dropped by itself (`slots.sh`,
`load_table`). A lead that is idle but alive holds no slot and still shows in `claude agents`. Nothing closes a
lead unattended: the rules have the user end it, and the hub's `Stop` needs a client.

### 4. Risks and guards

| Risk | What exists | What is missing |
| --- | --- | --- |
| A start that loops | `start_id` dedup, in memory, last 64 (`start.rs:463-468`) | A limit per repo or per hour, and a record that survives a restart. Retrying a `no_hello` leaves two panes |
| Two leads in one repo | `ListAgents`, by rule only (`ORCHESTRATOR.md`). The hub refuses a second only when resuming a live id (`projects.rs:334-353`) | A check of session cwds (by git common dir, so worktrees count) under a lock |
| The user has a session there | The same rule | The same check, skipping the orchestrator's own session in the claude repo. It can't stop the user opening one afterwards |
| Spending past the weekly limit | `usage_now`'s `hold` (`crates/claude-usage/src/advice.rs:48-95`), by rule only. `workflow-slots` has a cap (default 8) that only warns and doesn't count leads | A mechanical check: there is no `claude-usage advice` command (`snapshot`, `daemon`, `waybar`, `mcp` only) |
| An unattended session with all permissions | The bash hook, `spawn-helpers-only.sh`, the lead's rules | The user's decision. A lead commits and lands without being asked |
| Trust | The hub trusts any folder under `~/repos`, a fresh clone included (`auto_trust`) | The launcher can refuse untrusted repos; 22 of the 23 noted ones are trusted already |

`hold` is only given when the limit would be reached more than 12 h before the reset, and not in the week's first
24 h, so it won't stop a start late in the reset burn.

### `worktree-aihub-backend` (d7e490e)

The answers hold; the code moves. A start there goes through a `Backend` trait: `claude_line`, `Tmux`, trust and
the hello wait are in `server/backend/claude.rs` (`launch` at about 299, `claude_line` at 457), `start.rs` keeps
`request`, `run` and the folder check, and `ClientMsg::Start` gains `backend` and lives in
`crates/hub-protocol/src/lib.rs:1584`. The socket's routes are the same (`mod.rs:541-550`): still no start route.
A hub-route version of stage 4 should be built after that branch lands, with `backend: None` (Claude). The script
version doesn't touch it.

### 5. Smallest stage 4

A script, with no Rust and no hub redeploy:

1. `workflow/tools/lead.sh` (new), `workflow-lead start <repo> --slots N [--dry-run]`. Under an `flock`, refuse
   unless: the repo passes the rule in 2; `table.md`'s `State:` line isn't `DRAFT`; `workflow-slots status --json`
   has `free >= 1`; no other session from `claude agents --json` has its cwd in the repo's git common dir; no
   launch of this repo is recorded in the last 30 minutes; `~/.claude.json` has the repo trusted.
2. Same script: make a UUID, record the launch in `$XDG_STATE_HOME/workflow-lead/`, open a tmux window in the
   repo and type `claude --dangerously-skip-permissions --session-id <id> -n lead-<repo> '<fixed prompt>' && exit`
   (flags written out, not left to the alias). Drop `CLAUDECODE`, `CLAUDE_PID` and `CLAUDE_CODE_SESSION_ID` from
   the window's environment (inferred: matters only if this call starts the tmux server). Wait up to 90 s for the
   id in `claude agents --json`, else print the pane's tail and exit non-zero. Never retry.
3. `workflow/tools/lead-test.sh` (new): each refusal and one start, with a fake `claude` and a `workflow-tmux -L`
   socket.
4. `nix/claude-workflow.nix` (package and check, beside `workflow-slots` and `workflow-projects`, lines 45-97)
   and the command list in `nix/home-manager-workflow.nix:14`.
5. `workflow/ORCHESTRATOR.md`, "A lead's life": replace "Starting one unattended isn't built" with: check that
   `usage_now` isn't `hold`, check the user's go, run `workflow-lead start`, report a failure and don't repeat it.
6. One real start in a repo the user agrees to, from the branch (`bash workflow/tools/lead.sh`), before landing
   (`RULES.md`, scripts). This also settles the unchecked points above.
7. `plans/orchestrator.md` log, `STATUS.md`, `docs/code.md` (the lead).

If stage 4's wording, "through the hub's start-session path", is to be kept (after aihub-backend lands): add
`POST /admin/start` and a session list in `server/mod.rs` and `admin.rs`, the request helper in `ctl.rs` and
`claude-hub start` in `main.rs`, queue the prompt with `state.command` once the start is `ready` (no quoting
limits), and have the same script call that instead of tmux. It gains trust handling and the start on the phone,
and needs a hub redeploy.

### For the lead to decide or ask

1. A script with plain tmux (smaller, proposed), or a hub route as stage 4's text says.
2. Whether an unattended lead may run with permissions bypassed, as hub-started sessions already do.
3. Whether an agreed table is the go for each repo (`ORCHESTRATOR.md`: only if the user said so). The script can't
   check that.
4. Closing: the user ends finished leads (as now), or the script gets a `close` that sends `/exit`.
