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

## Findings
