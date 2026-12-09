# Brief: tests with wall-clock bounds fail when the machine is loaded

Role: worker. Branch: `worktree-timing-tests` from `main`. Files it may touch: the tests named below and
the test helpers they use, this brief.

## Where it stands

Not started. Queued after `dictation`, since its runs load the machine and would confuse the evidence.

## The symptom

A full workspace `cargo nextest run` fails one timing-bound test now and then while another build or test run
is going in parallel; each passes when run alone. Seen on 12-09, each test once except the first:

- `claude-app::hubs an_unreachable_hub_is_marked_and_its_sessions_go_stale` (twice: polish item 28's run,
  `hub-exit-dialog`'s run; `plans/polish.md` 13:45).
- `claude-notify::ask answer_waits_for_a_reply`: `started.elapsed() < 3s` at
  `crates/claude-notify/tests/ask.rs:335` (dictation worker, 20:05, a coder's build running).
- `claude-notify::wait nothing_open_ends_at_once` (dictation coder).
- `claude-hub::serve stopping_the_hub_closes_open_client_connections` (`crates/claude-hub/tests/serve.rs:944`,
  dictation coder).

Log of one run: `/tmp/dict-spike/nextest1.log` (may be gone; reproduce under load instead).

## What a good answer looks like

Each test still checks what it's for, without a wall-clock bound that load can break: wait on the event
itself with a generous timeout, use paused tokio time where the code allows, or measure against a control
instead of a fixed 3 s. Checked by running the four tests 20 times each with the workspace build running in
parallel (`cargo build --workspace` from a clean `target` in another worktree, or `stress`-style CPU
load), with no failure, and the lint and full tests from `AGENTS.md`.

## Findings
