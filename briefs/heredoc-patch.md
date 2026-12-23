# Brief: patch Claude Code's worktree guard to let safe heredocs through (`patch`)

Role: worker. Branch: `worktree-heredoc-patch` from `main`. Files it may touch: `nix/claude-code-patched.nix`,
`nix/claude-code-patches/` (README's patch list), `briefs/heredoc-patch.md`.

## Where it stands

Not started (04:20).

## What has to exist

Read `briefs/heredoc-refusals.md` whole (the survey, with fragments A, B and C), then
`nix/claude-code-patches/README.md`.

1. Add patches A (the `&& cat > f <<` end-index bug), B (whole-command checks skip quoted heredoc bodies) and
   C (length limit 10,000 → 50,000) to `nix/claude-code-patched.nix`, each its own entry with its count, so any
   one can be dropped. Build `.#claude-code-patched` through `workflow-lock --build`.
2. Check with the built binary (not the installed `claude`): a session from it, with its own config dir if
   needed so it doesn't touch the user's sessions, starts a worktree subagent that runs each refused shape
   from the survey (a `{'` body, `cd x && cat > f <<'EOF'`, a command over 10,000 chars) and the survey's
   adversarial cases (`echo {'a','b'}`, a body followed by `git {'pu','sh'}`), which must still be refused.
   Record each outcome here. If the stock binary is cheap to run the same way, show the before as well.
3. Keep B separate in the report: the user decides whether it ships.

The installed Claude Code changes only when the user rebuilds and switches; say so in the report.

## Findings
