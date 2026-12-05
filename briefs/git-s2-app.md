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

## Findings
