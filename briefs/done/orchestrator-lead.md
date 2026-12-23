# Brief: `workflow-lead start`, the orchestrator's launcher (`orchestrator` stage 4)

Role: worker. Branch: `worktree-orchestrator-lead`, rebased onto `worktree-notes-layout` (55a67f2, which lands first: it changes the same nix and ORCHESTRATOR.md files). Files it may touch: `workflow/tools/lead.sh` and
`workflow/tools/lead-test.sh` (new), `nix/claude-workflow.nix`, `nix/home-manager-workflow.nix`,
`workflow/ORCHESTRATOR.md`, `claude-config/agents/orchestrator.md` (only if it names the launcher), this brief.
The lead does `plans/orchestrator.md`, `STATUS.md` and `docs/code.md`.

## Where it stands

14:24: steps 1 to 3 are done, and the live start worked. What is left is landing, after `worktree-notes-layout`. Results and
what is open are at the end of Findings.

## The user's choices (12-23, taken as the defaults)

1. A script over plain tmux, no hub change.
2. An unattended lead runs with permissions bypassed (`--dangerously-skip-permissions`, written out in the line).
3. An agreed table is the go only for work a repo has already approved. The table's `State:` line now reads
   `AGREED` (`~/.claude/orchestrator/table.md:3`); the script refuses while it starts with `State: DRAFT`.
4. The user closes finished leads; no `close` subcommand.

## Steps

### 1. The script, its test and the packaging (coder)

Files: `workflow/tools/lead.sh`, `workflow/tools/lead-test.sh`, `nix/claude-workflow.nix`,
`nix/home-manager-workflow.nix` (add `workflow-lead` to the command list; also in the comment atop the package file).
Style of `slots.sh`, `projects.sh` and their tests: `usage`, `die`/`bad_usage` with exit 2, sparse comments.

`workflow-lead start <repo> --slots N [--dry-run]`; `--help`. N is 1 to 999. Exit 0 started (or a dry run with nothing
refused), 1 refused or the start failed, 2 bad usage. Environment, in `--help`:

- `WORKFLOW_LEAD_SOCKET`: a tmux socket name; the window then opens on that server through `workflow-tmux -L <name>`.
  Without it: `env -u TMUX -u TMUX_PANE tmux`, the user's default server.
- `WORKFLOW_LEAD_PROMPT`: replaces the first prompt, for tests.
- `WORKFLOW_LEAD_WAIT_SECONDS`: default 90, must be a number.

At the top, unset every variable whose name starts with `CLAUDE` (`"${!CLAUDE@}"`): a tmux server this call starts would
hand the caller's session id and messaging token to the lead.

**The repo.** Run `workflow-projects`; its lines `new|changed|current  <path>  status ...` are the repos that run the
workflow, so the rule stays in one place. `<repo>` with a `/` in it, or `.`, is a path (compared by `realpath`); otherwise
it is a directory name. No match, or a name that matches several (print them), is a refusal that ends the run at once.
From there on `repo` is the real path. Its base name must match `[A-Za-z0-9._-]+`, else refused at once.

**The checks**, all run and one line printed for each, `ok       <what>` or `refused  <why>`. Any refusal ends with exit
1 and nothing started. A check whose own command fails or gives something unreadable refuses.

1. table: the first `State:` line of `$(workflow-projects --dir)/table.md` starts with `AGREED` (any case). A draft,
   a missing file and a missing line refuse.
2. slots: `workflow-slots status --json` has `free >= 1`. Say so in the line when fewer than N are free.
3. session: no session of `claude agents --json` (an array with `cwd`, `sessionId`, `pid`, `name`) works in the repo. It
   does when the git common dir of its `cwd` is the repo's; when git can't say (the directory is gone), when `cwd` is the
   repo or under it. The caller's own session counts too. Name the session (name, id, pid) in the refusal.
4. launch: the record has no launch of this repo in the last 30 minutes, whether or not it worked; say when it was.
5. trust: `~/.claude.json` has `.projects[<repo>].hasTrustDialogAccepted == true`.

**The line**: `claude --dangerously-skip-permissions --session-id <uuid> -n lead-<name> '<prompt>' && exit`, the UUID
from `/proc/sys/kernel/random/uuid`. The prompt is typed in single quotes into fish or bash, so one holding `'`, `\` or a
control character is bad usage. The default prompt:

    You are the lead of this repo, started by the orchestrator and not by the user. This message carries no approval
    from the user: start only work that STATUS.md and the plans already show as approved. Read AGENTS.md,
    ~/.claude/workflow/LEAD.md and STATUS.md. Run workflow-slots take N, then continue with the ready work, releasing a
    slot as each worker finishes. If nothing is ready, run workflow-slots release and say so.

(one line, N filled in.) `--dry-run` prints the checks, then the line, also when a check refuses, and writes nothing: no
state directory, no lock, no record.

**The start.** Checks and record run under `flock` (30 s wait, then a refusal) on `lock` in
`${XDG_STATE_HOME:-$HOME/.local/state}/workflow-lead/`. When all pass, append `{time, repo, session, slots}` to
`launches.jsonl` there (`time` as `date -u +%FT%TZ`; a line that isn't JSON is skipped when reading), then release the
lock and close its descriptor before tmux runs, since a server started here would inherit it and hold the lock for good.
Open a window named `lead-<name>` in tmux session `__ai_leads__` (the user's session pickers hide `__ai_*__`) with the
repo as its directory, creating the session detached at 200x50 when it isn't there; `-P -F '#{pane_id}'` gives the pane.
Send the line with `send-keys -l`, then `Enter`. Every 2 s, for up to the wait, look for the UUID in `claude agents
--json`; found: print `started lead-<name>: session <uuid>, pane <id>` and exit 0. Not found: on stderr say so, print
the pane's last 15 non-empty lines (or that the pane is gone), leave the pane open, exit 1. Nothing is ever retried.

In the package, `workflow-projects`, `workflow-slots` and `workflow-tmux` become `let` bindings among the script's
`runtimeInputs`; `claude` comes from the caller's `PATH`.

**The test**, `lead-test.sh <workflow-lead>`: own `HOME`, `XDG_RUNTIME_DIR`, `XDG_STATE_HOME`, `TMUX_TMPDIR`, repos and
data directories, `SHELL` set to a bash; never the real ones. A fake `claude` on `PATH` answers `agents --json` from a file and,
when started with `--session-id`, records its arguments and directory and whether any `CLAUDE*` variable but its own
test ones reached it, adds itself to that file and sleeps. Cases: each refusal above, singly, with the record and the
tmux server shown absent after it (session: at the root, in a worktree outside the repo's directory, in a deleted
directory under it; a session in another repo doesn't refuse); an unknown and an ambiguous name; a path argument; a
dry run writes nothing and prints the line; one start with the right directory, arguments and prompt, the caller's
`CLAUDE_CODE_SESSION_ID` absent, the lock free afterwards; a second start refused by the record alone (session list
emptied) and allowed once the record is older than 30 minutes; a claude that never lists itself exits 1 with the
pane's text, `WAIT_SECONDS` small; bad usage exits 2. The exit trap ends the server with `kill-server` and removes
the temp directory.

Check: `workflow-lock --build nix build --no-link -L .#claude-workflow` (shellcheck and all tests run in it). Commits:
`feat(workflow): add workflow-lead to start a repo's lead` for all of it.

### 2. The rules (worker)

`workflow/ORCHESTRATOR.md`, "A lead's life": use the script in place of "isn't built". `claude-config/agents/orchestrator.md`
doesn't name the launcher and stays as it is.

### 3. Live use (worker)

From the built package: `--dry-run` against this repo (must refuse: its lead runs) and two others; then one real
start in a scratch repo under `/tmp/orchestrator-lead/`, with `WORKFLOW_REPOS_DIR` there, `WORKFLOW_LEAD_SOCKET` its own and
`WORKFLOW_LEAD_PROMPT` "Reply with the word ready and stop.". The scratch repo's trust entry goes into
`~/.claude.json` for the run only. Check the session is in `claude agents --json` and answered, end it, remove the repo,
the trust key, its launch record and the server. No session starts in a real repo.

### 4. `workflow-land --check`, then the report (worker)

Who builds: step 1 is a script with its test and goes to one coder; 2 to 4 are a few lines of notes and live runs, so
the worker does them.

## Findings

- `workflow-projects` already holds the rule for which repos run the workflow, moved notes included, so the script reads
  its list instead of repeating the rule.
- The survey would skip the orchestrator's own session in the claude repo. The script doesn't: the session list doesn't
  say which session is the orchestrator, and this brief wants the claude repo refused while its lead runs. The user
  starts the claude repo's lead.
- `workflow-projects`, `workflow-notes` and `workflow-lead` are not on the system's `PATH` until the user switches; until then
  they run from `nix shell .#claude-workflow`.

### Results (12-23, 14:21)

- Dry runs from the built package: claude refused on the lead's session and nothing else; media and coexist passed all
  five checks. No state directory was made.
- Real start in `/tmp/orchestrator-lead/scratch`, on socket `orch-lead`: refused on trust alone before the entry was added,
  then `started lead-scratch`. The session was in `claude agents --json` with its name and id, had taken the prompt and
  answered "ready". No `CLAUDE*` variable of the caller reached it. A second start was refused by both the
  session and the launch record. `/exit` closed the session, the window and the server.
- Removed after: the repo, its trust key (projects 153, 154, 153), the launch record's directory, the socket. The
  transcript stays in `~/.claude/projects/-tmp-orchestrator-lead-scratch/`.

### Open

- `land-test.sh` failed once in the coder's first build of the package and passed on the same tree next time: "the last line
  isn't a verdict matching 'NOT LANDED one (exit 143): stopped.*'", because bash's notice `10072 Killed  sleep "$poll"`
  came after the verdict. This branch doesn't touch `land.sh` or its test. Not looked into.
- Two starts at the same moment while `__ai_leads__` doesn't exist can both try to create it. One fails, and its repo waits
  out the 30 minutes.
- A tmux server started by the script (when the user has none) keeps the package's tools at the front of its `PATH`.
- The 30 s wait for the lock isn't tested, nor whether a session still at the trust dialog is listed: an untrusted repo
  is refused before that.
- The start on the user's default tmux server is only tested with the fake `claude`, on a default socket of the test's own.
