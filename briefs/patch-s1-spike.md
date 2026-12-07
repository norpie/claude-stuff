# Brief: patch Claude Code's binary through nix, and stop waiting notices from waking the lead

Role: worker. Branch: `worktree-patch-s1` from `main`. Files it may touch: `nix/claude-code-patched.nix` (new),
`nix/claude-code-patches/` (new, if patches are kept as files), `flake.nix` (export the package only), this
brief. Not `docs/code.md`, `STATUS.md`, `plans/`, other briefs, or `~/repos/nix`: list what they need in your
report.

## The symptom

When a worker ends its turn with a Monitor or background command still running, Claude Code sends the lead a
task notification ("Agent … is waiting on its own background work"), which starts a lead turn that does
nothing but re-read the lead's whole context. On 12-03, 36 of 63 notifications were these. No setting or hook
drops them, so the fix is a patched Claude Code. Stages 1 and 2 of `plans/patch.md`.

What has to exist at the end:
1. A nix package in this flake, `claude-code-patched`, built from nixpkgs' `claude-code` (2.1.332) with our
   patches applied to `bin/.claude-wrapped`. Each patch is an exact old/new fragment with the number of times
   the old one must occur; the build fails on any other count.
2. A harmless patch (a visible string) shown to take effect in the built binary, and what it took.
3. A patch that stops a waiting notice from starting its recipient's turn, checked live.

## The evidence

- The program: `/nix/store/pf3k881ck3v1r2sbk270yw1x4n0b7fir-claude-code-2.1.332/bin/.claude-wrapped`, a Bun
  single-file executable (two `---- Bun! ----` markers) behind a bash wrapper (`bin/claude`) that sets env vars
  and PATH. Nixpkgs' recipe: `~/repos/nixpkgs/pkgs/by-name/cl/claude-code/package.nix` (check it against the
  flake's pinned nixpkgs).
- The JS is readable text. Each fragment searched for occurs in two regions, around 168–178 MB and around
  331–346 MB (`LC_ALL=C grep -aboF "own background work" <file>`: 5 hits in each). One may be a bytecode cache.
  If Bun runs bytecode that it doesn't check against the source, editing only the source does nothing.
- The notification code, near byte 345856857 (function `zUn`, `[enqueueAgentNotification]` in its log line):
  - `an=g==="completed"&&pPe(Nt)` is true for a waiting notice. `pPe` returns true when the task is
    backgrounded and completed and has a keepalive starting `monitor:` or `workflow:`, or `bash:` while
    `w("tengu_concurrent_shore",!0)` is on.
  - Later in the same function: `...(vit({handbackRecipient:...,routedAgentId:ys})||qo)&&{shouldQuery:!1,handbackPointer:!0}`.
    `shouldQuery:!1` should queue the notification without starting a turn. A same-length candidate is
    `||qo)&&` → `||an)&&`. Unchecked: what `handbackPointer:!0` does, and what turning off `qo` costs
    (`qo` is `clientLaunches.has(e)`, an app-started agent; probably unused in the CLI). A cleaner patch may
    exist, such as `||qo||an)` if room can be found; same length is the constraint while patching in place.
  - There is also dedup state (`waitingNoticeRecipient`, `waitingNoticeText`) that may already make a repeated
    identical notice quiet; it wasn't confirmed.
- Fragments are minified names, so they change between versions: the counts check is what catches that.

## What was ruled out, and how

- A setting or env var: none found gating the notice (search of the binary, 12-07).
- A hook: no hook event runs when a notification reaches the lead. `SubagentStop` can refuse a stop, but that
  keeps the worker taking turns instead of sleeping on its job.

## What a good answer looks like

- `nix build .#claude-code-patched` builds; a fragment with the wrong count fails the build with a message
  naming it.
- The harmless patch shows when the built binary runs.
- The live check: a session started from the patched build (in a scratch directory, not one of the user's
  sessions) starts a subagent that runs a short background job (a `sleep 60` in background Bash, then a Monitor
  on a file) and ends its turn. The parent gets no turn for the waiting notice, sees it queued at its next
  turn, and does get a turn for the subagent's final report. The same run on the unpatched build shows the
  extra turn. Say how a turn was observed (transcript JSONL under `~/.claude/projects/`, the hub, ...).
- Lint and tests don't apply unless you touch Rust; `nix flake check` should still pass if `flake.nix` changes.

Care with the live check: the hub mod registers every session, and on 12-06 a test run opened one of the
user's real sessions (review item `tui-s8-slip`). Run test sessions in a scratch directory, never resume or
message an existing session, use the cheapest model that will run a subagent, and stop every test session
and background job before reporting. Don't install the patched build anywhere; installing is stage 3.

## Steps

## Findings
