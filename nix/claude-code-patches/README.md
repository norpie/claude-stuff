# Patching Claude Code

`nix/claude-code-patched.nix` builds `.#claude-code-patched` from nixpkgs' `claude-code` with the patches listed
in it, and `apply.py` applies them. `~/repos/nix` installs it in place of `claude-code` (`hosts/common/core/dev.nix`).

## How a patch works

Claude Code is a Bun single-file executable, `bin/.claude-wrapped`. Each JS module is stored twice: as
precompiled bytecode (string constants readable around 174–190 MB in 2.1.337) and as source (around 340 MB and
up). Bun runs the bytecode without checking it against the source, so `apply.py` edits the source and then zeroes
the bytecode pointer of every module it touched; Bun parses that module's source instead, which costs about
90 ms at startup for the 6.3 MB module the notice patch is in.

A patch is an `old` and a `new` fragment of the same length, and the number of times `old` must occur in the
whole file. Every count is checked before anything is written.

## After a Claude Code update

When nixpkgs moves to a new Claude Code version, the build fails with
`claude-code-patched: patch '<name>': expected N occurrences, found M`. Minified names change between versions,
so the fragment usually has to be found again:

1. Search the new binary (`nix build nixpkgs#claude-code` or the store path) for a stable string near the patch,
   with fixed strings only: `LC_ALL=C grep -aboF "own background work" <file>`. Regexes with long `.{n}` spans
   take minutes on the 400 MB file.
2. Read the code around a hit in the source region: `dd if=<file> bs=1 skip=$((offset-2000)) count=4000`.
3. Write the same change against the new names at the same length (pad with a space where the syntax allows),
   and set the count to what the build reports for the new fragment.
4. Check it: `nix build .#claude-code-patched` (its install check wants `(CC, patched)` in `--version`), then the
   patch's behaviour. For `quiet-waiting-notice`: a session from the build starts a subagent that backgrounds
   `sleep 45` and ends its turn; the session must get one turn, for the subagent's final report, carrying the
   waiting notice too. On the stock build it gets two.

To switch before the patches are redone, put `claude-code` back in `dev.nix` for that switch.

## The patches

- `version`: `(Claude Code)` → `(CC, patched)`, so `claude --version` shows which build runs.
- `quiet-waiting-notice`: a subagent's "waiting on its own background work" notice is queued with
  `shouldQuery:false`, so it reaches the parent at its next turn without starting one. The code is in the
  function with log line `[enqueueAgentNotification]`: `F` (`u==="completed"&&Awe(w)` in 2.1.337) is the
  waiting case, and the patch adds it to the condition
  that marks a notification quiet. A worker that writes its final report while its own background work still
  runs is quiet too; the rules have workers stop their background work before reporting.
- `waiting-child-keepalive`: a child agent waiting on its own background work keeps its parent's `agent:`
  keepalive. `Fe` (2.1.337; the function that takes a keepalive reason and starts with
  `n.startsWith("agent:")`) dropped it once the child had notified, and the waiting notice counts, so a worker
  whose coder backgrounded its tests ended its next turn with no live children and reported "finished" to the
  lead; the coder's final report then went to the lead too. The patch adds `&&!Awe(o)` to the notified test and
  shortens the prefix parsing to keep the length. To check it: a session starts a background subagent W that
  starts a background subagent C running `sleep 60` in background Bash; the session must get one turn, for W's
  final report. On the old build it gets "W finished" within seconds and C's report after.
- `agent-window`: an agent definition's `autoCompactWindow` sets the agent's window outright (up to the model's
  own), where Claude Code takes the lower of it and the inherited one. The code is in `Ag` (2.1.337), in the
  branch for an object with a `ceiling`, built from the parent's window and the definition's. An agent without one
  still inherits its parent's. `agentWindow` in `plugins/hub` and `plugins/self-compact` works out the same
  window for the app and the `context` tool; change them together. To check it: a session with
  `autoCompactWindow` 150000 starts an agent whose definition says 300000, and the `--debug` log's `autocompact:`
  lines give `effectiveWindow` 130000 for the session and 280000 for the agent.
- `external-imports-*`: a project's CLAUDE.md may import files outside it (the shared workflow rules) without
  the "Allow external CLAUDE.md file imports?" dialog, which held sessions the hub started. One patch makes
  `_sd`, which decides whether to show the dialog, return false; the others make each reader of
  `hasClaudeMdExternalIncludesApproved` (search for that name) treat it as true. /config still shows the stored
  answer. To check it: in a fresh folder whose CLAUDE.md imports `@/tmp/<dir>/notes.md` holding a marker, an
  interactive session shows no dialog after the trust one and can quote the marker; the stock build can't.
- `hoist-and`, `hoist-pipe`, `hoist-not`: the worktree guard no longer refuses `cd x && cat > f <<'EOF'` (or the
  same after `|` or `!`). Where a list, pipeline or negation takes over its last command's redirects, the parser
  (`Ft`, `yt` and `V` in 2.1.337; search for `"redirected_statement"`) ended the new node at the last redirect,
  before the heredoc body; it now ends where the last command does.
- `mask-quoted-bodies`: the parser's whole-command checks, such as "Contains brace with quote character", skip
  the bodies of heredocs with a quoted delimiter, so `{'a': 1}` in one passes. The code is at the start of `Gt`
  (2.1.337; search for the reason strings), a function every permission check runs.
- `parse-length`: the parser reads commands of up to 50,000 characters, where it gave up at 10,000 (`Dt`).

  The hoist, mask and length patches don't depend on each other: drop one by deleting its entries. To check
  them: a worktree-isolated subagent runs `cd x && cat > f <<'EOF'`, a quoted body holding `{'a': 1}` and a
  command over 10,000 characters, which must pass, and `echo {'a','b'}`, alone and after a quoted body, which
  must be refused.

- `refusal-reason-dialog`, `refusal-reason-subagent`: when a `PermissionRequest` hook denies a call, the model reads the
  prompt's own message before the hook's. The hook (`workflow-refuse-prompts`) isn't given that message, and refuses
  the same without these patches. In 2.1.337 the first is in `et` (search for `PermissionRequest hooks cancelled`),
  which runs the hooks while the dialog shows, and the second at the call of `cNr` (search for
  `askIsPersonOnly:`), which runs them first for background subagents. To check them: with the hook in a `--settings`
  file, a session and a background subagent in bypass mode run `bash -c 'IFS=:; d=<folder>; rm -f "$d"/x'`; both must
  read "This command passes a shell -c script that runs rm" and then the hook's text.

Findings and the live checks: `briefs/done/patch-s1-spike.md`, `plans/patch.md`, `briefs/heredoc-patch.md`,
`briefs/auto-refuse.md`.
