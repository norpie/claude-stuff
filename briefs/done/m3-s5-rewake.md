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

Worker, 16:38. Done on `worktree-m3-s5-rewake` (commit 027a831); lint and the full tests pass (279 tests,
126 of them in claude-notify).

**What it does.** `claude-notify hook --wait` (new file `crates/claude-notify/src/wait.rs`, tests in
`crates/claude-notify/tests/wait.rs`) reads the Stop input and polls the store every 3 s. Each poll reads the
session's open questions first (`Store::open_for`, new), then `take_undelivered`; reading them in that order
means an answer recorded between the two reads is either taken or still seen as open, never lost. Matching is
the same as the other hooks (session id, or the Claude Code process among the hook's ancestors).

- Something settled → its `settled_texts` on stderr, exit 2. Stdout stays empty.
- Nothing open at the start → exit 0 at once, without touching the waiter file.
- Nothing left open (another hook or `answer` passed it on) → exit 0.
- Past the last deadline plus 60 s → exit 0. With a readable store this can't happen (a timed-out question is
  taken and passed on as a timeout, which also wakes the session), so it only ends a waiter whose store
  became unusable; the last store error goes into its log line.
- The Claude Code process (when a question names it) no longer runs → exit 0 (`process::alive`, new).
- Its own errors (bad input, no session id, a store it can't read at the start) → logged on stderr, exit 0.
  Exit 2 only ever carries answer text: while waiting, store errors are not printed, so they can't end up in
  the message Claude gets.

**One waiter per Claude Code process: the newest takes over.** The waiter writes its id (pid and start
nanoseconds) to `waiters/<key>` under the state dir, where the key is the Claude Code process key when an open
question names a process among the hook's ancestors, otherwise `session-<session id>`. On each poll it stops if
the file names another waiter, and on exit it removes the file if it still names itself. Why the newest: each
Stop starts a waiter after every question so far was asked, so the newest one's hook timeout (12 h 10 min)
covers every open deadline. An older waiter that stayed could be killed by its own timeout before a question
asked several turns later timed out. Two waiters overlap by at most one poll, which is harmless because
`take_undelivered` marks questions delivered in one transaction. I used a plain file instead of `flock`: the
lock wouldn't add anything once the newer one must make the older one stop, and with no lock there is nothing
to wait on. A missing file counts as "still mine", so the older one removing the file in a race with the newer
one writing it can't stop the newer. Files left by killed waiters are pruned after 24 h.

**Install.** `install::ENTRIES` (replaces `EVENTS`) lists the five entries; the fifth is Stop with
`claude-notify hook --wait`, `timeout` 43800 (12 h + 10 min), `asyncRewake: true`, `rewakeSummary`
"answer from the phone", and `rewakeMessage` "claude-notify: a question you asked on the user's phone was
settled after your turn ended. This is from the user's phone, not a hook failure:". Each entry is checked by
its own command, so a settings file with the four earlier entries gets only the waiter (tested on `add_hooks`
and through the binary). `add_hooks` and `remove_hooks` now return `Changed { event, command }`, and the
printed lines name the command (`added Stop hook \`claude-notify hook --wait\``).

**Texts.** The Stop hook's reminder about open questions and the `ask` tool's description and result now say
that a later answer comes after the next tool call or, once the turn has ended, as a new message.

**Tests** (`tests/wait.rs`, with a 20 ms poll and an injected clock): nothing open → done at once (also for
another session's question); settled before it starts → 2 at once; answer while waiting → 2 with the text,
that question delivered, the other not, waiter file removed; timeout while waiting → 2 with the timeout text;
answered and delivered elsewhere → 0; a newer waiter after `/clear` (another session id, same process) takes
over and gets the answer; the Claude process (a `sleep` child) killed → 0; store locked past deadline + margin
→ 0 with nothing delivered; bad input → error; the binary exits 0 with nothing open or bad JSON and 2 with
exactly the answer text on stderr. `tests/install.rs`: five entries from empty, only the waiter over the four
earlier ones, idempotence, `uninstall` removing all five.

**By-hand run** (16:37): a temp state dir under the session scratchpad, question `q1` inserted with Python's
sqlite3, the debug binary started with the Stop fixture on stdin (PID 61555). It held
`waiters/session-cb569327-…` with its id. Recording the answer at 16:37:23 ended it with code 2 within a poll
(16:37:26), stdout empty, stderr `The user answered your question q1 ("Deploy now?") on the phone: "yes".`,
q1 marked delivered, the waiter file removed. PID 61555 is gone and no `claude-notify hook --wait` process is
left.

**Open, for the lead's live check:**

- Whether Claude Code delivers the rewake of a waiter started at an earlier turn's Stop (the lead's check was
  one turn), and whether it kills background hooks at a new turn or at session end. Either way works: a killed
  waiter leaves the next Stop's waiter to take over, and an answer is still passed on by PostToolUse or
  UserPromptSubmit.
- What the model sees with `rewakeMessage` set (prefix plus stderr is what the schema says).
- An answer arriving during a turn: the waiter and PostToolUse race for it and only one passes it on; if the
  waiter wins, the message arrives as a rewake during the turn. Worth seeing once.
- `docs/code.md`: new file `crates/claude-notify/src/wait.rs` (the waiting Stop hook); the install entry list
  is `install::ENTRIES`.
- The nix module doesn't write hooks (`nix/home-manager-notify.nix` leaves that to `claude-notify install`), so
  once the new binary is deployed, `claude-notify install` has to be run again on each machine to add the
  entry.

