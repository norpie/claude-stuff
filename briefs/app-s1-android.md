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

2026-12-03, 17:32 to 17:48. Done: the APK builds from the flake, is signed with a key outside the repo,
and runs on the user's phone (Galaxy S24 Ultra, Android 17, WebView 158), installed with adb at 17:47.

### Commands

From the repo root:

- Build: `nix develop .#android -c claude-app-apk` writes `target/claude-app.apk`, signed. About a minute
  warm, under two from a clean `gen/` and Android target dir (Gradle and the crates already downloaded).
- Install and start: `nix develop .#android -c claude-app-install` (`adb install -r`, then launches it).
- The key: `~/.local/share/claude-app/release.jks`, its password in `release.pass` beside it (both mode
  600), made on the first build. Override with `CLAUDE_APP_KEYSTORE` and `CLAUDE_APP_KEYSTORE_PASS`. Back
  them up: the phone only accepts an update signed with the key it was installed with.
- On the desktop, `nix develop -c cargo run -p claude-app` opens the same page in a window.

### What was built

- `nix/android-shell.nix` (`devShells.android`, which imports nixpkgs a second time with `allowUnfree` and
  `android_sdk.accept_license`, so the default shell is untouched) and `nix/android-scripts.nix` (the two
  commands).
- `crates/claude-app`: a lib (`staticlib`, `cdylib`, `rlib`; Android loads the `cdylib`) with a
  `mobile_entry_point`, and a binary for the desktop. `ui/` is static: the desktop window's palette (light
  and dark by `prefers-color-scheme`), Inter and Source Serif 4 (copies of the desktop app's `ui/fonts/`), the
  titlebar mark and cards; one screen with an empty "Waiting on you" card and an empty board. Identifier
  `local.claude.app`. Icon: the accent dot on the surface colour, no logo.
- `gen/android/` is committed (Tauri's Android project, made by `cargo tauri android init`), with these
  changes to the template: the launcher icons (`cargo tauri icon icons/icon.png`, adaptive background
  `#FAF9F5`), the window background in the page's surface colour (`res/values*/themes.xml`), `MainActivity.kt`
  padding the content by the system bar, cutout and keyboard insets (the template turns on edge to edge and
  handles no insets), and `gradle.properties` turning off the Gradle and Kotlin daemons. Its ignored
  generated files (`tauri.build.gradle.kts`, `generated/`, `jniLibs/`, assets) are rebuilt by every build;
  checked by deleting them (`git clean -xdf crates/claude-app`) and building again.
- It is an ordinary workspace member: on Linux it builds as a desktop Tauri app against the default shell's
  webkitgtk. Lint and the 296 tests pass in the default shell; `nix flake check` passes; the nix packages
  build with `-p` and don't touch it.

### Versions that worked

nixpkgs 78cc855 (the flake's lock, unchanged). androidenv: platforms `36` and `37.0`, build-tools 36.0.0, NDK
29.0.14206865, platform-tools 37.0.3, no emulator, images or cmake (about 4.7 GB in the store). JDK 21
(openjdk 21.0.13). Rust 1.100.1 from `rust-toolchain.toml` with the four Android targets. cargo-tauri 2.12.6
(nixpkgs) with the tauri crate 2.13.0. The template's Gradle 9.6.1, AGP 9.3.1, Kotlin 2.2.10, compileSdk and
targetSdk 37, minSdk 24. The APK: arm64-v8a only (`--target aarch64`), 12.8 MB, v2 and v3 signatures.

### What failed on the way

1. `cargo tauri android init` ran `rustup target add` (no rustup under nix) for the targets it lacked: the
   shell's toolchain now carries all four Android targets, though only aarch64 is built.
2. JDK 17: the Gradle daemon died with a SIGSEGV in G1 GC (`G1ParScanThreadState::trim_queue_to_threshold`)
   on the first build. Seen once; JDK 21 has run the seven builds since without it. Not looked into further.
3. Gradle tried to install `platforms;android-36` into the read-only store: the app compiles against 37 but
   the `tauri-android` library inside the tauri crate against 36. Both platforms are in the shell now. Each
   such mismatch shows as "Failed to install the following SDK components ... not writable"; when Tauri or
   its template moves to new versions, add the named one to `nix/android-shell.nix`.
4. An XML comment with `--` in it broke the resource merge (my mistake in `themes.xml`).
5. Builds left a Gradle daemon and a Kotlin daemon running (2 GB, for hours): turned off in
   `gradle.properties`; none left after the later builds.
6. The `aapt2FromMavenOverride` setting in `GRADLE_OPTS` (the SDK's aapt2 rather than Maven's, which doesn't
   run on NixOS) was put in from the start and wasn't tested without, so whether it is needed here (with
   nix-ld on this machine) is unknown.

### Open

- Not seen on the phone: light mode, the launcher icon, the keyboard inset. The screenshot from the phone
  (dark mode) matched the desktop page; status and gesture bars clear.
- The fonts and palette are copies of `crates/claude-usage-app/ui/`; a shared source can come when the app
  grows.
- `cargo-tauri` (2.12.6) is a minor version behind the tauri crate (2.13.0); it worked.

### Lines for `docs/code.md`

- `crates/claude-app/`: the phone app (Tauri 2, Android). `src/lib.rs` the entry point (`run`, also the
  desktop binary's), `ui/` the static page, `gen/android/` Tauri's Android project (committed; changed:
  `MainActivity.kt` insets, themes, icons, `gradle.properties`), `icons/icon.png` the source of the icons.
- `nix/android-shell.nix`: `nix develop .#android`, the SDK, NDK, JDK and Rust Android targets; the SDK
  versions must match what Gradle asks for. `nix/android-scripts.nix`: `claude-app-apk` (build and sign to
  `target/claude-app.apk`, key in `~/.local/share/claude-app/`) and `claude-app-install` (adb).
