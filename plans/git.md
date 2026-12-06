# Plan: `git`, the session's repo, read-only, in the app (2026-12-05)

PLAN.md's `git`: a page swiped to from a session's chat that shows the git log of the session's project as a
tree (branches and merges drawn), with each commit's diff viewable, and the uncommitted changes. Read-only.

## Where it starts

- The hub knows each session's `cwd`, `repo_root` and `repo_remote` from the mod's hello
  (`crates/claude-hub/src/protocol.rs`); it reads no git itself beyond `folders::git_state` (a folder's branch
  and dirty state for the start screens). An agent's own folder (a worktree) isn't in `AgentInfo`.
- The app's transcript screen has a header with the agent tree and the session's controls; there are no swipes
  between screens yet (the review queue's rows are the only swipe).
- Images and older history pages are already fetched on demand through client messages answered by the hub
  on a blocking thread (`ClientMsg::History`, `ToolImage`): the shape to follow for git.

## Decisions

1. **The exit (user, 2026-12-05).** From a session on the phone, the user swipes to the log, follows the
   branches, and reads a commit's diff and the uncommitted changes; from an agent's transcript, the same for
   its worktree.
2. **Read-only (user, 2026-12-05).** No checkout, commit, fetch or any other change; the hub runs only git
   commands that read.
3. **Uncommitted changes show (user, 2026-12-05)** as well as the log, with their diffs.
4. **The view follows where it's opened (user, 2026-12-05)**: from the lead's chat, the session's folder; from
   an agent's transcript, that agent's own folder (its worktree and branch, when it has one).
5. **Which commits (default, 2026-12-05).** Every local branch and HEAD, newest first, paged (a page of about
   200 commits, more on scrolling down). Remote branches only where a local one tracks them. Stashes left out.
6. **Diffs on demand, with limits (default, 2026-12-05).** A commit's file list first, each file's diff on
   opening it; a file's diff cut at about 2000 lines, binary files listed without a diff.
7. **Only folders the hub was given (default, 2026-12-05).** The hub reads git only in a session's or agent's
   folder as the mod reported it, never a path a client names.

## Stages

1. **Hub** (done). The agent's folder from the mod (cwd, worktree), git reading on a blocking thread
   (log with parents and refs, paged; a commit's files and a file's diff; the working tree's status and its
   diffs), client messages and replies, the limits, `watch` commands. Exit: `watch` pages a real repo's log,
   reads a commit's and an uncommitted diff, for a session and for an agent in a worktree, on a temp hub.
2. **App** (done; the user checked it on the S24 12-06). A page swiped to from the chat (and from an agent's transcript), the commit graph
   with branches and merges drawn, a commit's files and diffs, the uncommitted changes. Exit: the plan's exit,
   on the Note20 against a temp hub; then the user on the S24.

## Left open

Parked at the close; none has come up in use.
- `watch git-diff` can't name a path with spaces; the hub's 10 s limit not hit in a test.
- A new label on a commit that is already a tip doesn't count as a move; a reload keeps the scroll offset, not
  the reader's place.
- The swipe not tried with gesture navigation; `no_folder`, `no_git` and `timeout` not seen on the phone.

## Log

- 2026-12-05 03:15 Plan written from PLAN.md's entry and the user's decisions; 5–7 are defaults.
- 2026-12-05 03:30 Stage 1 landed (`briefs/done/git-s1-hub.md`), 722 tests on `main`: mod 0.11.0 sends each agent's cwd (a worktree agent's is its worktree); `server/git.rs` reads the log (200 a page, parents and labels, later pages by the first page's tips and `skip`), a commit's files, the working tree's status, and one file's diff (cut at 2000 lines or 512 KB, binaries listed); four client messages with refusals; `watch` commands. Checked live on a temp hub with a haiku session and an agent in a worktree. Open: the 10 s limit not hit in a test; `watch git-diff` can't name a path with spaces; a merge seen only in unit tests.
- 2026-12-05 03:31 Stage 2 to a worker (`briefs/git-s2-app.md`).
- 2026-12-05 03:55 Stage 2 landed (`briefs/done/git-s2-app.md`, screenshots in `briefs/done/git-s2-app/`), 739 tests on `main`. Checked on the Note20 against a temp hub with a 242-commit test repo (a merge, branches, tags, a tracked remote, staged, unstaged and untracked changes) and an agent in a worktree: a left swipe on the chat (or `#t-git`) opens the log with lanes drawn, a right swipe goes back; paging to the root; a commit's files and diffs; uncommitted diffs; the agent's worktree and branch; wrap toggle, a binary, a cut diff, pull and button refresh; "Not a git repository" after the worktree went. The first APK's four faults (main's lane jumping at a merge, indented context lines from a clashing `ctx` class, no labels on the commit screen, sideways row colours) fixed and re-checked. Open: empty lanes on the left aren't compacted; going back to the log doesn't reload it; the swipe not tried with gesture navigation; `no_folder`, `no_git` and `timeout` not seen on the phone.
- 2026-12-05 04:25 Follow-ups landed (`briefs/done/queue-git-followups.md`): coming back to the log reloads the uncommitted card, and the log only if HEAD or a tip moved; free lanes close up with a diagonal. Open: a new label on a commit that is already a tip isn't a move; a reload keeps the scroll offset, not the reader's place.
- 2026-12-06 23:20 Closed: the user checked the page on the S24 after the deploy.
