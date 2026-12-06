# Brief: `tui`, the small look faults left by stages 5b and 6

Role: worker. Branch: `worktree-tui-look` from `main`. Files it may touch: `crates/claude-tui/` and
`docs/code.md`. Not other crates, `plans/` or `STATUS.md`. Not `~/repos/tuidom` except ISSUES.md entries.

## The symptom

Each was found in a real run and left open in its brief (`briefs/done/tui-s5b-fixes.md`,
`briefs/done/tui-s6-rest.md`, their Findings and Still open):

1. The session sidebar's fact line is cut at its width, so the session's state can drop off. The state must
   always show; cut or drop the less important facts first.
2. The usage screen's account line names the machine twice.
3. No blank row before "Sessions by share" on the usage screen.
4. The queue names a project by its worktree folder while notifications say `claude`: use one name, the
   project's (as notifications do), unless the app does otherwise on purpose (check `claude-transcript`'s
   `queue.rs`, moved from the app, and say what it does).
5. The pair modal defaults the device name to the user's `tui@<host>`; a second device from the same machine
   needs a different default (or none), so the user doesn't pair a duplicate by accident.
6. The Hubs table's device column runs past the edge at 80 columns.
7. A git branch tip draws as `├─●`; it should read as a tip (as `git log --graph` or the app's graph draws it).
   The graph's colour waits on tuidom (cells are plain text); leave that.
8. At 80 columns with the prompt box focused, the transcript's place fact is cut (`line 1969/21…`): keep it
   whole and drop to one hint instead.
9. The `/` menu's rows end 2 cells short of the box's right edge.
10. `footer.rs` counts characters, not display width; use the display width (as tuidom measures text).

## What a good answer looks like

Each fixed with a headless test at 80 and 120 columns where the harness can see it (in `tests/look.rs` or
the area's test file), or a line in the findings why not. Lint clean, workspace tests pass, the five nix
packages build. No real run needed unless a fix can only be checked by eye; then a separate device in a temp
dir, revoked after, read-only on the real hub, not `tui@jupiter`, not the `claude-hub` tmux session's windows.
A worker may do this alone without a coder if it judges the steps small.

## Steps

## Findings
