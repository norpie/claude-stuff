# Brief: `git` stage 2: the session's repo in the app

Role: worker. Branch: the worktree's own, from `main`. Files it may touch: `crates/claude-app/` (Rust, `ui/`,
and `gen/android/` only if a swipe needs it), and in `crates/claude-hub/` only small fixes the app finds (say
so in Findings). Not `docs/code.md`, `STATUS.md`, `plans/` or other briefs: list what `docs/code.md` should
gain in Findings and the lead adds it.

## The symptom

What has to exist (`plans/git.md` stage 2, decisions 1–6):

- **A page swiped to from the chat**: from a session's transcript, a swipe (left) opens the repo view of the
  session's folder; from an agent's transcript, of that agent's folder (its worktree and branch). Swiping
  back returns to the chat. Offered only when the hub has feature `git`. Android's back works as for the
  other screens.
- **The log as a tree**: commits newest first, with lanes for branches and merges drawn (a graph column like
  `git log --graph`, laid out from each commit's parents), each row the subject, short id, labels (branch,
  current, remote, tag, head) and age. More pages on scrolling down (the hub's `tips` and `skip`).
- **A commit**: its message and file list (status, additions, deletions); a file opens its diff, coloured
  (added, removed, hunk headers), with long lines scrolling sideways or wrapping (pick what reads best on the
  phone), and "cut" or "binary" shown by look.
- **Uncommitted changes**: a section at the top of the log (staged, unstaged, untracked), each file's diff on
  opening it. Refreshed when the page opens and on a pull or a button.
- Refusals (`no_repo`, `no_folder`, `unknown_commit`, ...) shown plainly. No hint prose (`plans/polish.md`
  decision 2): states by look.

Exit (the plan's): on the Note20 against a temp hub, from a session the user swipes to the log, follows the
branches, and reads a commit's diff and the uncommitted changes; from an agent's transcript, the same for its
worktree. Screenshots in a `briefs/git-s2-app/` folder.

## The evidence

`plans/git.md`, `briefs/done/git-s1-hub.md` (the hub side: the messages, "For stage 2 (the app)", the `watch`
commands for driving a temp hub), `docs/code.md` (the app), `briefs/done/queue-s2-app.md` (the last app
stage: swipe rows, screens by URL hash, how it was checked on the Note20).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- A test repo under `/tmp` with branches, a merge, a tag, staged, unstaged and untracked changes, and an agent
  working in a worktree of it.
- **The Note20** only (`ANDROID_SERIAL=R5CN807MWEY`), each check under `flock /tmp/note20.lock`, given back
  between runs. Never the S24. Read a device setting before changing it and set it back at the end.
- Delete test projects' folders in `~/.claude/projects/` at the end (literal paths).

## What a good answer looks like

The exit above, with unit tests for the lane layout (branches, merges, a page boundary through a merge),
the request and reply matching, and paging. Lint and tests pass.

## Steps

Written 03:30 from the code at `6795bb5`. Branch: `worktree-agent-a13dfdbd78809054b`. The design, where the
brief and decisions are silent:

- **Rust lays out the graph, the page draws it.** The lanes are computed in a pure module (`src/git.rs`) so
  they are unit-tested; the app holds the one open log (its tips, the commits held and the lane state), so a
  later page continues the lanes where the last one stopped. Status, commit and diff replies go to the page
  as the hub sent them, the diff text split into typed lines.
- **Lanes.** State: `lanes: Vec<Option<Lane{oid, color}>>` (what each column waits for) and a colour
  counter. For each commit C in order: its column is the first lane waiting for C, else the first free
  slot, else a new column at the end (a tip: a new colour). Top half: every lane waiting for C draws
  `[j, col]` (colour of lane j), every other lane passes straight `[j, j]`. Then all lanes waiting for C are
  freed. Bottom half: lanes passing through draw `[j, j]`; the first parent: already awaited in lane k:
  `[col, k]` in C's colour, column col freed; else it takes col, `[col, col]`, C's colour. Each other parent:
  already awaited in lane k: `[col, k]` in k's colour; else the first free slot (col counts as free if the
  first parent left it), a new colour, `[col, slot]`. Duplicate parents once. A root frees col. Trailing
  free columns are trimmed. `width` = the highest column a row touches + 1. No compaction of gaps beyond
  reuse.
- **Paging.** First page: `tips` empty, `skip` 0. Next: the first page's `tips`, `skip` = commits held, the
  lane state carried. `unknown_commit` on a later page: start over (the view says `reset`). The page asks
  for more when its list scrolls near the bottom.
- **Screens** (hash routes, Android's back pops them): `#git/<hub>/<session>[/a/<agent>]` the log with the
  uncommitted section on top; `#gc/<hub>/<session>[/a/<agent>]/<oid>` a commit;
  `#gd/<hub>/<session>[/a/<agent>]/<source>/<oid or ->/<path>[/<old path>]` a file's diff (all parts
  `encodeURIComponent`ed).
- **The swipe.** On the transcript's body: a touch that moves left more than 25 % of the width (at least
  80 px) with less vertical travel than half the horizontal, not started inside an element that scrolls
  sideways and not within 24 px of either screen edge (Android's back gesture), opens the log; the body
  follows the finger while it moves and springs back short of that. On the log, the same to the right goes
  back to the chat (`history.back()` when the log was opened from it, else a replace to the chat's route).
  Touch events, passive, so vertical scrolling is untouched. Also a branch-glyph button in the transcript
  bar (`#t-git`, beside the bell), for a tap where a swipe is awkward. Both only when the hub has `git`.
- **Diff lines**: wrapped by default (`white-space: pre-wrap`, `overflow-wrap: anywhere`); a header toggle
  switches to one sideways-scrolling block, remembered in `localStorage`. Added green, removed red, hunk
  headers in the accent colour on a tinted band, a narrow gutter with the line number (new side; old side
  for removals). `cut`: a band at the end "cut at <n> of <lines> lines"; `binary`: a "binary" tag in place
  of the diff.
- **Uncommitted**: a card at the top of the log: the branch with upstream ahead/behind, then Staged,
  Unstaged, Untracked groups (a group shown only when non-empty), each file its status letter (coloured),
  path (old → new for renames) and `+a −d`. Nothing: a muted "clean" tag. Refreshed on opening, on a pull
  (the list at its top, pulled down 70 px) and on the bar's refresh button; the log's first page reloads
  with it.
- **Refusals** in words, one line in place of the content: `no_repo` "Not a git repository", `no_folder`
  "No folder known for this agent", `unknown_session` "The hub doesn't know this session", `unknown_agent`
  "The hub doesn't know this agent", `no_git` "git isn't installed on <machine>", `timeout` "git took too
  long", `too_large` "Too large to show", `unknown_commit` "Commit not found", `not_found` "File not found",
  `git_failed` "git failed", `bad_request` "Bad request", else the code. App errors (offline, no answer) as
  the error text.

1. **Graph and diff lines (pure).** New `crates/claude-app/src/git.rs` (no Tauri, no hub I/O): `Seg {from:
   u16, to: u16, color: u16}`; `GraphRow {oid, short (8 hex), parents, author, time_ms, subject, refs:
   Vec<GitRefLabel>, col, color, up: Vec<Seg>, down: Vec<Seg>, width}` (Serialize); `Graph::default()`,
   `Graph::add(&mut self, &[GitCommit]) -> Vec<GraphRow>` as designed; `DiffKind {Hunk, Add, Del, Ctx,
   Note}`, `DiffLine {kind, text (without the leading `+`/`-`/space), old: Option<u32>, new: Option<u32>}`,
   `parse_diff(&str) -> Vec<DiffLine>` (numbers from each `@@ -a,b +c,d @@` header; `\ No newline` is a
   `Note`; lines before the first `@@` are `Ctx` without numbers). `lib.rs`: the `mod` line. Tests: a
   straight line; a branch and its fork point (two tips, one parent: the second child's line goes into the
   first's lane); a merge (second parent opens a lane, closes at its fork) with segments and colours
   checked; two lanes waiting for one commit; a root; a gap reused; an octopus merge; a page boundary through
   a merge (the same rows from two `add` calls as from one); a parent never seen leaves its lane open; diff
   parsing (numbers across two hunks, additions, removals, the no-newline note). Files:
   `crates/claude-app/src/{git.rs,lib.rs}`. Check: lint, all tests.
2. **Requests through the hub.** `starts.rs`: `Want::GitLog {session_id, agent_id, skip, tips, limit}`,
   `Want::GitCommit {session_id, agent_id, oid}`, `Want::GitStatus {session_id, agent_id}`,
   `Want::GitDiff(GitDiffRef)`, their `msg` and `answered_by` (a reply matches on everything it echoes:
   session, agent, skip, tips, oid, the whole diff ref); unit tests for the matching (a reply for another
   agent, skip, oid or path doesn't answer). `git.rs`: `GitLogView {hub_id, session_id, agent_id, folder,
   head, rows, from, more, reset, reason}`, `GitDiffView {diff: GitDiffRef, lines: Vec<DiffLine>, total:
   u32, cut, binary, reason}`. `hubs.rs`: `git: Mutex<Option<OpenLog>>` (key, tips, held, graph, more),
   `git_page: AtomicU32` (200; `set_git_page(n)` for tests); `git_log(hub, session, agent, more: bool) ->
   GitLogView` (first page or the next as designed; a `more` with no matching open log, or
   `unknown_commit` on one, starts over with `reset`; a reply that comes back after the open log changed is
   an error "superseded"); `git_commit(hub, session, agent, oid) -> GitCommitInfo`, `git_status(hub,
   session, agent) -> GitStatusInfo`, `git_diff(GitDiffRef) -> GitDiffView`; all refuse when the hub lacks
   feature `git` ("<machine>'s hub can't read git; update it"). `lib.rs`: commands `git_log`,
   `git_commit`, `git_status`, `git_diff` (taking the ref's fields flat, as `tool_image` does).
   `tests/hubs.rs`: a real hub, a session whose hello's `cwd` is a temp repo the test makes with `git` (a
   branch, a merge, a tag, a staged, an unstaged and an untracked change): with the page size 3, the first
   page and the next ones until `more` is false, rows in order with the merge's lanes, the labels; a
   commit's files and a file's diff lines; the status's three groups and an untracked file's diff; an
   unknown session's refusal in `reason`. Files: `crates/claude-app/src/{starts.rs,git.rs,hubs.rs,lib.rs}`,
   `crates/claude-app/tests/hubs.rs`. Check: lint, all tests.
3. **The page.** New `ui/git.js` (a `Git` module like `Agents`: `route(key)`, `parse(hash)`,
   `routed(hash)`, the three screens), `ui/index.html` (screens `#git-log`, `#git-commit`, `#git-diff`, the
   script tag, the `#t-git` button), `ui/style.css`, `ui/app.js` (`route()` calls `Git.routed`; the
   transcript head shows `#t-git` when the hub has `git`), the swipe as designed (in `git.js`, on `#session
   .t-body` and the log's list). The log: a bar with back, the branch (or "detached <short>") and under it
   project · machine (· the agent's type for an agent), refresh; the uncommitted card; rows of a fixed
   height: an inline SVG of the row's segments (curved where columns change, a dot at the node, a ring for
   HEAD's commit) at a lane spacing of 14 px shrunk to fit 30 % of the width at the log's widest; then
   labels (branch, current branch filled, remote, tag, head; each its own look) and the subject on one line,
   ellipsed; short id and age under it. "Loading…" while a page is out; more pages near the bottom. A
   commit: subject as title, short id, author, date, labels, the message's body, the files (status, path,
   +/−, binary tag), "more files" when `files_cut`. A diff: the path as title, the source (commit short id,
   staged, unstaged, untracked) under it, the wrap toggle, the lines as designed. Refusals as designed. Each
   screen scrolls in its own element. Files: those. Check: lint, all tests, `node --check` on the scripts,
   the APK builds (`nix develop .#android -c claude-app-apk`).
4. **On the phone (me).** Temp hub `/tmp/gstwo` (own socket, port, state dir, tmux server), a test repo
   under `/tmp` with branches, a merge, a tag and uncommitted changes, a haiku session in it with this
   worktree's mod (user's mod off) that runs an agent with `isolation: worktree`; the Note20 paired, under
   `flock /tmp/note20.lock` per run. The exit's walk; screenshots to `briefs/git-s2-app/`.

Builders: steps 1 to 3 write code, so a `coder` builds them, resumed per step in one worktree; step 4 stays
with me (runs on the phone).

## Findings

### Step 1 (coder)

`c9a1317`: `git.rs` (`Graph::add`, `GraphRow`, `Seg`, `parse_diff`, `DiffLine`), 14 tests, 736 pass, lint
clean (coder's run). Reviewed. Its notes: two lanes never wait for one commit under these rules (a parent
already awaited always joins that lane), so that test checks a lane opened by a second parent instead, and
`a_new_tip_joins_an_awaited_lane` covers a tip into an awaited lane; `\ No newline` is a `Note` without the
`\ `; `Add` has no old number, `Del` no new one.

### Step 2 (coder)

`6c6bcfb`: `Want::GitLog`/`GitCommit`/`GitStatus`/`GitDiff` with matching, `Hubs::git_log` (the open log
with an epoch), `git_commit`, `git_status`, `git_diff`, `set_git_page`, `git_hub` (paired, connected,
feature `git`), `GitLogView.machine`, the four Tauri commands; tests
`git_replies_match_on_everything_they_echo` and `the_repo_log_commits_status_and_diffs_go_through_the_app`
(page size 3: pages until `more` is false equal one big page; the merge's two down segments; a `more` after
another log opened comes back `reset`). 738 pass, lint clean (coder's run). Reviewed. Its choices: a first
page's reply matches whatever tips it names (the request had none); hub refusals come back in `reason`,
app failures (offline, no `git`, no answer, `superseded`) as errors; a continuation checks the epoch and
that `held` equals its `skip`, so a doubled request can't add a page twice; `more` on a finished log
answers empty without asking.
