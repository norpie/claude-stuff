# Brief: `git` stage 1: reading the session's repo in the hub

Role: worker. Branch: the worktree's own, from `main`. Files it may touch: `crates/claude-hub/`,
`plugins/hub/`, and in `crates/claude-app/` only what the protocol change forces to compile. Another worker
(`briefs/polish-end-logo.md`) is on the app and may make a small hub change for End; if you both need the same
hub file, message the lead. Not `docs/code.md`, `STATUS.md`, `plans/` or other briefs: list what
`docs/code.md` should gain in Findings and the lead adds it.

## The symptom

What has to exist (`plans/git.md` stage 1, decisions 2–7):

- **The folder**: a session's is its `cwd` (the repo it's in); an agent's is its own working folder, which
  the mod has to report (an agent started with `isolation: worktree` works in `.claude/worktrees/<name>` on
  its own branch). Find how the mod can learn an agent's folder (its tool calls' cwd, the agent list, the
  transcript) and carry it in `AgentInfo` or wherever fits.
- **Reading git**, read-only, on a blocking thread, only in a folder a session or agent reported (decision 7):
  - the log: every local branch and HEAD (with the remote branches local ones track), newest first, paged;
    each commit with its parents, refs, author, time and subject, enough for the app to draw lanes;
  - a commit: its message and file list (status, additions, deletions), then one file's diff on request;
  - the working tree: staged, unstaged and untracked files, and each one's diff on request;
  - limits: a page of about 200 commits, a file's diff cut at about 2000 lines (said so), binaries listed
    without a diff, a time limit on each git run.
- **Client messages and replies** for each of these, refused with a reason (`no_repo`, `unknown_session`,
  `too_large`, ...). A feature flag `git` in `HubInfo.features`. Older apps and mods still work.
- **`watch` commands** to drive each one.

Exit: on a temp hub, `watch` pages this repo's log (or a copy of it), reads a commit's file list and a file's
diff, and the uncommitted changes, for a session and for an agent working in a worktree.

## The evidence

`plans/git.md`, `docs/code.md` (hub, mod), `crates/claude-hub/src/server/folders.rs` (`git_state`: how the
hub runs git today), `crates/claude-hub/src/history.rs` and `server/clients.rs` (requests answered on a
blocking thread, two at a time per connection), `briefs/done/queue-s1-hub.md` (the latest protocol change of
this shape).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- Run git only read-only against this repo; test repos (made by the tests or by hand) under `/tmp`. Delete
  test projects' folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

The exit above, with unit tests for the parsing (log with merges and refs, file lists, renames, binaries,
the cut) against repos the tests make, and a wire test in `tests/serve.rs`. Lint and tests pass.

## Steps

Written 03:10 from the code at `0c24304`. Branch: `worktree-agent-a112fc1fd541d7601` (the harness's name for
this worktree). The design, where the decisions are silent:

- **The agent's folder** is `$.agent.list()`'s `cwd` ("the directory it works in: its own (a worktree), else
  the session's", in the mod API's types, `claude-code.d.ts` line 276). The mod sends it as `AgentInfo.cwd`;
  the hub keeps the last one sent (`merge_agent`), so it outlives the agent leaving the list. A session's
  folder is `SessionInfo.cwd` from the hello.
- **Which folder a request reads** (decision 7): the client names a session and optionally an agent, never a
  path. No agent: the session's `cwd`. An agent: its `cwd`; an agent with none (an older mod) is refused
  `no_folder` rather than shown the session's repo, which may be another branch. Unknown session or agent:
  `unknown_session`, `unknown_agent`. The folder isn't a git work tree (or is gone, a removed worktree):
  `no_repo`. Every git run happens at the work tree's top (`git -C <cwd> rev-parse --show-toplevel` first),
  so paths are the top's.
- **Running git** (new `src/server/git.rs`): `std::process::Command` on `git`, stdin null, stdout and stderr
  read on their own threads up to a byte cap (the run is killed past it and the output marked cut), a 10 s
  limit (killed, `timeout`). Env: `GIT_OPTIONAL_LOCKS=0` (`status` doesn't write the index),
  `GIT_TERMINAL_PROMPT=0`, `GIT_LITERAL_PATHSPECS=1`, `LC_ALL=C`. Options before the subcommand:
  `--no-pager -c core.quotepath=off -c color.ui=never -c log.showSignature=false -c core.fsmonitor=false
  -c diff.noprefix=false -c diff.mnemonicPrefix=false -c diff.relative=false`. Diffs take
  `--no-ext-diff --no-textconv --no-color -M --src-prefix=a/ --dst-prefix=b/`. Only read commands:
  `rev-parse`, `for-each-ref`, `log`, `show -s`, `diff`, `status`, `ls-files`. No `git` on PATH: `no_git`.
  A git run that fails otherwise: `git_failed` (its stderr's first line to the hub's stderr).
- **The log** (decision 5). Tips on a first page: HEAD's commit (when it resolves), every `refs/heads/*`, and
  each local branch's upstream that exists, deduplicated. Later pages send the first page's `tips` back with
  `skip`, so a commit made between pages doesn't shift them; a tip that no longer exists: `unknown_commit`
  (the app starts over). `git log --date-order -n <limit+1> --skip=<skip> --format=<fields> <tips> --`
  (children before parents, newest first). `limit` defaults to 200, at most 500. Each commit: `oid`,
  `parents`, `author`, `email`, `time_ms` (author time), `subject`, and `refs`: labels `{name, kind}` with
  kind `branch` (local; `current: true` for the one HEAD is on), `remote` (only a local branch's upstream:
  `origin/main`), `tag` (peeled), `head` (only a detached HEAD, name `HEAD`). From one `for-each-ref` over
  `refs/heads refs/remotes refs/tags` per request. A repo with no commits: an empty page, not an error.
- **A commit**: `git show -s` for parents, author, committer, times and the whole message; its files against
  its first parent (a root commit: against the empty tree, sha1 or sha256 by `rev-parse
  --show-object-format`), from `diff --name-status -z -M` and `diff --numstat -z -M` joined by path. A file:
  `{path, old_path (renames and copies), status (one letter: A M D R C T U), additions, deletions, binary}`
  (numstat's `-`: `binary: true`, counts absent). At most 1000 files, `files_cut` past that. `oid` must be 4
  to 64 hex digits (`bad_request`), resolved with `<oid>^{commit}` (`unknown_commit`).
- **The working tree**: `git status --porcelain=v2 -z --branch --untracked-files=all` gives the branch,
  HEAD, upstream and ahead/behind, and each file's staged and unstaged state (a rename `2` line; a conflict
  `u` line goes under unstaged as `U`); counts from `diff --cached --numstat -z -M` and `diff --numstat -z`.
  Untracked files get their line count read by the hub (a plain file under 1 MB without a NUL in the first
  8 KB; else `binary` or no counts; symlinks not followed). Each list cut at 1000 (`files_cut`).
- **A file's diff**: `source` is `commit` (with `oid`), `staged`, `unstaged` or `untracked`; `path` and, for a
  rename, `old_path`, both as the file lists gave them. A path that is absolute, has a `..` or `.` part, or
  is empty: `bad_request`. Commit: `git diff <base> <oid> -- <old_path> <path>`; staged: `git diff --cached
  -- ...`; unstaged: `git diff -- ...`; untracked: first `git ls-files --others --exclude-standard -z --
  <path>` must list exactly it (else `not_found`), then `git diff --no-index -- /dev/null <path>` (exit 1 is
  its normal answer). The text is the unified diff from the first `@@` on (headers dropped; the app has the
  paths), cut at 2000 lines or 512 KB (`cut: true`, `lines` the full count when known). A binary diff
  (`Binary files ... differ`, or `GIT binary patch`): `binary: true`, no text. Empty diff: empty text.
- **Protocol**: `ClientMsg::GitLog {session_id, agent_id?, skip (default 0), tips (default []), limit?}`,
  `ClientMsg::GitCommit {session_id, agent_id?, oid}`, `ClientMsg::GitStatus {session_id, agent_id?}`,
  `ClientMsg::GitDiff(GitDiffRef {session_id, agent_id?, source, oid?, path, old_path?})`; answered to the
  sender alone by `ServerMsg::GitLog(GitLogPage)`, `GitCommit(GitCommitInfo)`, `GitStatus(GitStatusInfo)`,
  `GitDiff(GitDiffText)`, each echoing the request and carrying `reason: Option<String>` (`bad_request`,
  `unknown_session`, `unknown_agent`, `no_folder`, `no_repo`, `no_git`, `unknown_commit`, `not_found`,
  `timeout`, `too_large`, `git_failed`). Every reply also carries `folder` (the work tree's top read, for the
  header) when known. `HubInfo.features` gains `git`. An older app never sends these; an older hub ignores
  them (the app checks the feature). Older mods: `no_folder` for agents.
- **Load**: each request on a blocking thread through `Later::blocking`, so at most two per connection
  (`HISTORY_READS`). A line on the hub's stderr per request (what, how many, ms), as history does.
- **Mod 0.11.0**: `convertAgent` adds `cwd: a.cwd ?? null`, and the sweep's key includes `a.cwd`.

1. **Protocol and the mod.** In `protocol.rs`: `AgentInfo.cwd: Option<String>` (default, skipped when none);
   the four client messages, `GitDiffRef`, `GitDiffSource {Commit, Staged, Unstaged, Untracked}`
   (snake_case), the four replies and their types (`GitLogPage {session_id, agent_id, skip, tips, folder,
   head: Option<GitHead {branch: Option<String>, oid: Option<String>}>, commits: Vec<GitCommit>, more,
   reason}`; `GitCommit {oid, parents, author, email, time_ms, subject, refs: Vec<GitRefLabel>}`;
   `GitRefLabel {name, kind: GitRefKind {Branch, Remote, Tag, Head, #[serde(other)] Other}, current: bool
   (default, skipped when false)}`; `GitCommitInfo {session_id, agent_id, oid, folder, commit:
   Option<GitCommit>, committer, committer_time_ms, message, files: Vec<GitFile>, files_cut, reason}`;
   `GitFile {path, old_path, status, additions: Option<u32>, deletions: Option<u32>, binary}`;
   `GitStatusInfo {session_id, agent_id, folder, branch, oid, upstream, ahead, behind, staged, unstaged,
   untracked: Vec<GitFile>, files_cut, reason}`; `GitDiffText {diff: GitDiffRef, folder, text, lines: u32,
   cut, binary, reason}`), optional fields defaulted and skipped when empty. Only what compiling forces
   elsewhere (exhaustive matches in `client.rs`, `watch.rs`, `server/clients.rs` with the new messages
   ignored for now; `AgentInfo` literals in `state.rs`, `watch.rs`, `crates/claude-app/src/{board,
   transcript}.rs`); `merge_agent` keeps `new.cwd.or(old)`. Mod: `plugins/hub/hooks/register.ts` as above,
   `MOD_VERSION` 0.11.0. Tests in `protocol.rs`: a round trip of each new message and reply; an `AgentInfo`
   without `cwd` parses; an unknown ref kind reads as `Other`; in `state.rs`, an agent event without `cwd`
   keeps the earlier one. Files: `crates/claude-hub/src/{protocol,state,client,watch}.rs`,
   `crates/claude-hub/src/server/clients.rs`, `crates/claude-app/src/{board,transcript}.rs` (literals only),
   `plugins/hub/hooks/register.ts`. Check: lint, all tests.
2. **Reading git.** New `crates/claude-hub/src/server/git.rs` (`pub mod git` in `server/mod.rs`), no
   protocol plumbing yet: `run(dir, args, cap) -> Result<Output, GitError>` (the runner above, with
   `Output {stdout: Vec<u8>, cut: bool, status}`), `top(cwd) -> Result<PathBuf, GitError>`, `log(top, tips:
   &[String], skip, limit)` (tips empty: the first page's), `commit(top, oid)`, `status(top)`, `diff(top,
   &GitDiffRef)`, returning the protocol's types (the echoed request fields left blank, filled in by step 3);
   parsers as pure functions over bytes (`parse_log`, `parse_refs`, `parse_name_status`, `parse_numstat`,
   `parse_status_v2`, `cut_diff`) so they test without git. `GitError::as_str` gives the reasons above.
   Tests with repos the tests make under a temp dir (git run with `GIT_CONFIG_GLOBAL=/dev/null`,
   `GIT_CONFIG_NOSYSTEM=1`, fixed author and dates): a merge (two parents, both branches' commits, children
   before parents), refs on commits (current branch, another branch, a tag, an upstream remote branch made
   by `update-ref` + `branch --set-upstream-to`, an untracked remote ref left out), a detached HEAD, paging
   (`skip` with the first page's tips, `more`, a commit made between pages doesn't shift page two), an empty
   repo, a commit's file list with an add, a modify, a delete, a rename and a binary, a root commit's files,
   the working tree (staged, unstaged, both, untracked with its line count, a rename staged), a diff of each
   source, the cut at 2000 lines, a binary diff, a `..` path and an untracked path that is really tracked
   refused, a worktree (`git worktree add`) read as its own branch, a folder outside git `no_repo`. Files:
   `crates/claude-hub/src/server/{git,mod}.rs`. Check: lint, all tests.
3. **Serving it.** In `server/clients.rs`: the four messages through `Later::blocking`, the folder chosen
   as above from `sh.state()` (the lock held only to copy the cwd), a stderr line each; `HubInfo.features`
   gains `git` (where the others are set). A wire test in `tests/serve.rs`: a temp repo with a commit and a
   worktree, a mod hello whose cwd is the repo, an agent event whose `cwd` is the worktree, another without
   `cwd`; the client asks the log (session and agent: each sees its own branch as `current`), a commit's
   files, a diff, the status, and gets `unknown_session`, `unknown_agent`, `no_folder`, `no_repo` (a session
   whose cwd is a plain temp dir) and `bad_request` (a `..` path); the `git` feature in `Welcome`. Files:
   `crates/claude-hub/src/server/clients.rs`, `server/mod.rs` (the feature), `tests/serve.rs`. Check: lint,
   all tests.
4. **`watch`.** In `watch.rs`: `git-log <session> [<agent>|main] [more]` (`more` asks the next page with
   the last page's tips and skip, kept per session and agent), `git-commit <session> <agent>|main <oid>`,
   `git-status <session> [<agent>|main]`, `git-diff <session> <agent>|main <oid>|staged|unstaged|untracked
   <path> [<old_path>]`; `lines()` for the four replies: a log as one line per commit (`<oid 10> <parents'
   7> <date> <author> <refs> <subject>`, the head and `more` on a header line), a commit's header and one
   line per file (`M +3 -1 path`, `R old -> new`, `binary`), the status's branch line and its three lists, a
   diff's text with a `cut at 2000 of N lines` or `binary` line; a refusal as `git <what> refused:
   <reason>`. Tests of the parsing of each command and of `lines()` for each reply and a refusal. Files:
   `crates/claude-hub/src/watch.rs`. Check: lint, all tests.
5. **Live** (me): a temp hub, a test session in a copy of this repo under `/tmp` with this worktree's mod
   (user's mod off), an agent started there with `isolation: worktree` making an uncommitted change; `watch`
   pages the log (and `more`), reads a commit's files and a diff, and the status and an uncommitted diff, for
   the session and for the agent. Findings below. Check: the exit.

Who builds: steps 1–4 write code, so a `coder` builds them, one step at a time in its own worktree; step 5
(the live run) stays with me.

## Findings

### Steps built (coder, reviewed by me)

- **Step 1** `29a2caf`: protocol types, `AgentInfo.cwd` (kept by `merge_agent`), mod 0.11.0 sending
  `$.agent.list()`'s `cwd`. 693 tests pass.
- **Step 2** `43ef25c`: `server/git.rs` (runner, `top`, `log`, `commit`, `status`, `diff`, pure parsers), 25
  tests against repos the tests make (merges, refs, detached HEAD, paging across a new commit, empty repo,
  renames, binaries, root commits also in a sha256 repo, worktree, the cut, refused paths). Byte caps the
  spec left open: log 4 MB (`too_large`), file lists 16 MB (`files_cut`), a diff run 4 MB, a message 1 MB.
  An untracked file's line count is `additions` with status `A`. The 10 s timeout path isn't exercised by a
  test. Checked by hand: `git diff --no-index` shows an untracked symlink as its target's path, not the
  file it points to, so a symlink can't read outside the repo.
- **Step 3** `d6c2cb7`: the four messages on blocking threads, `State::git_folder` (a small addition to
  `state.rs` the step didn't list: copies the cwd under the lock), feature `git`, wire test
  `git_requests_read_the_sessions_and_the_agents_own_repo`. 719 tests pass. A session's first log page also
  shows a worktree agent's branch commits, since the tips are every local branch (decision 5).
- **Step 4** `6c67319`: `watch` commands `git-log <session> [<agent>|main] [more]`, `git-commit`,
  `git-status`, `git-diff` and their output lines. 722 tests pass. Paths with spaces can't be typed in
  `git-diff` (arguments split on whitespace). `more` needs the first page's reply to have arrived.

Final check on `6c67319`: lint clean, 722 tests pass (my run, 03:26).

### Live run, 03:20 to 03:24 (Claude Code in tmux, haiku, acceptEdits)

Temp hub in `/tmp/gsone` (debug build of `6c67319`, 127.0.0.1:47981, own socket, state dir and tmux server;
the folder isn't named `git-…` because the worktree guard refuses shell commands with a path containing
`git`), `watch` paired as `w1`, a session started through the hub in `/tmp/gsone/root/proj` (a clone of this
repo at `9a5fd9d`, origin tracked) with this worktree's mod 0.11.0, user's mod off. The session ran a
`general-purpose` agent with `isolation: worktree` that wrote `NOTES-agent.txt` and appended to `README.md`.

- **Agent's folder.** The mod's agent event carried `cwd`
  `/tmp/gsone/root/proj/.claude/worktrees/agent-a1528dddda7b3453e`: `$.agent.list()`'s `cwd` is the
  worktree, as the types say.
- **Status.** Agent: branch `worktree-agent-a1528dddda7b3453e`, `M +1 -0 README.md` unstaged, `A +2
  NOTES-agent.txt` untracked. Session: `main`, upstream `origin/main +0 -0`, clean. 49 ms each.
- **Uncommitted diffs.** The agent's `README.md` (unstaged, the `+gamma` hunk) and `NOTES-agent.txt`
  (untracked, `+alpha +beta`). `../../../../etc/hostname` refused `bad_request`; `README.md` as untracked
  refused `not_found`.
- **Log.** Session: 200 commits, `more`; the second page started at `af2419e`, the commit `git log
  --date-order --skip=200` gives. 14–17 ms a page. After a commit made by hand on the agent's branch: the
  agent's log shows it first with `*worktree-agent-…` (current), the session's shows it as a plain branch and
  `main` as current; `main, origin/main` labelled on `9a5fd9d`.
- **Commit.** `0c24304`: six files with status and counts, the message; `plans/git.md`'s diff (47 lines,
  added). `nothex` refused `bad_request`.
- **Gone worktree.** After `git worktree remove` in the copy: the agent's log and status refused `no_repo`.
- **Not checked live**: older peers (an older app never sends the messages; an older mod's agents get
  `no_folder`, covered by the wire test), the 10 s timeout, a merge (unit tests cover merges; this repo's
  history has none).

Everything started was stopped by PID (hub, watch, the fifo writer), the session `/exit`ed, the test tmux
server killed, `~/.claude/projects/-tmp-gsone-root-proj` deleted. `/tmp/gsone` holds the logs.

### For `docs/code.md`

- `protocol.rs`: `AgentInfo.cwd` (the agent's own folder, a worktree's when it has one); the git messages:
  `ClientMsg::GitLog`/`GitCommit`/`GitStatus`/`GitDiff(GitDiffRef)` answered by `ServerMsg::GitLog(GitLogPage)`,
  `GitCommit(GitCommitInfo)`, `GitStatus(GitStatusInfo)`, `GitDiff(GitDiffText)`; `GitCommit`, `GitRefLabel`
  (`GitRefKind`), `GitHead`, `GitFile`, `GitDiffSource`. Feature `git`.
- `state.rs`: `merge_agent` keeps an agent's last `cwd`; `git_folder` (the session's or agent's cwd, or
  `unknown_session`/`unknown_agent`/`no_folder`).
- New `src/server/git.rs`: read-only git: `run` (byte cap, 10 s limit, `GIT_OPTIONAL_LOCKS=0`, literal
  pathspecs, config overrides), `top`, `log` (tips: HEAD, local branches and their upstreams; later pages
  from the first page's tips and `skip`), `commit` (files against the first parent or the empty tree),
  `status` (porcelain v2; untracked line counts read by the hub), `diff` (commit, staged, unstaged, untracked
  after an `ls-files` check; cut at 2000 lines or 512 KB); pure parsers `parse_log`, `parse_refs`,
  `parse_show`, `parse_name_status`, `parse_numstat`, `parse_status_v2`, `cut_diff`.
- `server/clients.rs`: the four git messages on blocking threads (`git_read`: folder from the state, then
  `git::top`), a stderr line each.
- `watch.rs`: `git-log <session> [<agent>|main] [more]`, `git-commit <session> <agent>|main <oid>`,
  `git-status <session> [<agent>|main]`, `git-diff <session> <agent>|main <oid>|staged|unstaged|untracked
  <path> [<old_path>]`.
- `tests/serve.rs`: `git_requests_read_the_sessions_and_the_agents_own_repo`.
- Mod 0.11.0: each agent's `cwd` from `$.agent.list()`.

### For stage 2 (the app)

- Check `git` in `HubInfo.features` before offering the page. Requests are answered to the sender alone and
  echo `session_id`/`agent_id` (and `skip`, `tips`, or the whole `GitDiffRef`), so replies can be matched.
- The log: the first page with `tips` empty; each later page sends the first page's `tips` back with `skip`
  = commits held so far. `unknown_commit` on a later page means a tip vanished: start over. Commits come
  children before parents (`--date-order`), with all `parents`, so lanes can be laid out page by page.
  Labels: `branch` (`current` for HEAD's), `remote` (only tracked upstreams), `tag`, `head` (detached).
- An agent from an older mod is `no_folder`; a worktree removed after the agent ended is `no_repo`. A
  session's log includes its worktree agents' branches (every local branch is a tip).
- Diffs are the text from the first `@@` on (no headers); `cut` with `lines` the full count, or `binary`.
  An untracked file's line count is `additions`.
- Each request runs git once to a few times, 10–50 ms on this repo; at most two per connection at once,
  more wait.

## What is still open

- The 10 s time limit is in the code but no test or run has hit it.
- `watch git-diff` can't name a path with spaces.
