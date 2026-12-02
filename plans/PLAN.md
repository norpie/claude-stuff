# Plan

The milestones, each with what it needs first and the check that ends it. `README.md` describes the design they
build; a milestone with stages has its own file here (`<id>.md`), and `../STATUS.md` shows where each stands.
Until 2026-12-02 milestones had numbers; older briefs and logs use them, given below as "was n".

## `usage`: usage monitor and waybar module (was 1)

A daemon that records Claude plan usage and predicts when each limit runs out, a waybar module showing it,
installed through nix. Stages in `usage.md`.

- State: active
- Needs: `setup`
- Optional: none
- Exit: the module shows live numbers from the nix-installed daemon, and the predictor's backtest, scored on
  recorded API samples, beats the linear pace.

## `desktop`: usage window (was 2)

A small floating window with the usage figures and their history (a stacked chart per model), opened from the
waybar module, shipped in the `claude-usage` package. Stages in `desktop.md`.

- State: active
- Needs: `usage` (stage 3: the data exists)
- Optional: none
- Exit: the window shows the history and live figures from the nix build, and the user likes its look and
  feel.

## `notify`: notifications to the phone (was 3)

`claude-notify`: Claude Code sessions notify the user's Android phone through a self-hosted ntfy on jupiter,
and ask questions there whose answers come back into the session without blocking it. Stages in `notify.md`.

- State: closed 2026-11-30
- Needs: `setup`
- Optional: none
- Exit: from mars, a session asks a question, keeps working, and acts on the answer tapped on the phone, with
  everything installed through nix.
- Done: ntfy on jupiter over the tailnet, the hooks and the MCP tools, deployed on jupiter and mars; a tapped
  answer reaches a working session after its next tool call and wakes an idle one.

## `setup`: workflow and workspace (was 0)

- State: closed 2026-11-29
- Needs: none
- Optional: none
- Exit: `nix develop -c cargo metadata` succeeds.
- Done: the lead-and-workers files from `workflow/` copied to the root (`AGENTS.md`, `STATUS.md`, `plans/`,
  `briefs/`, `.claude/agents/`, `/reflect`); a Rust dev shell in `flake.nix` with the toolchain pinned by
  `rust-toolchain.toml`; an empty workspace in `Cargo.toml` taking members from `crates/*`.
