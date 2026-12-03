# Brief: `app` stage 1, a Tauri Android app built from the flake

Role: worker. Branch: `worktree-app-s1-android` from `main`. Files it may touch: `crates/claude-app/` (new),
`flake.nix` and `flake.lock`, `nix/` (new files only), and in the root `Cargo.toml` only new entries under
`[workspace.dependencies]`, plus `Cargo.lock`. Not `crates/claude-hub/` or `plugins/hub/` (the `hub` worker's),
not `docs/code.md`, `STATUS.md` or `plans/` (the lead's: report the lines instead).

## The symptom

What has to exist at the end: stage 1 of `plans/app.md`. An Android APK of a Tauri 2 app, built from this
repo's flake, signed and installable with adb, that opens to one screen in the desktop usage window's style
(placeholder content is fine, such as an empty sessions board). Nothing talks to a hub yet.

## The evidence

- Decisions: `plans/app.md` (2, 3 and 7 bear on this stage). Android only, no iOS. The user has little mobile
  development experience, so the commands to build and install must be short and written down.
- The look: the desktop window `crates/claude-usage-app/` (its `ui/`: `style.css`, `fonts.css`, `fonts/`) and
  the design study `design/usage-window/`. Claude/Anthropic in feel, no logos.
- The flake already has a Rust dev shell and the desktop app's packaging (`flake.nix`, `nix/`).
- The disk filled once during a landing (12-02); 266 GB were free at 17:32. The Android SDK and NDK are large:
  check `df -h /` before pulling them in and keep to one set of SDK components.

## What was ruled out, and how

Nothing yet. Android builds through nixpkgs' androidenv are the open risk of this milestone, which is why
this stage comes first.

## What a good answer looks like

- The SDK, NDK, Java and the Rust Android targets come from the flake (a dev shell of its own, such as
  `nix develop .#android`, is fine; don't slow the default shell).
- One command builds a release APK of `crates/claude-app` (through `cargo tauri android build` or whatever
  works), signed with a key kept outside the repo (path from an environment variable or a default under
  `~/.local/share/`; generate one if none exists, never commit it).
- If a phone is attached (`adb devices`), install it and say what you saw; if not, stop at the APK and give
  the install command. The user will try it on the phone.
- The desktop workspace still builds: the lint and tests pass in the default shell. If the Android crate
  can't build as an ordinary workspace member on Linux, say why and how you handled it.
- Write under Findings the commands, the versions that worked, what failed on the way, and the lines for
  `docs/code.md`.

## Findings
