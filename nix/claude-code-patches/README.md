# Patching Claude Code

`nix/claude-code-patched.nix` builds `.#claude-code-patched` from nixpkgs' `claude-code` with the patches listed
in it, and `apply.py` applies them. `~/repos/nix` installs it in place of `claude-code` (`hosts/common/core/dev.nix`).

## How a patch works

Claude Code is a Bun single-file executable, `bin/.claude-wrapped`. Each JS module is stored twice: as
precompiled bytecode (string constants readable around 168–178 MB in 2.1.332) and as source (around 328 MB and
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
  `shouldQuery:false`, so it reaches the parent at its next turn without starting one. The code is in `zUn`
  (log line `[enqueueAgentNotification]`): `an` is the waiting case, and the patch adds it to the condition
  that marks a notification quiet. A worker that writes its final report while its own background work still
  runs is quiet too; the rules have workers stop their background work before reporting.

Findings and the live checks: `briefs/done/patch-s1-spike.md`, `plans/patch.md`.
