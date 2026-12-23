# Brief: patch Claude Code's worktree guard to let safe heredocs through (`patch`)

Role: worker. Branch: `worktree-heredoc-patch` from `main`. Files it may touch: `nix/claude-code-patched.nix`,
`nix/claude-code-patches/` (README's patch list), `briefs/heredoc-patch.md`.

## Where it stands

Started 03:56. See Steps for progress, Findings for results.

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

## Steps

1. **Probe B in the survey's scratch copy** (`/tmp/heredoc-survey/m123`, no repo files but this brief): heredocs
   nested in `$(…)`, backticks, groups and functions, with multi-byte text before them. B blanks by the parse
   tree's byte offsets, so an offset that is wrong there would blank live code. Ends when each blanked range is
   shown to be exactly the body, or B is corrected.
2. **Add A, B, C** (`nix/claude-code-patched.nix`, `nix/claude-code-patches/README.md`): entries `hoist-and`,
   `hoist-pipe`, `hoist-not`, `mask-quoted-bodies`, `parse-length`, count 1 each. Ends with
   `.#claude-code-patched` building through `workflow-lock --build`.
3. **Live check** (this brief only): the built binary, then the installed one, each run a worktree-isolated
   subagent over the same command list in a scratch repo. Ends with a before/after table here.

Who builds: me. The code is five entries whose fragments the survey already wrote; the rest is runs.

## Findings
