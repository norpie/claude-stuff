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

Worktree `.claude/worktrees/agent-abfee8cec725d4ff0`, branch `worktree-agent-abfee8cec725d4ff0` (the harness
named it; the brief's `worktree-patch-s1` doesn't exist).

1. **Applier, package, harmless patch.** `nix/claude-code-patches/apply.py` (new): reads a JSON list of
   `{name, old, new, count}`, checks every count over the whole file before writing anything (fails naming the
   patch, expected and found), replaces, then zeroes the bytecode pointer of each module whose source holds a
   patched byte. `nix/claude-code-patched.nix` (new): copies `.claude-wrapped` from nixpkgs' `claude-code`,
   runs the applier, writes the wrapper with the store path swapped, `--version` as install check. `flake.nix`:
   export `claude-code-patched` for x86_64-linux only, from a nixpkgs instance that allows only `claude-code`
   as unfree. First patch: `(Claude Code)` to `(CC, patched)`. Check: `nix build .#claude-code-patched`, its
   `--version` shows `(CC, patched)`; a patch with a wrong count fails the build naming it; `nix flake check`.
2. **The waiting-notice patch.** `nix/claude-code-patched.nix` only. Check: builds; the fragment's count is 1.
3. **Live check.** No files but this brief. Patched and unpatched runs as in "What a good answer looks like".

Who builds: me. Two small code steps (a 100-line script and a nix file) and a live check that is runs and
reading transcripts; a coder would cost more in handoff than the steps take.

## Findings

### How the binary loads its JS (00:13)

- `.claude-wrapped` is a Bun executable with the module graph in the ELF section `.bun` (file offset
  166318080, 236 MB). Its first u64 is the payload length; the payload starts 8 bytes in (166318088). At its
  end, before the trailer `\n---- Bun! ----\n` (402271977), is Bun's `Offsets`: `byte_count` u64 (= the
  payload length up to `Offsets`, so `base = offsets_pos - byte_count`), `modules` (u32 offset, u32 length),
  entry id u32 (7), exec-argv pointer, flags u32. Offsets are relative to the payload base.
- The module table is 3914 records of 52 bytes: six `(u32 offset, u32 length)` pointers (name, contents,
  sourcemap, bytecode, module_info, bytecode_origin_path) and four u8 (encoding, loader, format, side). 3663
  modules have bytecode, 251 don't. The bytecode blobs fill 166–328 MB (each module's pointer runs from its
  start to the end of the bytecode area); the JS sources sit after them, 328–402 MB. The earlier note had it
  the other way round: the 168–178 MB hits are string constants in JSC bytecode, the 331–346 MB hits are the
  source.
- **Bun runs the bytecode and doesn't check it against the source.** With `(Claude Code)` changed to
  `(Claude PTCH)` in both source copies, `--version` still printed `(Claude Code)`; changed in the bytecode's
  string constant only, it printed `(Claude PTCH)`. So a source edit alone does nothing.
- **Zeroing a module's bytecode pointer makes Bun parse that module's source instead**, and source edits then
  take effect: with the pointers of modules 7 (`/$bunfs/root/cli`, the `--version` text) and 1196 zeroed,
  `--version` printed `(Claude PTCH)`, and `--help` ran.
- Cost: the notice code is in module 809, `chunk-bqhgd24a.js`, 6.3 MB of source. Without its bytecode,
  `claude --help` takes 0.16 s instead of 0.07 s (three runs each; dropping modules 7 and 1196 alone cost
  nothing measurable). That is once per process start.
- Same-length edits keep every offset in the graph valid; a change of length would mean rewriting pointers.

### The notice code (module 809, file offsets 339958618–346296886)

- `qn(ys)` builds each recipient's queue entry and spreads `{shouldQuery:!1,handbackPointer:!0}` when
  `vit({...})||qo`. `shouldQuery:!1` is how the queue marks an entry that is shown at the next turn but
  doesn't start one (the queue's checks are `e.shouldQuery!==!1`). `handbackPointer:!0` only stops the
  enqueue from setting `stampThreadState` and is read by headless (remote) handback code; the same pair is
  what Claude Code itself uses for its other quiet notices (the sibling-wake notice "Nothing is needed from
  you", the copy to the main thread "Its completion notice went to the agent it now reports to").
- `vit` is true only when the recipient is the main thread and is the handback recipient (flag
  `tengu_hushed_kestrel`, default on). The existing dedup: when a waiting notice repeats the same text
  (`waitingNoticeText`) to the same recipient, `Or` is set and the notice goes as a handback pointer, i.e.
  quiet. The first waiting notice is never quiet.
- `fs` (a waiting notice with no report: the text is `TMo`, "This agent has not reported yet...") would be a
  narrower test than `an`, but real waiting notices carry the worker's own end-of-turn text (the lead's
  transcript `5784d43d...jsonl` has three, each with the worker's words in `<result>`), so `fs` is false for
  them and a patch on `fs` would do nothing in practice.
- `qo` is `yn().clientLaunches.has(e)`: an agent an app started. Kept by the patch below.
- The patch, same length: `Or??(ln?void 0:fr(ys)),routedAgentId:ys})||qo)&&` →
  `Or??(!ln&&fr(ys) ),routedAgentId:ys})||qo||an)&&`. `!ln&&fr(ys)` gives `false` where the old code gave
  `undefined`; `vit` returns false for both (`e!==n` with `n` an agent id), so only `||an` changes behaviour.
  The space pads the length. `||qo)&&` alone occurs twice in the module, so the fragment is the longer one.
- Limit: a worker that ends with its real report while a Monitor or background command still runs now also
  reports quietly; the lead reads it at its next turn, and is woken when the worker resumes and stops with
  nothing running. The workflow already asks workers to stop everything before reporting.

### The package (steps 1 and 2, 00:15–00:20)

- `nix build .#claude-code-patched` builds (61de68b, 817bedd). The log names each patched offset and the
  three modules whose bytecode was dropped (`cli`, `chunk-n7ns1dkt.js`, `chunk-bqhgd24a.js`). The wrapper
  is nixpkgs' `bin/claude` with the store path of `.claude-wrapped` swapped, so env and PATH are the same.
  `dontFixup` keeps patchelf and strip off the copied executable.
- The install check runs `claude --version` and requires `2.1.332 (CC, patched)`; it passed, so the
  harmless patch is seen in every build. `--help` runs.
- With the version patch's count set to 2, the build failed:
  `claude-code-patched: patch 'version': expected 2 occurrences, found 3`.
- `nix flake check` passed (before the notice patch; that patch changes only the nix file's list). nixfmt
  clean. The package is x86_64-linux only, from a nixpkgs instance that allows `claude-code` and
  `claude-code-patched` as unfree and nothing else.

### The live check (step 3, 00:18–00:22)

Interactive sessions in their own tmux server (`tmux -L patchs1`), in `/tmp/patch-s1/live-*`, on Haiku 5.5,
with `--setting-sources project --strict-mcp-config --dangerously-skip-permissions` and the hub plugin
disabled through `--settings`, so no user hooks, no hub registration. Each was a new `--session-id`. The
parent's prompt: start one background `general-purpose` subagent that runs `sleep 60; echo slept` as a
background Bash and ends its turn at once, then answer every later task notification with `NOTED`. A turn
is an assistant entry (one `requestId` each) in the parent's transcript JSONL; times below are UTC from it.
The transcripts were moved out of `~/.claude/projects/` to `/tmp/patch-s1/evidence/` afterwards.

- **Unpatched** (nixpkgs' build, session `93a13454`): `STARTED` 23:18:36; waiting notice enqueued and
  dequeued 23:18:37, **`NOTED` 23:18:38**, a turn for the notice; final notice 23:19:37, `NOTED` 23:19:38.
  4 model requests.
- **Patched** (session `f68bb417`): `STARTED` 23:19:58; waiting notice dequeued into the transcript
  23:19:59 with **no assistant entry after it**; final notice 23:20:59, `NOTED` 23:21:00. 3 model requests.
- **Patched, with a user message while waiting** (session `b9505648`): waiting notice dequeued 23:21:32, no
  turn; a prompt typed at 23:21:39 was answered at 23:21:41, and the answer listed the waiting notice, so it
  was in the context of the next turn; final notice 23:22:33, `NOTED` 23:22:34.
- Cosmetic: the TUI's turn timer runs from the quiet notice's arrival (`Brewed for 1m 5s` on the final
  turn); no spinner or busy state shows while waiting, and typed prompts go through at once.

### Left for stage 3 (not done here)

- `~/repos/nix` to use `claude-code-patched` from this flake in place of nixpkgs' `claude-code`.
- `docs/code.md`: `nix/claude-code-patched.nix` and `nix/claude-code-patches/apply.py`.
- Upkeep notes: after a Claude Code update the build fails naming the patch whose count changed; find the
  fragment again in the source region with `LC_ALL=C grep -aboF` (the hits after the bytecode area, around
  328 MB and up in 2.1.332), and redo it at the same length.
- The test sessions marked `/tmp/patch-s1/live-orig`, `live-patched` and `live-patched2` as trusted in the
  user's `~/.claude.json`.
