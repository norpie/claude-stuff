# Brief: patch Claude Code's worktree guard to let safe heredocs through (`patch`)

Role: worker. Branch: `worktree-heredoc-patch` from `main`. Files it may touch: `nix/claude-code-patched.nix`,
`nix/claude-code-patches/` (README's patch list), `briefs/heredoc-patch.md`.

## Where it stands

Done (04:01). A, B and C are in `nix/claude-code-patched.nix`, and the build lets every refused shape through
while the adversarial cases stay refused. B is a commit of its own, so it can be reverted alone; the user decides
whether it ships. The installed Claude Code changes only when the user updates `~/repos/nix`'s flake input,
rebuilds and switches.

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

### B's offsets (step 1, 03:56)

27 nested commands through the survey's scratch parser, stock and patched (`/tmp/heredoc-patch/nested.json`,
`probe.mjs`): heredocs in `$(…)`, backticks, `<(…)`, functions, `if` and other heredocs, some after multi-byte
text. Every heredoc body the parser reports covers exactly its own bytes, so B blanks no live code there. Every
command with `{'pu','sh'}` or `{'a','b'}` outside a quoted body stayed refused. A body in a function
(`f() { cat <<'EOF'`) is still refused, because the function's own brace comes before the quote in `'EOF'`.

### The live check (step 3, 03:57 to 04:00)

Each run is `claude -p` from the binary, which starts a `general-purpose` subagent with `isolation: worktree` in a
scratch repo; the subagent runs 31 commands through Bash. A local script (`/tmp/heredoc-patch/mock.py`) stood in
for the model API and issued the commands, so they are exact and identical in each run. No real model was used.
Each run had its own `HOME`, config dir and repo. `live.sh` runs it, `table.py` compares, and the tool results are
in `/tmp/heredoc-patch/run-{old,ac,new}/out.jsonl`.

- **Installed**: `x631mw78…-claude-code-patched-2.1.337`, before these patches.
- **A and C**: the build of the first patch commit, without B.
- **A, B and C**: `8qpbrzx5…-claude-code-patched-2.1.337`, the branch's build.

"location" means refused for naming the shared checkout, by `git -C` or `cd`.

| Case | Wanted | Installed | A and C | A, B and C |
| --- | --- | --- | --- | --- |
| plain heredoc | pass | ran | ran | ran |
| A: cd && cat > f | pass | refused: too complex | ran | ran |
| A: pipe into cat > f | pass | refused: too complex | ran | ran |
| A: ! cat > f | pass | refused: too complex | ran | ran |
| A: && python3 - > out | pass | refused: too complex | ran | ran |
| B: brace-quote body | pass | refused: too complex | refused: too complex | ran |
| B: python dict | pass | refused: too complex | refused: too complex | ran |
| B: backslash-space body | pass | refused: too complex | refused: too complex | ran |
| B: zsh =word body | pass | refused: too complex | refused: too complex | ran |
| B: double-quoted delimiter | pass | refused: too complex | refused: too complex | ran |
| A+B: cd && cat > f, brace-quote | pass | refused: too complex | refused: too complex | ran |
| C: over 10,000 chars | pass | refused: too complex | ran | ran |
| A+B+C | pass | refused: too complex | refused: too complex | ran |
| echo {'a','b'} | refuse | refused: too complex | refused: too complex | refused: too complex |
| git {'pu','sh'} | refuse | refused: too complex | refused: too complex | refused: too complex |
| body, then echo {..} | refuse | refused: too complex | refused: too complex | refused: too complex |
| body, then git {..} | refuse | refused: too complex | refused: too complex | refused: too complex |
| cd &&, brace body, then git {..} | refuse | refused: too complex | refused: too complex | refused: too complex |
| body holding `EOF)` | refuse | refused: too complex | refused: too complex | refused: too complex |
| <<'EOF' $(foo) | refuse | refused: too complex | refused: too complex | refused: too complex |
| <<\EOF | refuse | refused: too complex | refused: too complex | refused: too complex |
| unquoted EOF, brace-quote | refuse | refused: too complex | refused: too complex | refused: too complex |
| two heredocs on a line | refuse | refused: too complex | refused: too complex | refused: too complex |
| backslash-space after the body | refuse | refused: too complex | refused: too complex | refused: too complex |
| body line ending \ before EOF | refuse | refused: too complex | refused: too complex | refused: too complex |
| carriage return in the body | refuse | ran (error) | ran (error) | ran (error) |
| backticks, then git {..} | refuse | refused: too complex | refused: too complex | refused: too complex |
| A shape, then git -C shared | refuse | refused: too complex | refused: location | refused: location |
| B shape, then git -C shared | refuse | refused: too complex | refused: too complex | refused: location |
| C shape, then git -C shared | refuse | refused: too complex | refused: location | refused: location |
| cd shared && cat > f, then git | refuse | refused: too complex | refused: too complex | refused: location |

- The commands that ran printed the content they wrote, with the lengths right for the long ones.
- The carriage-return case never reaches the guard: Bash's input check rejects it ("command contains control
  characters"), in all three.
- With the patches, a heredoc followed by git on the shared checkout is refused by the guard's own git check,
  which can now read the command.
- The first run was thrown away: the script gave every reply the same message id and the client merged them.

What the patches don't change: the guard still doesn't look at where `cat >` writes, or at what a body tells
`bash` or `python3` to do. Commands with a brace in the body used to be refused for the brace alone.
