# Brief: can a worktree agent commit in a second repo? (`notes` stage 1)

Role: coder. Files it may touch: `briefs/notes-commit.md` in your worktree, and a scratch repo you create at
`/tmp/notes-commit-test/` (nothing else outside your worktree).

The `notes` milestone moves every repo's working notes into one separate notes repo, so a worker would write
and commit its brief there instead of on its code branch (`briefs/notes-survey.md`, section 3). Whether the
harness lets an agent in a worktree do that is untested. Test it, from your own worktree:

1. `git init /tmp/notes-commit-test` and make a first commit there.
2. With the Write tool, create `/tmp/notes-commit-test/claude/briefs/x.md`; then with Edit change it.
3. Commit it with a plain `git -C /tmp/notes-commit-test commit ...` command; then try `cd` into it and
   commit again in a separate command.
4. Try the same from a worktree of the scratch repo (`git -C /tmp/notes-commit-test worktree add ...`).

For each step write in this brief what happened: allowed, refused (the exact message), or asked for approval.
Commit the brief (`git commit -- briefs/notes-commit.md`, message `docs(notes): test commits from a worktree in
a second repo`). Remove `/tmp/notes-commit-test` at the end with `rm -rf /tmp/notes-commit-test` (literal path).

## Results

Nothing was refused. No approval prompt was seen, but the session ran in bypass permissions mode, so this does
not show whether another permission mode would ask.

| Step | Action | Result |
| --- | --- | --- |
| 1 | `git init /tmp/notes-commit-test` | allowed |
| 1 | `git -C ... commit --allow-empty` (first commit) | allowed; `workflow-bash-hook [commit-paths]` warned about the missing paths (warning only) |
| 2 | Write, then Edit, `/tmp/notes-commit-test/claude/briefs/x.md` | both allowed |
| 3 | `git -C ... add`, then `git -C ... commit -- <path>` | both allowed (`6a1742f`) |
| 3 | `cd /tmp/notes-commit-test` as its own call | allowed, but the next call's `pwd` was the agent's worktree again |
| 3 | `cd /tmp/notes-commit-test && git commit -- <path>` | allowed (`68ee2c4`) |
| 4 | `git -C ... worktree add /tmp/notes-commit-test/wt -b wt` | allowed |
| 4 | Write, then Edit, `wt/claude/briefs/y.md` | both allowed |
| 4 | `git -C .../wt add`, then `git -C .../wt commit -- <path>` | both allowed (`5e92d6f`) |
| 4 | `cd /tmp/notes-commit-test/wt && git commit -- <path>` | allowed (`bf5c39b`) |

A subagent cannot commit in a second repo by running `cd` in one call and `git commit` in the next, because the
directory is reset between calls. It has to use `git -C` or chain the two.

The scratch repo was under `/tmp`; a notes repo elsewhere (for example under the home directory) was not tried.
