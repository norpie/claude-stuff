# Brief: wake an idle session when a phone answer arrives (milestone 3, stage 5)

Role: worker. Branch: `worktree-m3-s5-rewake` from `main`. Files it may touch: `crates/claude-notify/src/`
(any file), `crates/claude-notify/tests/`, `crates/claude-notify/Cargo.toml`, the root `Cargo.toml` only to add
a workspace dependency, and this brief. Not `~/.claude/settings.json`, `~/.claude.json` or `~/repos/nix`; the
lead does the live check in a real session after merging.

## The symptom

Today an answer tapped on the phone reaches Claude only after its next tool call (PostToolUse) or with the
user's next message (UserPromptSubmit). A session that ended its turn and sits idle never learns of it until
the user types. At the end of the stage, an answer (or a question's timeout) wakes the idle session and
Claude sees it as a new message.

## The evidence

- Claude Code 2.1.332 accepts `"asyncRewake": true` on any command hook: the hook runs in the background, and
  when it exits with code 2 its output is passed to the model as a system reminder, waking an idle session.
  The lead checked this at 16:28: a Stop hook that slept 30 s and wrote to stderr before `exit 2` woke this
  session 30 s after its turn ended. The model saw `Stop hook blocking error from command "Stop": <stderr>`,
  and the user saw "Stop hook feedback".
- The bundle's schema has two more optional keys, marked `@internal`: `rewakeMessage` ("custom prefix for the
  system-reminder shown to the model when an asyncRewake hook exits with code 2; the hook output is appended")
  and `rewakeSummary` ("one-line summary shown to the user in the terminal", default "Stop hook feedback").
  The hook's `timeout` (seconds) bounds a background hook too.
- Existing code: `src/hook.rs` (`run`, `stop_continue`, `answers_context`), `src/store.rs` (`take_undelivered`
  marks questions delivered in one transaction, so two hooks never pass on the same answer; `open_questions`),
  `src/install.rs` (`EVENTS`, `is_ours` matches the command `claude-notify hook` exactly, `add_hooks`,
  `remove_hooks`). The MCP server polls the reply topics every 3 s and records answers in the store, so a
  waiter only needs to watch the store. `ask::MAX_TIMEOUT_SECS` is 12 h.

## What was ruled out, and how

- Channels: research preview, need a launch flag on every session (`plans/MILESTONE3.md`, research notes).
  Not needed now that `asyncRewake` works.

## What a good answer looks like

- A waiting mode, e.g. `claude-notify hook --wait` (name it as fits `main.rs`), run as a second Stop hook with
  `asyncRewake: true`:
  - Reads the Stop input from stdin. With no open or undelivered question for the session or its process
    (same matching as the other hooks), it exits 0 at once: this runs at every turn's end.
  - Otherwise it polls the store every few seconds. When `take_undelivered` returns something (an answer or a
    timeout), it writes the same text the PostToolUse path gives (`settled_texts`) to stderr and exits 2.
    It exits 0 when nothing for the session is left open (another path passed it on) or past the last
    deadline plus a margin.
  - At most one waiter per Claude Code process: a newer one (from a later turn) takes over or the older one
    stays and the newer exits; pick one and say why. An `flock` on a file under the state dir is fine.
  - Never exits 2 for its own errors; those are logged as the other hook paths do, and it exits 0.
- `install` adds the entry (timeout a bit over 12 h, `asyncRewake: true`, `rewakeSummary` like "answer from
  the phone", `rewakeMessage` a prefix that tells Claude this is the user's answer to a question it asked on
  the phone). Re-running `install` on a machine with the four existing entries adds only this one;
  `uninstall` removes it too. Update the reminder text in `stop_continue` and the MCP instructions where they
  say a later answer only comes after the next tool call or message.
- Tests: the waiter's decisions (nothing open → 0 at once; answer recorded while waiting → 2 with the text,
  question marked delivered; delivered elsewhere → 0; second waiter for the same process; past deadline → 0),
  with a short poll interval injected; install/uninstall idempotence with the new entry. Lint and the full
  tests pass (commands in `CLAUDE.md`).
- A by-hand run: a temp state dir, a question inserted, the waiter started with a Stop input on stdin, an
  answer recorded with the binary or a test helper, the waiter exiting 2 with the text. Stop any process you
  start by its PID, and check none is left.
- Update `docs/code.md` only by naming new files in the findings; the lead edits it.

## Findings

