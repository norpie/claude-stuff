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
