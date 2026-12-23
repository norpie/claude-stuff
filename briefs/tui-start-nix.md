# Brief: the TUI's start tests fail in the nix build

Role: worker. Branch: `worktree-tui-start-nix` from `main`. Files it may touch: `crates/claude-tui/`, and
`crates/claude-hub/` only if the cause is there, this brief. Report to the lead before changing a hub's behaviour.

## Where it stands

Done, ready to land. Cause found and fixed in `crates/claude-tui` (`nav::steady`, used by the start form). The nix check passed three
times in a row; what is open is at the end of Findings.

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

## Steps

1. Reproduce outside nix: `cargo nextest run --release -p claude-tui --test starts --test board --stress-count 20`.
   Touches nothing. Ends with a failure rate for the same three tests.
2. Show what takes the focus out of the form, with temporary prints (not committed). Ends with a failing run whose
   prints name the cause.
3. Fix it in `crates/claude-tui/src/start_ui.rs` (or where step 2 points), with a test. Ends with step 1's run at no
   failure, then the nix check passing three times in a row.

Who builds: the worker itself. It is a search for a cause, and the fix is expected to be a few lines.

## Findings

- All the failures are one fault: the form is on screen but nothing in it has the focus. In the start tests, Tab, Tab,
  Enter then ends on the Agent list instead of Start (one Tab was spent on reaching Model); in the `n_opens` test Esc
  does nothing, because tuidom swallows a key when a modal is open and nothing in it is focused.
- Reproduced outside nix with `--release` tests: 3 of 20 iterations of `starts` and `board` failed (14:16).
- Cause: the form takes the focus on its Model bar, then the block `if models_fit.get()` is rebuilt, and the focused
  segment goes with the old bar. Temporary prints in four failing runs of 40 showed "form focus_in true", then "model bar
  cleanup" and "model bar mounted". A second probe run showed `models_fit` never being false: the block reran with an
  equal value. That comes from tuidom (5dfa1ae), `resolve_check` in `tuidom-ui/src/runtime/mod.rs`: when another thread
  marks a source stale while it is being checked, the block is set to rerun without comparing the value. The writer is
  read as the hub's reply to the form's own folder request, which bumps the sessions' revision from the connection's
  task as the form mounts; the prints did not trace the writer itself.
- 9fddef2 and late options resetting the choices are not the cause: the model labels were the same three each time.
- It can happen to the user too: keys on a just opened form are lost, or go one field short.
- Fix: `nav::steady` holds a condition in a signal, which reruns its readers only on a new value. The form's three
  conditions (backends, models fit, agents) use it. Its test makes the write inside the condition's compute, so it
  doesn't depend on timing: with `derived` the content is built twice, with `steady` once.
- After the fix, the same release run: 100 of 100 iterations passed.
- The nix check, built anew each time: 634 of 634 passed at 14:30, 14:33 and 14:36.
- Open: other views branch on a derived in the same way (`screen_kind` in `ui.rs`, `has_session` and `list_shown` in
  `session_ui.rs`, `has_rows` in several lists). They weren't checked for lost focus. A fix in tuidom would cover all of
  them and make `steady` unnecessary.
