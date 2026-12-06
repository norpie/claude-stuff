# Brief: `tui` stage 6, the rest of the app in the TUI

Role: worker. Branch: `worktree-tui-s6` from `main`. Files it may touch: `crates/claude-tui/`, the root
`Cargo.toml` and `Cargo.lock`, `nix/cargo-lock.nix`, and `docs/code.md`. Not `crates/claude-hub/`,
`crates/claude-app/` or `crates/claude-transcript/` without asking the lead (`SendMessage` to `main`): a
protocol change or a rule shared with the app is the lead's call. Not `plans/` or `STATUS.md`. Not
`~/repos/tuidom` itself, except adding entries to `~/repos/tuidom/.plans/ISSUES.md`.

## The symptom

`plans/tui.md` stage 6: "The review queue, notifications, the git view, usage and spend. Exit: nothing the user
does in the app is missing from the TUI." Stages 1–5b built the board, transcripts, acting (inbox, answers,
prompts, `/`, stop, clear, end, starts and resume), tuidom components and the look-and-feel guide. The app
(Code Remote, `crates/claude-app/`) also has:

- **The review queue** (`queue.rs`; `plans/queue.md`): items a lead posts (done, problem, action, decision),
  marked seen or sent to the back, decisions answered from given options or free text, actions closed.
- **Notifications** (`notifications.rs`, `notifier.rs`; `plans/notify2.md`): a list of notifications from
  sessions, questions in them answered, withdrawn ones gone.
- **The git view** (`git.rs`; `plans/git.md`): a repo's log paged, a commit with its files and diffs, the
  working tree's status and diffs.
- **Usage and spend** (`usage.rs`; `plans/usage.md`, `plans/spend.md`): the plan limits with their forecasts,
  per-session cost.
- **Settings and hubs** (`settings.rs`, `hubs.rs`): whatever of these the TUI doesn't already have.

All of it is in the hub's protocol (`crates/claude-hub/src/protocol.rs`: `ReviewRequest`/`ReviewAction`/
`ReviewReply`, `Notification*`, `Git*`, `UsageInfo`, `SpendInfo`). The TUI uses the same `client` module.

At the end, each of these has a screen in the TUI reached by a key and from the palette, live where the app is
live, on tuidom's components and to `~/repos/tuidom/docs/look-and-feel.md`, and the findings list anything of
the app's that the TUI still lacks, with why.

## The rule

As in stage 5b (`briefs/done/tui-s5b-fixes.md`): where tuidom has a component or primitive for something, the
TUI uses it, including its scrolling (no hand-cut windows of lines); where tuidom lacks it, file it in
ISSUES.md and message the lead before building around it. The diff view is the likeliest place for this:
check `CodeView`, `LogView` and the virtual list first.

## The evidence

- The app's Rust side (`crates/claude-app/src/`) and its tests show what each screen asks the hub and how it
  folds the replies; reuse those rules if they are pure, by moving them to a shared crate only with the
  lead's say (as stage 3 moved commands and starts to `claude-transcript`).
- The plans above for each feature's decisions (what is shown, what the user does).
- The TUI: `crates/claude-tui/src/`, `docs/code.md`; the stage briefs in `briefs/done/tui-s*.md`.

## What a good answer looks like

- Each area above on its own screen with headless tests against temp hubs in the existing style, covering the
  actions (mark seen, answer a decision, close an action, answer a notification's question, page the git log,
  open a diff).
- No behaviour of stages 1–5b lost; lint clean; workspace tests pass; the five nix packages build.
- A real run on jupiter with a separate device paired into a temp dir and revoked afterwards (not
  `tui@jupiter`, the user's, and not their running claude-tui): each new screen, text captures in the
  findings. Read-only on the user's real queue and notifications: don't mark, answer or close the user's
  items; post a test item of your own to a temp hub to check the actions. Don't close the `claude-hub` tmux
  session or windows that aren't yours.

## Steps

(The worker writes these before any code.)

## Findings
