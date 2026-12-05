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
worktree. Screenshots in a `briefs/done/git-s2-app/` folder.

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
   `flock /tmp/note20.lock` per run. The exit's walk; screenshots to `briefs/done/git-s2-app/`.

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

### Step 3 (coder)

`a0d9bc4`: `ui/git.js` (the `Git` module: routes `#git`/`#gc`/`#gd`, the log with the uncommitted card,
the commit and diff screens, the swipes, pull to refresh, paging), screens in `index.html`, `#t-git` in
the transcript bar, `style.css`, `app.js` calling `Git.routed`. 738 pass, lint clean, `node --check`
clean, APK built (coder's run). Reviewed on the phone (below). Its choices: screens `.gscreen` each with
its own `.g-scroll`; the swipes on `#session .t-body` (left) and `#gl-scroll` (right), 24 px edge skip;
lane spacing min(14, 30 % of the width / widest); HEAD's commit a hollow ring; diffs wrap by default.

### Phone run 1, 03:43 to 03:50 (Note20, APK of `a0d9bc4`)

Temp hub `/tmp/gstwo` (the coder's debug `claude-hub` of `6c6bcfb`, copied to `bin/hub`;
`127.0.0.1:47983` through `adb reverse`, own socket `mod.sock`, state dir, config, machine `gs2box`; log
`hub.log`). Test repo `/tmp/gstwo/root/proj` from `tools/mkrepo.sh`: 242 commits on `main` (230 "Step"
commits), branches `feature` (merged `--no-ff`), `fix` and `feature-two` (unmerged), tags `v0.1` and
`v0.2` (annotated), a bare `origin` with `main` pushed and two commits ahead, a staged `src/main.rs`, an
unstaged `LATER.md`, an untracked `untracked.txt`. A haiku session in my tmux (`tmux-me.sock`) in it with
this worktree's mod, user's mod off; it ran a `general-purpose` agent with `isolation: worktree` that
committed `14a2846` "Note the agent in the README" on `worktree-agent-a41b0f509b6cb31c3` and left
`AGENT-NOTES.txt` untracked. The Note20's app data had been cleared by an earlier run: paired by typing the
payload. Read first: `screen_off_timeout` 600000, `zen_mode` 1 (neither changed). Screenshots
`/tmp/gstwo/shots/NN-*.png`.

- **The way in** (`08`): the transcript bar shows the branch button beside the bell (hub has `git`).
- **Swipe left from the chat** (`10`): opened the log; the hub ran status then log (12 ms each). Title
  `main`, under it `proj · gs2box`; the uncommitted card: `main`, `origin/main ↑2`, Staged `M src/main.rs
  +1 −1`, Unstaged `M LATER.md +1 −0`, Untracked `? untracked.txt +2 −0`. Rows: labels per kind
  (`main` filled as current, `origin/main` dashed, tags outlined in amber, branches outlined), subject,
  short id, author, age; HEAD's commit a ring; lanes for `feature-two`, `fix`, the merge.
- **Lane flaw**: at the merge, its first parent (`558599f`) was already awaited by `fix`'s lane on the
  right, so main's line moved over into that lane (and its colour) and `feature` took column 0: main's
  history changed column and colour below the merge. Fixed in `6e2a03c`: a first parent awaited further
  right is pulled into the node's column and the other lane bends into it (test
  `a_merge_keeps_its_first_parent_in_its_column`).
- **Paging** (`11`, `12`): scrolling down asked the second page (`42 commits`), down to "Start the
  project".
- **A commit** (`13`): "Use the greeting in main", `5b63cc2a`, author, date, `M src/main.rs +3 −1`. No
  labels: the hub's commit reply has no refs (fixed in `6e2a03c`: taken from the log's row). Its diff
  (`14`): hunk band, added green, removed red, numbers. Bug: context lines sat two characters right of
  the others, because their class `ctx` is also the context meter's (`.ctx` in `style.css`, `flex: 1;
  justify-content: flex-end`); fixed in `6e2a03c` (`dl-ctx` etc.).
- **Uncommitted diffs** (`16`, `17`): untracked `+line one +line two`; staged `src/main.rs` world →
  phone.
- **Swipe right on the log** (`18`): back to the chat.
- **An agent's worktree** (`19`, `20`): "Open its transcript" then swipe left: title
  `worktree-agent-a41b0f509b6cb31c3`, under it `proj · general-purpose · gs2box`, its branch current and
  filled with the ring on `14a2846`, Untracked `AGENT-NOTES.txt +2`; the hub's lines say `agent
  a41b0f50`. Its untracked diff (`21`), its commit (`22`) and the commit's README diff (`23`), the long
  line wrapped. Wrapped lines had their number centred; fixed in `6e2a03c` (top).
- **Wrap toggle** (`24`, `25`): one sideways-scrolling block; rows' backgrounds stopped at the screen's
  width once scrolled; fixed in `6e2a03c` (one inner block as wide as the longest line).
- **Pull to refresh** (`26`): with `PULLED.txt` written into the agent's worktree, a pull at the top
  reloaded status and log (`2 untracked`). Going back to the log from a commit doesn't reload it.

### Fixes and phone run 2, 03:51 to 03:54 (APK of `6e2a03c`)

`6e2a03c` (mine): the lane rule above, diff classes `dl-<kind>`, wrapped lines' number at the top, the
sideways block one width, commit labels from the log's row. Lint clean, 739 tests pass (my run), `node
--check` clean; APK built by the coder from `6e2a03c` (no file under `crates/claude-app` newer).
Installed over the first (pairing kept).

- **Bar button** (`31`): the branch button opened the log. Main stays in column 0 in one colour through
  the merge; `fix` and `feature-two` bend into it above their fork points; the merge row has crossings
  (`fix` and `feature` pass `feature-two`'s lane).
- **Commit labels** (`32`): `feature` on "Use the greeting in main"; `origin/main` and `v0.2` on the
  binary commit (`34`). Context lines aligned (`33`).
- **Binary** (`35`): `logo.bin` listed with a "binary" tag, its diff screen the tag alone.
- **Refresh button** (`36`): with `big.txt` (2500 lines) written, the button reloaded: `big.txt +2500`.
  Its diff (`37`): lines to 1999 and a band "cut at 2000 of 2501 lines" (the hub cuts at 2000 lines; both
  counts include the hunk header).
- **Sideways** (`39`): the README's long line scrolled with every row's background the full width.
- **Refusal** (`41`): after `git worktree remove` of the agent's worktree, its log: "Not a git
  repository" under the title "Repo"; the hub answered `no_repo` to both requests.

Clean-up (03:54): the session `/exit`ed, my tmux server killed, the hub stopped by PID, `adb reverse`
removed, the app's data cleared (`pm clear`: unpaired), `~/.claude/projects/-tmp-gstwo-root-proj`
deleted, the coder's worktree and branch removed. `screen_off_timeout` 600000 and `zen_mode` 1 as read
at the start. The second APK stays installed on the Note20. Logs and all screenshots stay in
`/tmp/gstwo/`; the ones that show each point are in `briefs/done/git-s2-app/`.

### Summary

Exit met on the Note20 against a temp hub: from a session, a swipe (and the bar button) to the log, the
branches drawn (a merge, two unmerged branches, a worktree agent's branch, tags, the tracked remote),
paging to the root, a commit's files and diffs, the uncommitted changes (staged, unstaged, untracked) with
their diffs, pull and button refresh, swipe back; from the agent's transcript, the same for its worktree
and branch; binary, cut and a refusal shown by look.

**For `docs/code.md`** (app section):
- `src/git.rs`: the git page's pure parts: `Graph` (lanes carried across pages; a first parent awaited
  further right is pulled into the node's column), `GraphRow`, `Seg`; `parse_diff` into `DiffLine`s;
  `GitLogView`, `GitDiffView`.
- `src/starts.rs`: + `Want::GitLog`/`GitCommit`/`GitStatus`/`GitDiff`, matched on what the reply echoes
  (a first page's tips whatever they are).
- `src/hubs.rs`: + `git_log` (the one open log: tips, commits held, lanes, an epoch; `more` continues,
  `reset` when it can't), `git_commit`, `git_status`, `git_diff`, `set_git_page` (tests), `git_hub`
  (connected and feature `git`).
- `src/lib.rs`: + commands `git_log`, `git_commit`, `git_status`, `git_diff`.
- `ui/git.js`: the repo page: `#git/<hub>/<session>[/a/<agent>]` the log (uncommitted card, rows with an
  SVG of the lanes, labels by kind, HEAD a ring, paging near the bottom, pull and button refresh),
  `#gc/...` a commit (labels from the log's row, "merge of" links), `#gd/.../<source>/<oid|->/<path>`
  a diff (wrap toggle kept in `localStorage`, cut band, binary tag); the swipes (left on the
  transcript's body to the log, right on the log back to the chat); refusals in words. `index.html`:
  screens `#git-log`, `#git-commit`, `#git-diff`, `#t-git` in the transcript bar.
- `tests/hubs.rs`: + `the_repo_log_commits_status_and_diffs_go_through_the_app`.

**Open**:
- Lanes aren't compacted: a column freed on the left stays empty until a new branch reuses it, so a long
  single line can sit in column 1 (seen before the fix; after it, main stays in column 0 here).
- Going back to the log from a commit or diff doesn't reload it (only opening from the chat, a pull or
  the button do).
- The swipe from the transcript wasn't tried against Android's gesture navigation (the Note20 uses
  buttons); it skips 24 px at each edge.
- Not seen on the phone: `no_folder` (an agent from an older mod), `no_git`, `timeout`; the app's
  "superseded" path (a refresh while a page is out) is in the code, not exercised.
