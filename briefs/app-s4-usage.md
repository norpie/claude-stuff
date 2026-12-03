# Brief: `app` stage 4, the usage screen

Role: worker. Branch: `worktree-app-s4-usage` from `main`. Files it may touch: `crates/claude-app/`. Read-only:
`crates/claude-usage-app/ui/` and `design/usage-window/` (the desktop window: reuse its drawing code by copying
into the app's `ui/`, as stage 1 did with the fonts and palette, unless sharing the files is simple). Not
`crates/claude-hub/`, `crates/claude-usage*`, `nix/`, `docs/code.md`, `STATUS.md` or `plans/`.

## The symptom

The last part of `app` stage 4 (`plans/app.md`; `plans/hub.md` decision 10). The hub now sends
`ServerMsg::Usage(UsageInfo { available, view, reason, updated_ms })`: `view` is exactly the JSON the desktop
usage window draws (`claude_usage::view::load`), sent after login, on each change, and on `ClientMsg::Usage`.
The app shows it: a usage screen per machine with the same figures and history chart as the desktop window,
fitted to the phone (portrait, touch, light and dark), and a compact line on the home screen (the main limit's
percent and when it's forecast to run out) that opens it. When a hub says usage is unavailable (`no_daemon`,
`off`, `read_failed`), say so plainly; with several hubs, the readings are usually the same account's, so
show the freshest once rather than one per machine unless they differ.

## The evidence

- The protocol and the payload: `briefs/done/hub-s8-usage.md` (~110 KB with 4 weeks of history, at most every
  5 minutes), `crates/claude-hub/src/protocol.rs`, `crates/claude-usage/src/view.rs`.
- The desktop window: `crates/claude-usage-app/ui/` (`app.js` `receive()` draws from the same payload),
  `design/usage-window/`, `plans/desktop.md` (the user's decisions on its look).
- The app: `crates/claude-app/` (`docs/code.md`), stage 3–4 findings in `briefs/done/app-s*.md`.
- The user's hub runs as a systemd user service with real hubs paired in the app: test against a temp hub on
  its own socket and port with `usage_dir` pointing at a copy of the usage data (read-only), remove any test
  hub you pair, and don't touch the user's service, daemon or sessions.

## What was ruled out, and how

- The app polling the usage API itself: the hub forwards the daemon's figures (decision 10).

## What a good answer looks like

On the phone: the home line and the usage screen with live figures and the history chart, matching the
desktop window for the same data; an update arrives when the copy's `state.json` changes; a hub with no
daemon shows "unavailable"; light and dark both read well. Tests for the app's handling of `UsageInfo` (kept
per hub, freshest chosen, unavailable). Lint and tests pass. Findings: what you ran and saw, what the user
should try, the lines for `docs/code.md`.

## Findings
