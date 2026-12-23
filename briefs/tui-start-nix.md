# Brief: the TUI's start tests fail in the nix build

Role: worker. Branch: `worktree-tui-start-nix` from `main`. Files it may touch: `crates/claude-tui/`, and
`crates/claude-hub/` only if the cause is there, this brief. Report to the lead before changing a hub's behaviour.

## Where it stands

Not started (14:20).

## Symptom

`nix build -L .#checks.x86_64-linux.claude-tui` on `main` (a046b09) fails; `cargo nextest run -p claude-tui --test
starts --test board` outside nix passes 45 of 45, each test in about a second. Three nix runs today, each with a
different failure:

- 14:00 (landing `worktree-notes-layout`, whose changes are scripts and notes, no Rust):
  `board a_start_that_failed_stays_on_the_board_with_its_word`, 10 s.
- 14:05 (the same landing again): `starts a_start_that_never_says_hello_shows_why_it_failed` and
  `starts n_opens_the_modal_over_the_list_and_esc_steps_back_then_closes`, 30 s each.
- 14:15 (`main` alone, `/tmp/lead-tui-check.txt`): `starts a_start_that_never_says_hello_shows_why_it_failed`.

Each panics in `wait_for(.., "New session", false)` (`tests/starts.rs:34`, `tests/board.rs:39`): the start modal is
still open, in the last run with the Agent dropdown expanded (`none ✓`) and `ctrl+s start` in the footer. Logs:
`~/.local/state/workflow-land/claude-0e01cf3f/logs/20261223-1400*-worktree-notes-layout-*.log` and `-1405*`.

The nix check last passed at 06:18 (aihub stage 2, 8b9aaa7, 633 of 633). Since then no commit touched
`crates/claude-tui`; midturn and polish changed `claude-hub` history and `claude-transcript`, and they landed on the
cargo tests only, so the nix check didn't run. The load was high (about 25) in the first two runs, lower in the
third. A suspect, not checked: 9fddef2 (the TUI asks a hub that comes back for its start options again) or other
start-options timing, where options arriving after the modal opens reset its focus or open the dropdown, so the
test's keys go to the wrong field.

## What a good answer is

The cause, shown (a run that fails for the stated reason, then passes), and a fix in the code or the test that
makes the nix check pass three times in a row, under `workflow-lock --build`. If the fault is in the TUI's handling
of late start options, it is a real bug for the user too: fix the TUI, not just the test.

Commit, run `workflow-land --check`, then report.

## Findings
